//! Private folders, from the side that has their password: the page's server,
//! an app, the command (`docs/PRIVATE-FOLDERS.md`). What opens a folder stays in
//! this memory; the service, asked through a [`Door`], sees sealed bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use itsanas_crypto::KdfParams;
use itsanas_crypto::folder::{self, FileKey, FolderKey, RandomId, SEALED_RECORD, Sealing};
use itsanas_store::now_unix;
use itsanas_store::private::{check_title, id_from, id_text, object_at, object_path};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::desk::{Ask, Unsaid, staged};
use crate::failure::{Answer, Failure};
use crate::node::MAX_PASSPHRASE_CHARS;

pub(crate) mod command;
pub(crate) mod kept;
pub(crate) mod tries;

/// How the service is asked.
pub(crate) type Door<'a> = &'a dyn Fn(&Ask) -> Answer;

type Result<T> = std::result::Result<T, Failure>;

/// How long a file stays in the trash of its folder.
const TRASH_DAYS: u64 = 30;
const DAY: u64 = 86_400;

/// The locks tried of one folder: two are there when two machines changed it
/// apart, and each costs what a password costs. More, for whoever has the
/// account may leave locks that nothing opens before the good one.
const MOST_LOCKS: usize = 16;

/// What a new password does, and what it does not.
pub(crate) const CHANGED: &str = "The password of the private folder is changed. The old one still opens what was sealed until now, to whoever has the account: if somebody knows it, make a new folder and move the files there.";

/// The title of a hidden folder is sealed as the name of no file.
const TITLE: RandomId = [0; 16];

fn usage(why: impl std::fmt::Display) -> Failure {
    Failure::Usage(why.to_string())
}

fn asked(door: Door<'_>, ask: &Ask) -> Result<Value> {
    serde_json::from_str(&door(ask)?).map_err(usage)
}

fn bytes(value: &Value) -> Option<Vec<u8>> {
    BASE64.decode(value.as_str()?).ok()
}

/// The fewest characters of a password. Whoever has the account has the locks,
/// and tries as many as its machine can: nothing else stops that one.
pub(crate) const SHORTEST: usize = 12;

/// How much Argon2 costs here: next to nothing in tests. Twice what the
/// account's own passphrase costs, in time and not in memory: a phone has to.
const fn params() -> KdfParams {
    if cfg!(test) {
        KdfParams::INSECURE_FOR_TESTS
    } else {
        KdfParams {
            iterations: 6,
            ..KdfParams::RECOMMENDED
        }
    }
}

/// `password` as a private folder may have one.
pub(crate) fn check_password(password: &str) -> Result<()> {
    let long = password.chars().count();
    if !(SHORTEST..=MAX_PASSPHRASE_CHARS).contains(&long) {
        return Err(usage(format!(
            "the password of a private folder has {SHORTEST} to {MAX_PASSPHRASE_CHARS} characters"
        )));
    }
    if password.chars().all(|one| one.is_ascii_digit()) {
        return Err(usage(
            "the password of a private folder is more than digits: a few words are easy to keep",
        ));
    }
    Ok(())
}

/// A folder as the account shows it, closed.
#[derive(Clone, Debug)]
pub(crate) struct Locked {
    pub(crate) id: RandomId,
    /// Its title; `None` for a hidden one, and for one nothing opens any more.
    pub(crate) title: Option<String>,
    locks: Vec<Lock>,
    pub(crate) files: u64,
    pub(crate) bytes: u64,
}

#[derive(Clone, Debug)]
struct Lock {
    title: Option<String>,
    hidden: Vec<u8>,
    sealed: Vec<u8>,
}

impl Locked {
    /// Whether no screen may say that it is there.
    pub(crate) const fn is_hidden(&self) -> bool {
        self.title.is_none() && !self.locks.is_empty()
    }

    /// Open it, or `None` when that is not its password.
    pub(crate) fn open(&self, password: &str) -> Option<Open> {
        self.locks.iter().take(MOST_LOCKS).find_map(|lock| {
            let key = FolderKey::unlock(self.id, password, &lock.sealed).ok()?;
            let title = match &lock.title {
                Some(title) => title.clone(),
                None => String::from_utf8(key.open_name(&TITLE, &lock.hidden).ok()?).ok()?,
            };
            Some(Open {
                key,
                title,
                hidden: lock.title.is_none(),
                lock: lock.sealed.clone(),
            })
        })
    }
}

/// The folders of the account, by title, and whether a new one is hidden when
/// nobody says.
pub(crate) fn all(door: Door<'_>) -> Result<(Vec<Locked>, bool)> {
    let told = asked(door, &Ask::new("private", &[]))?;
    let lock = |value: &Value| {
        Some(Lock {
            title: value["title"].as_str().map(str::to_owned),
            hidden: bytes(&value["hidden"]).unwrap_or_default(),
            sealed: bytes(&value["lock"])?,
        })
    };
    let folder = |value: &Value| {
        let locks: Vec<Lock> = value["locks"].as_array()?.iter().filter_map(lock).collect();
        Some(Locked {
            id: id_from(value["id"].as_str()?)?,
            title: locks.first().and_then(|lock| lock.title.clone()),
            locks,
            files: value["files"].as_u64()?,
            bytes: value["bytes"].as_u64()?,
        })
    };
    let rows = told["folders"].as_array().into_iter().flatten();
    let mut folders: Vec<Locked> = rows.filter_map(folder).collect();
    folders.sort_by_key(|folder| (folder.title.as_ref().map(|t| t.to_lowercase()), folder.id));
    Ok((folders, told["hides_new"].as_bool() == Some(true)))
}

/// Make a new folder, open.
pub(crate) fn create(door: Door<'_>, title: &str, hidden: bool, password: &str) -> Result<Open> {
    check_password(password)?;
    let title = check_title(title).map_err(usage)?.to_owned();
    let key = FolderKey::new(folder::random_id().map_err(usage)?).map_err(usage)?;
    let lock = key.lock(password, params()).map_err(usage)?;
    let open = Open {
        key,
        title,
        hidden,
        lock,
    };
    open.say_lock(door)?;
    Ok(open)
}

/// One file of an open folder.
#[derive(Clone, Debug)]
pub(crate) struct File {
    /// What it is in the account: under several names where two machines moved
    /// it apart, the newest first.
    paths: Vec<String>,
    pub(crate) id: RandomId,
    /// Where it is in the folder.
    pub(crate) name: String,
    /// When it was put in the folder's trash.
    pub(crate) trashed: Option<u64>,
    changed: u64,
    pub(crate) size: u64,
    pub(crate) modified: u64,
    pub(crate) here: bool,
}

/// A folder and what opens it.
#[derive(Clone, Debug)]
pub(crate) struct Open {
    key: FolderKey,
    pub(crate) title: String,
    pub(crate) hidden: bool,
    lock: Vec<u8>,
}

/// What became of the files of a move.
#[derive(Clone, Debug, Default)]
pub(crate) struct Moved {
    pub(crate) done: u64,
    /// Each file that stayed, and why.
    pub(crate) failed: Vec<(String, String)>,
}

/// Where else the account has what is to be moved in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Copies {
    files: BTreeMap<String, Known>,
    /// The files of the same content that stay in clear.
    pub(crate) stay: BTreeSet<String>,
    /// The accounts that have, or had, a folder one of them is in.
    pub(crate) with: BTreeSet<String>,
}

#[derive(Clone, Debug)]
struct Known {
    made: u64,
    /// Its places in the albums this account shares.
    also: Vec<String>,
}

impl Copies {
    pub(crate) fn of(door: Door<'_>, paths: &[&str]) -> Result<Self> {
        let told = Unsaid::new(&json!({ "paths": paths }));
        let told = asked(door, &Ask::new("private-copies", &[]).with_unsaid(told))?;
        let mut copies = Self::default();
        for row in told["files"].as_array().into_iter().flatten() {
            let all = |key: &str| {
                let rows = row[key].as_array().into_iter().flatten();
                let rows = rows.filter_map(|one| one.as_str().map(str::to_owned));
                rows.collect::<Vec<_>>()
            };
            let from = row["from"].as_str().unwrap_or_default().to_owned();
            copies.stay.extend(all("stay"));
            copies.with.extend(all("with"));
            let made = row["made"].as_u64().unwrap_or(0);
            let also = all("also");
            copies.files.insert(from, Known { made, also });
        }
        // Two of the same content that both go in.
        copies.stay.retain(|path| !paths.contains(&path.as_str()));
        Ok(copies)
    }

    /// What a person is to know before the move, if anything.
    pub(crate) fn said(&self) -> Option<String> {
        const MOST: usize = 10;
        let mut said = Vec::new();
        if !self.stay.is_empty() {
            let some: Vec<&str> = self.stay.iter().take(MOST).map(String::as_str).collect();
            let more = if self.stay.len() > MOST { "…" } else { "" };
            said.push(format!(
                "The same content stays readable here: {}{more}",
                some.join(", ")
            ));
        }
        if !self.with.is_empty() {
            let with: Vec<&str> = self.with.iter().map(String::as_str).collect();
            said.push(format!(
                "Accounts that keep the copy they have: {}",
                with.join(", ")
            ));
        }
        (!said.is_empty()).then(|| said.join("\n"))
    }
}

impl Open {
    pub(crate) const fn id(&self) -> &RandomId {
        self.key.id()
    }

    fn told(&self, mut value: Value) -> Unsaid {
        value["proof"] = BASE64.encode(self.key.proof().expose()).into();
        Unsaid::new(&value)
    }

    fn ask(&self, what: &str, form: &[(&str, &str)], told: Value) -> Ask {
        let id = id_text(self.id());
        let mut whole = vec![("id", id.as_str())];
        whole.extend_from_slice(form);
        Ask::new(what, &whole).with_unsaid(self.told(told))
    }

    fn say_lock(&self, door: Door<'_>) -> Result<()> {
        let mut told = json!({ "lock": BASE64.encode(&self.lock) });
        if self.hidden {
            let sealed = self.key.seal_name(&TITLE, self.title.as_bytes());
            told["hidden"] = BASE64.encode(sealed.map_err(usage)?).into();
        } else {
            told["title"] = self.title.clone().into();
        }
        door(&self.ask("private.lock", &[], told)).map(drop)
    }

    /// Refuse when another machine changed the password since this was opened:
    /// what is written from it would bring the old one back.
    pub(crate) fn still(&self, door: Door<'_>) -> Result<()> {
        let (folders, _) = all(door)?;
        let mine = folders.iter().find(|folder| folder.id == *self.id());
        let mut locks = mine.iter().flat_map(|folder| &folder.locks);
        if locks.any(|lock| lock.sealed == self.lock) {
            return Ok(());
        }
        Err(usage("its password was changed since: open it again"))
    }

    /// Give it another title, hide it or show it, change its password.
    pub(crate) fn change(
        &self,
        door: Door<'_>,
        title: &str,
        hidden: bool,
        password: Option<&str>,
    ) -> Result<Self> {
        self.still(door)?;
        let lock = match password {
            Some(password) => {
                check_password(password)?;
                self.key.lock(password, params()).map_err(usage)?
            }
            None => self.lock.clone(),
        };
        let next = Self {
            key: self.key.clone(),
            title: check_title(title).map_err(usage)?.to_owned(),
            hidden,
            lock,
        };
        next.say_lock(door)?;
        Ok(next)
    }

    fn sealed_path(
        &self,
        file: &RandomId,
        name: &str,
        trashed: Option<u64>,
        made: u64,
    ) -> Result<String> {
        itsanas_store::path::validate(name).map_err(usage)?;
        let mut inside = Zeroizing::new(now_unix().to_le_bytes().to_vec());
        inside.extend_from_slice(&trashed.unwrap_or(0).to_le_bytes());
        inside.extend_from_slice(&made.to_le_bytes());
        inside.extend_from_slice(name.as_bytes());
        let sealed = self.key.seal_name(file, &inside).map_err(usage)?;
        object_path(self.id(), file, &sealed).map_err(usage)
    }

    fn opened(&self, row: &Value) -> Option<File> {
        let path = row["path"].as_str()?;
        let (_, id, sealed) = object_at(path)?;
        let inside = self.key.open_name(&id, &sealed).ok()?;
        let (changed, rest) = inside.split_first_chunk::<8>()?;
        let (trashed, rest) = rest.split_first_chunk::<8>()?;
        let (made, name) = rest.split_first_chunk::<8>()?;
        Some(File {
            paths: vec![path.to_owned()],
            id,
            name: String::from_utf8(name.to_vec()).ok()?,
            trashed: Some(u64::from_le_bytes(*trashed)).filter(|at| *at > 0),
            changed: u64::from_le_bytes(*changed),
            size: folder::clear_size(row["size"].as_u64()?)?,
            modified: u64::from_le_bytes(*made),
            here: row["here"].as_bool()?,
        })
    }

    /// Everything in it, its trash included, by name.
    pub(crate) fn files(&self, door: Door<'_>) -> Result<Vec<File>> {
        let told = asked(
            door,
            &Ask::new("private-files", &[("id", &id_text(self.id()))]),
        )?;
        let mut found: BTreeMap<RandomId, File> = BTreeMap::new();
        for row in told["files"].as_array().into_iter().flatten() {
            let Some(mut file) = self.opened(row) else {
                continue;
            };
            if let Some(other) = found.remove(&file.id) {
                let newest = (file.changed, &file.paths) > (other.changed, &other.paths);
                let (mut first, second) = if newest { (file, other) } else { (other, file) };
                first.paths.extend(second.paths);
                file = first;
            }
            found.insert(file.id, file);
        }
        let mut files: Vec<File> = found.into_values().collect();
        files.sort_by_cached_key(|file| (file.name.to_lowercase(), file.id));
        Ok(files)
    }

    /// Put those of its trash whose days are over out of it for good.
    pub(crate) fn empty_old(&self, door: Door<'_>) -> Result<()> {
        let now = now_unix();
        let over = |at: u64| now.saturating_sub(at) > TRASH_DAYS * DAY;
        let old = self.files(door)?;
        let old: Vec<File> = old
            .into_iter()
            .filter(|file| file.trashed.is_some_and(over))
            .collect();
        self.delete(door, &old)
    }

    /// Give each file the name beside it, and take it out of the trash or put
    /// it there. A name another file has gets a number: two of one name cannot
    /// be told apart, and the wrong one would be deleted.
    pub(crate) fn rename(
        &self,
        door: Door<'_>,
        names: &[(File, String)],
        trashed: Option<u64>,
    ) -> Result<()> {
        let mut taken = if trashed.is_none() {
            let mut files = self.files(door)?;
            files.retain(|file| {
                file.trashed.is_none() && names.iter().all(|(mine, _)| mine.id != file.id)
            });
            files.iter().map(|file| file.name.to_lowercase()).collect()
        } else {
            BTreeSet::new()
        };
        // Every name before any is changed: one too long stops them all.
        let mut moves = Vec::new();
        let mut older = Vec::new();
        for (file, name) in names {
            let name = match trashed {
                None => Self::free(name, &mut taken),
                Some(_) => name.clone(),
            };
            let to = self.sealed_path(&file.id, &name, trashed, file.modified)?;
            moves.push(json!({ "from": file.paths[0], "to": to }));
            older.extend(file.paths[1..].iter().cloned());
        }
        if !moves.is_empty() {
            door(&self.ask("private.rename", &[], json!({ "moves": moves })))?;
        }
        self.delete_paths(door, &older)
    }

    /// Delete files for good.
    pub(crate) fn delete(&self, door: Door<'_>, files: &[File]) -> Result<()> {
        let paths: Vec<String> = files.iter().flat_map(|file| file.paths.clone()).collect();
        self.delete_paths(door, &paths)
    }

    fn delete_paths(&self, door: Door<'_>, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        door(&self.ask("private.delete", &[], json!({ "paths": paths }))).map(drop)
    }

    /// `name`, or the same with a number when the folder has one of that name.
    fn free(name: &str, taken: &mut BTreeSet<String>) -> String {
        let (folder, last) = name
            .rsplit_once('/')
            .map_or((String::new(), name), |(at, last)| (format!("{at}/"), last));
        let (stem, ending) = match last.rsplit_once('.') {
            Some((stem, ending)) if !stem.is_empty() => (stem, format!(".{ending}")),
            _ => (last, String::new()),
        };
        let numbered = (2..).map(|n| format!("{folder}{stem} ({n}){ending}"));
        let mut names = std::iter::once(name.to_owned()).chain(numbered);
        let free = names
            .find(|name| !taken.contains(&name.to_lowercase()))
            .unwrap_or_default();
        taken.insert(free.to_lowercase());
        free
    }

    fn taken(&self, door: Door<'_>) -> Result<BTreeSet<String>> {
        let files = self.files(door)?;
        let live = files.iter().filter(|file| file.trashed.is_none());
        Ok(live.map(|file| file.name.to_lowercase()).collect())
    }

    /// Move files of the account in, each `(path, name in the folder)`, whatever
    /// copies stay.
    #[cfg(test)]
    pub(crate) fn take(&self, door: Door<'_>, files: &[(String, String)]) -> Result<Moved> {
        let paths: Vec<&str> = files.iter().map(|(from, _)| &**from).collect();
        self.take_known(door, files, &Copies::of(door, &paths)?)
    }

    /// Move files of the account in, each `(path, name in the folder)`, once a
    /// person was told of the `copies`.
    pub(crate) fn take_known(
        &self,
        door: Door<'_>,
        files: &[(String, String)],
        copies: &Copies,
    ) -> Result<Moved> {
        let mut taken = self.taken(door)?;
        let mut told = Vec::new();
        for (from, name) in files {
            let known = copies.files.get(from);
            let made = known.map_or_else(now_unix, |known| known.made);
            let id = folder::random_id().map_err(usage)?;
            let to = self.sealed_path(&id, &Self::free(name, &mut taken), None, made)?;
            let key = BASE64.encode(self.key.file(&id).expose());
            let also = known.map(|known| &known.also);
            told.push(json!({ "from": from, "to": to, "key": key, "also": also }));
        }
        let names: Vec<&String> = files.iter().map(|(from, _)| from).collect();
        self.moved(door, "private.take", &told, &names)
    }

    /// Have files be ordinary ones of the account again, each `(file, path)`.
    pub(crate) fn give_back(&self, door: Door<'_>, files: &[(File, String)]) -> Result<Moved> {
        let told: Vec<Value> = files
            .iter()
            .map(|(file, to)| {
                let key = BASE64.encode(self.key.file(&file.id).expose());
                json!({
                    "path": file.paths[0],
                    "to": to,
                    "key": key,
                    "made": file.modified,
                    "older": file.paths[1..],
                })
            })
            .collect();
        let names: Vec<&String> = files.iter().map(|(file, _)| &file.name).collect();
        self.moved(door, "private.back", &told, &names)
    }

    fn moved(
        &self,
        door: Door<'_>,
        what: &str,
        files: &[Value],
        names: &[&String],
    ) -> Result<Moved> {
        if files.is_empty() {
            return Ok(Moved::default());
        }
        let told = asked(door, &self.ask(what, &[], json!({ "files": files })))?;
        let failed = |row: &Value| {
            let at = usize::try_from(row["at"].as_u64()?).ok()?;
            let why = row["why"].as_str()?.to_owned();
            Some(((*names.get(at)?).clone(), why))
        };
        let rows = told["failed"].as_array().into_iter().flatten();
        Ok(Moved {
            done: told["done"].as_u64().unwrap_or(0),
            failed: rows.filter_map(failed).collect(),
        })
    }

    /// Have `file` on this machine to be read, fetched when it is elsewhere.
    pub(crate) fn bring(door: Door<'_>, file: &File) -> Result<()> {
        door(&Ask::new("private-open", &[("path", &file.paths[0])])).map(drop)
    }

    /// Some bytes of a file that is here, from the record `at` is in; at its
    /// end, none.
    pub(crate) fn read(&self, door: Door<'_>, file: &File, at: u64) -> Result<Vec<u8>> {
        if at >= file.size {
            return Ok(Vec::new());
        }
        let first = at / folder::RECORD as u64;
        let ask = Ask::new(
            "private-part",
            &[("path", &file.paths[0]), ("from", &first.to_string())],
        );
        let sealed = BASE64.decode(door(&ask)?).map_err(usage)?;
        let whole = sealed_size(file.size);
        let key: FileKey = self.key.file(&file.id);
        let mut clear = Vec::with_capacity(sealed.len());
        for (number, record) in (first..).zip(sealed.chunks(SEALED_RECORD)) {
            let opened = key.open(number, whole, record);
            clear.extend(opened.map_err(|_| usage("this file does not open: it is damaged"))?);
        }
        let skip = usize::try_from(at - first * folder::RECORD as u64).unwrap_or(0);
        if skip >= clear.len() {
            return Err(usage("this file is not here whole: open it again"));
        }
        Ok(clear.split_off(skip))
    }

    /// Begin a file of what is sealed into it piece by piece, in `home`.
    pub(crate) fn begin(&self, home: &Path, name: &str, modified: Option<u64>) -> Result<Coming> {
        // Said before a film is sent whole for nothing.
        self.sealed_path(&TITLE, name, None, 0)?;
        let id = folder::random_id().map_err(usage)?;
        let word = id_text(&folder::random_id().map_err(usage)?);
        let place = staged(home, &word)?;
        let file = std::fs::File::create_new(&place).map_err(usage)?;
        Ok(Coming {
            into: Sealing::new(self.key.file(&id), std::io::BufWriter::new(file)),
            id,
            word,
            place,
            name: name.to_owned(),
            modified,
        })
    }

    /// Make a file of the folder of what came whole.
    pub(crate) fn end(&self, door: Door<'_>, mut coming: Coming) -> Result<String> {
        coming.into.finish().map_err(usage)?;
        let name = Self::free(&coming.name, &mut self.taken(door)?);
        let made = coming.modified.unwrap_or_else(now_unix);
        let path = self.sealed_path(&coming.id, &name, None, made)?;
        let form = [("path", path.as_str()), ("staged", &coming.word)];
        door(&self.ask("private.put", &form, json!({})))?;
        Ok(name)
    }
}

const fn sealed_size(clear: u64) -> u64 {
    let records = clear.div_ceil(folder::RECORD as u64);
    let records = if records == 0 { 1 } else { records };
    clear + records * (SEALED_RECORD - folder::RECORD) as u64
}

/// A file being sealed as it comes; what came goes when it does not end.
#[derive(Debug)]
pub(crate) struct Coming {
    pub(crate) into: Sealing<std::io::BufWriter<std::fs::File>>,
    id: RandomId,
    word: String,
    place: std::path::PathBuf,
    name: String,
    modified: Option<u64>,
}

impl Drop for Coming {
    fn drop(&mut self) {
        // Taken by the service already when it ended well.
        let _ = std::fs::remove_file(&self.place);
    }
}

/// The files `path` of the account is: itself, or each under it when it ends
/// with `/`; with the name each takes in a folder, its own folders kept.
pub(crate) fn expand(door: Door<'_>, path: &str) -> Result<Vec<(String, String)>> {
    let last = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    let Some(top) = path.strip_suffix('/') else {
        return Ok(vec![(path.to_owned(), last(path))]);
    };
    let above = top.len() - last(top).len();
    let mut found = Vec::new();
    let mut left = vec![top.to_owned()];
    while let Some(at) = left.pop() {
        let level: Value = serde_json::from_str(&level(door, &at)?).map_err(usage)?;
        let paths = |key: &str| -> Vec<String> {
            let rows = level[key].as_array().into_iter().flatten();
            rows.filter_map(|row| Some(row["path"].as_str()?.to_owned()))
                .collect()
        };
        left.extend(paths("folders"));
        for path in paths("files") {
            let name = path[above..].to_owned();
            found.push((path, name));
        }
    }
    Ok(found)
}

/// What lies at `at` of the account, to choose what goes in: its folders, then
/// its files.
pub(crate) fn level(door: Door<'_>, at: &str) -> Answer {
    door(&Ask::new("private-level", &[("at", at)]))
}

#[cfg(test)]
mod tests;
