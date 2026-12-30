//! An iPhone's photo library, sent to the account by itself.
//!
//! Only the application can read the library, and it reads a photo by writing
//! it out, from iCloud when the phone kept a small copy alone: so it lists
//! what is there without opening anything, copies what it is asked for, and
//! this module decides which, where it goes and what is remembered.
//!
//! # One way
//!
//! As a folder of an Android phone ([`crate::phone_folder`]): a photo deleted
//! on the phone stays in the account, and one deleted from the account does
//! not come back from the phone. The account's own copy here goes once other
//! machines proved theirs, since the library has the photo.
//!
//! # The record
//!
//! One line per photo, `modified<TAB>id` then `<TAB>name<TAB>content<TAB>path`
//! for each of its files, appended once the store has them; the last line of an id wins.
//! The system changes a photo's date for a heart as for an edit, so what is
//! sent again is compared with what is there, and nothing is written for a
//! heart.

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use itsanas_node::{Node, NodeError};
use itsanas_store::StoreError;
use itsanas_store::catalogue::Presence;
use itsanas_store::gallery;
use serde_json::{Value, json};

use super::account_files::{shown, write_file};
use super::thumbs;
use crate::importing::{Account, Place};
use crate::phone_folder::{self, FolderFile};
use crate::shell::{Answer, Failure};

/// What was sent, in the node's home.
const RECORD: &str = "phone-roll";
/// Whether the library is sent, and the folder it goes to.
const CHOICE: &str = "phone-roll.json";
/// What the folder is called when nothing says otherwise.
const CALLED: &str = "iPhone";
/// The photos asked for at once; the application asks again.
const MOST_ASKED: usize = 1_000;
/// What this phone may hold that no other machine has: past it, sending goes
/// before bringing more, or a first run would fill the phone twice.
const MOST_ALONE: u64 = 2 * 1024 * 1024 * 1024;
/// The photos freed in one go: iOS asks the person once for each.
const MOST_FREED: usize = 500;

/// What the application last said, and how far the sending is, for the
/// settings page: the node's home it is about, and the words.
static FAR: Mutex<Option<(PathBuf, Far)>> = Mutex::new(None);

#[derive(Clone, Debug, Default)]
struct Far {
    total: usize,
    sent: usize,
    held: bool,
    refused: Option<String>,
    /// The application's own words: what iOS allows, what it waits for.
    said: serde_json::Map<String, Value>,
}

fn with_far<T>(home: &Path, body: impl FnOnce(&mut Far) -> T) -> T {
    let mut far = FAR.lock().unwrap_or_else(PoisonError::into_inner);
    if far.as_ref().is_none_or(|(of, _)| of != home) {
        *far = Some((home.to_owned(), Far::default()));
    }
    let far = far.get_or_insert_with(Default::default);
    body(&mut far.1)
}

fn choice(home: &Path) -> Value {
    std::fs::read(home.join(CHOICE))
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_else(|| json!({}))
}

fn is_on(home: &Path) -> bool {
    choice(home)["on"] == true
}

fn choose(home: &Path, key: &str, value: Value) -> Result<(), Failure> {
    let mut all = choice(home);
    all[key] = value;
    crate::home_files::replace(home, CHOICE, all.to_string())
        .map_err(|error| Failure::Usage(format!("could not keep the choice: {error}")))
}

/// Send the library of this phone to the account from now on, or stop. What
/// was sent stays where it is.
///
/// # Errors
///
/// When the choice cannot be kept.
pub fn roll_set(node: &Node, on: bool) -> Result<(), Failure> {
    choose(&node.home, "on", on.into())
}

/// What the application says of the library: `access` (`all`, `some`, `none`),
/// what it waits for, how far a freeing is.
///
/// # Errors
///
/// When `said` is no JSON object.
pub fn roll_say(node: &Node, said: &str) -> Answer {
    let Value::Object(words) = read(said)? else {
        return Err(usage("that says nothing of the library"));
    };
    with_far(&node.home, |far| far.said.extend(words));
    Ok("{}".to_owned())
}

/// The library as the settings page shows it.
#[must_use]
pub fn roll_state(node: &Node) -> String {
    with_far(&node.home, |far| {
        let mut state = far.said.clone();
        state.extend([
            ("on".to_owned(), is_on(&node.home).into()),
            ("total".to_owned(), far.total.into()),
            ("sent".to_owned(), far.sent.into()),
            ("held".to_owned(), far.held.into()),
            ("refused".to_owned(), json!(far.refused)),
        ]);
        Value::from(state).to_string()
    })
}

/// One photo or film of the library, as the application lists it.
#[derive(Clone, Debug)]
struct Listed {
    id: String,
    /// In milliseconds, as the system counts.
    modified: u64,
    /// In seconds.
    created: u64,
    film: bool,
}

/// What was sent of a photo, and when it had changed.
#[derive(Clone, Debug, Default)]
struct Sent {
    modified: u64,
    files: Vec<SentFile>,
}

#[derive(Clone, Debug)]
struct SentFile {
    /// What the phone calls it.
    name: String,
    content: [u8; 32],
    /// Where the account has it.
    path: String,
}

fn usage(why: &str) -> Failure {
    Failure::Usage(why.to_owned())
}

fn read(text: &str) -> Result<Value, Failure> {
    serde_json::from_str(text)
        .map_err(|error| Failure::Usage(format!("not what the library says: {error}")))
}

fn rows(listing: &Value) -> Result<&Vec<Value>, Failure> {
    listing["photos"]
        .as_array()
        .ok_or_else(|| usage("a library is a list"))
}

fn listed(row: &Value) -> Result<Listed, Failure> {
    let number = |at: usize| row[at].as_u64();
    match (row[0].as_str(), number(1), number(2), number(3)) {
        (Some(id), Some(modified), Some(created), Some(film))
            if !id.is_empty() && !id.contains(char::is_control) =>
        {
            Ok(Listed {
                id: id.to_owned(),
                modified,
                created,
                film: film == 1,
            })
        }
        _ => Err(Failure::Usage(format!("not a photo of the library: {row}"))),
    }
}

fn record(home: &Path) -> HashMap<String, Sent> {
    let text = std::fs::read(home.join(RECORD)).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    // A line cut by the phone ending the app has no end: that photo is sent
    // again, and found to be there.
    let whole = text.rfind('\n').map_or("", |end| &text[..end]);
    let line = |line: &str| {
        let mut words = line.split('\t').map(str::to_owned);
        let modified = words.next()?.parse().ok()?;
        let id = words.next()?;
        let mut files = Vec::new();
        while let (Some(name), Some(content), Some(path)) =
            (words.next(), words.next(), words.next())
        {
            let content = *blake3::Hash::from_hex(content).ok()?.as_bytes();
            files.push(SentFile {
                name,
                content,
                path,
            });
        }
        Some((id, Sent { modified, files }))
    };
    whole.lines().filter_map(line).collect()
}

/// Which photos of the library the application should copy next, in the order
/// they are to go in: the last photos first, the films after them. `asked` is
/// `{"photos": [[id, modified, created, film], ...]}`.
///
/// `held` says that enough waits here for another machine: send first.
///
/// # Errors
///
/// When the listing makes no sense, or the store cannot be read.
pub fn roll_wanted(node: &Node, asked: &str) -> Answer {
    if !is_on(&node.home) {
        return Ok(json!({ "on": false, "held": false, "wanted": [] }).to_string());
    }
    let asked = read(asked)?;
    let rows = rows(&asked)?;
    let sent = record(&node.home);
    let mut wanted = Vec::new();
    for row in rows {
        let photo = listed(row)?;
        if sent.get(&photo.id).map(|sent| sent.modified) != Some(photo.modified) {
            wanted.push(photo);
        }
    }
    wanted.sort_by_key(|photo| (photo.film, std::cmp::Reverse(photo.created)));
    let held = alone(node)? > MOST_ALONE;
    with_far(&node.home, |far| {
        far.total = rows.len();
        far.sent = rows.len() - wanted.len();
        far.held = held;
    });
    let ids: Vec<_> = wanted
        .iter()
        .take(MOST_ASKED)
        .map(|photo| photo.id.as_str())
        .collect();
    Ok(json!({ "on": true, "held": held, "wanted": ids }).to_string())
}

/// The bytes no other machine is known to hold.
fn alone(node: &Node) -> Result<u64, Failure> {
    let now = itsanas_discover::now_unix();
    let coverage = node.store.coverage(now)?;
    let on_disk = node.store.stats()?.bytes_on_disk;
    Ok(crate::left_to_send::left(&node.home, &coverage, on_disk, now).bytes)
}

/// One photo the application copied out of the library.
struct Copied {
    id: String,
    modified: u64,
    /// When it was taken, in seconds, and the same as the person's clock had it.
    created: u64,
    clock: i64,
    files: Vec<CopiedFile>,
}

struct CopiedFile {
    name: String,
    source: PathBuf,
    /// A small picture of it, drawn by the phone.
    small: Option<PathBuf>,
}

fn copied(row: &Value) -> Result<Copied, Failure> {
    let bad = || Failure::Usage(format!("not a photo of the library: {row}"));
    let Listed {
        id,
        modified,
        created,
        ..
    } = listed(&json!([row["id"], row["modified"], row["created"], 0]))?;
    let file = |file: &Value| {
        let source = file["source"].as_str()?;
        let name: String = file["name"]
            .as_str()?
            .chars()
            .map(|c| if c == '/' || c.is_control() { '_' } else { c })
            .collect();
        Some(CopiedFile {
            name,
            source: source.into(),
            small: file["small"].as_str().map(Into::into),
        })
    };
    let files = row["files"].as_array().ok_or_else(bad)?;
    let files: Option<Vec<_>> = files.iter().map(file).collect();
    Ok(Copied {
        id,
        modified,
        created: if created == 0 {
            modified / 1000
        } else {
            created
        },
        clock: row["clock"].as_i64().unwrap_or(0),
        files: files.filter(|files| !files.is_empty()).ok_or_else(bad)?,
    })
}

impl Copied {
    /// Where a file of it goes in the phone's own folder.
    fn within(&self, name: &str) -> String {
        let clock = if self.clock > 0 {
            self.clock
        } else {
            i64::try_from(self.created).unwrap_or(0)
        };
        let (year, month, _) = gallery::civil(clock.div_euclid(86_400));
        format!("{year:04}/{month:02}/{name}")
    }
}

/// Put a batch of copies into the account: `[{"id", "modified", "created",
/// "clock", "files": [{"name", "source", "small"}]}]`. One segment for all of
/// it, and a photo is recorded once the store has every file of it.
///
/// A photo refused does not keep the others out; an account or a phone with no
/// room left does. The first refusal is in the answer.
///
/// # Errors
///
/// When the batch makes no sense, or the store or the record cannot be written.
pub fn roll_import(node: &Node, batch: &str) -> Answer {
    let batch = read(batch)?;
    let rows = batch.as_array().ok_or_else(|| usage("a batch is a list"))?;
    let photos = rows.iter().map(copied).collect::<Result<Vec<_>, _>>()?;
    if photos.is_empty() {
        return Ok(json!({ "imported": 0, "refused": null }).to_string());
    }
    let mut taking = Taking {
        node,
        folder: folder(node, &photos)?,
        account: Account::read(node)?,
        before: record(&node.home),
    };
    let mut lines = String::new();
    let mut paths = Vec::new();
    let (mut imported, mut refused, mut full) = (0_usize, None, false);
    for photo in &photos {
        match taking.photo(photo) {
            Ok(files) => {
                imported += 1;
                lines.push_str(&line(photo, &files));
                paths.extend(files.iter().map(|file| file.path.clone()));
                // The next of this batch writes over none of its files.
                let modified = photo.modified;
                taking
                    .before
                    .insert(photo.id.clone(), Sent { modified, files });
            }
            Err((why, is_full)) => {
                refused.get_or_insert(why);
                full = is_full;
                if full {
                    break;
                }
            }
        }
    }
    node.store.flush_segment()?;
    if imported > 0 {
        phone_folder::sent_in(node);
        append(&node.home, &lines).map_err(|error| super::trash_failed(&error))?;
        let ours = paths.iter().filter(|path| path.starts_with(&taking.folder));
        let dir = node.store.root();
        let may_go = itsanas_store::always::without(dir, ours.map(String::as_str));
        itsanas_store::freed::add_many(dir, may_go).map_err(|error| super::trash_failed(&error))?;
    }
    with_far(&node.home, |far| {
        far.sent += imported;
        far.refused.clone_from(&refused);
    });
    Ok(json!({ "imported": imported, "refused": refused, "full": full }).to_string())
}

fn line(photo: &Copied, files: &[SentFile]) -> String {
    let mut line = format!("{}\t{}", photo.modified, photo.id);
    for file in files {
        let content = blake3::Hash::from_bytes(file.content).to_hex();
        for word in [file.name.as_str(), content.as_str(), file.path.as_str()] {
            line.push('\t');
            line.push_str(word);
        }
    }
    line.push('\n');
    line
}

fn append(home: &Path, lines: &str) -> std::io::Result<()> {
    let path = home.join(RECORD);
    // After a line cut short, the next one begins a line of its own.
    let cut = std::fs::read(&path).is_ok_and(|text| text.last().is_some_and(|last| *last != b'\n'));
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if cut {
        file.write_all(b"\n")?;
    }
    file.write_all(lines.as_bytes())
}

/// The folder of the account this phone's library goes to, chosen once: two
/// iPhones that each send an `IMG_0001` are two folders, and the application
/// installed again goes on in its own.
fn folder(node: &Node, photos: &[Copied]) -> Result<String, Failure> {
    let named = choice(&node.home)["name"].as_str().map(str::to_owned);
    let name = if let Some(name) = named {
        name
    } else {
        let files: Vec<FolderFile> = photos
            .iter()
            .flat_map(|photo| photo.files.iter().map(move |file| (photo, file)))
            .filter_map(|(photo, file)| {
                Some(FolderFile {
                    path: photo.within(&file.name),
                    size: std::fs::metadata(&file.source).ok()?.len(),
                    modified: photo.modified,
                })
            })
            .collect();
        let name = phone_folder::name_for(node, CALLED, &[], &files)?;
        choose(&node.home, "name", name.as_str().into())?;
        name
    };
    Ok(format!("Phone/{name}/"))
}

/// What a batch goes into.
struct Taking<'a> {
    node: &'a Node,
    /// With its last slash.
    folder: String,
    account: Account,
    before: HashMap<String, Sent>,
}

impl Taking<'_> {
    /// Every file of `photo` in the account; or why one is not, and whether the
    /// next would not fit either.
    fn photo(&mut self, photo: &Copied) -> Result<Vec<SentFile>, (String, bool)> {
        let mut files = Vec::with_capacity(photo.files.len());
        for file in &photo.files {
            let sent = self.file(photo, file).map_err(|failure| {
                let full = matches!(failure, Taken::Full(_));
                let (Taken::Full(why) | Taken::This(why)) = failure;
                (format!("{}: {why}", file.name), full)
            })?;
            files.push(sent);
        }
        Ok(files)
    }

    fn file(&mut self, photo: &Copied, file: &CopiedFile) -> Result<SentFile, Taken> {
        let unread = |error: std::io::Error| Taken::This(error.to_string());
        let size = std::fs::metadata(&file.source).map_err(unread)?.len();
        let before = self.before.get(&photo.id);
        let before = before.and_then(|sent| sent.files.iter().find(|of| of.name == file.name));
        let mut content = None;
        if before.is_some() || self.account.sizes.contains(&size) {
            let mut hasher = blake3::Hasher::new();
            let source = std::fs::File::open(&file.source).map_err(unread)?;
            hasher.update_reader(source).map_err(unread)?;
            content = Some(*hasher.finalize().as_bytes());
        }
        // Sent already, as it is now: wherever the account put it since, the
        // trash or nowhere, it is not to come back.
        if let Some(before) = before.filter(|before| Some(before.content) == content) {
            return Ok(before.clone());
        }
        let there = |content, path: String| SentFile {
            name: file.name.clone(),
            content,
            path,
        };
        if let Some(content) = content
            && let Some(path) = self.account.shown.get(&content)
        {
            return Ok(there(content, path.clone()));
        }
        let own = before.and_then(|before| self.own(&photo.id, &before.path));
        let path = if let Some(own) = own {
            own
        } else {
            let wished = format!("{}{}", self.folder, photo.within(&file.name));
            let wished = itsanas_store::path::holdable(&wished);
            match (self.account.place(&wished, content), content) {
                (Some(Place::Free(path)), _) => path,
                (Some(Place::Trashed(path)), Some(content)) => return Ok(there(content, path)),
                (Some(Place::There), Some(content)) => return Ok(there(content, wished)),
                _ => return Err(Taken::This("too many files have this name".to_owned())),
            }
        };
        let source = file.source.to_string_lossy();
        let entry = write_file(self.node, &path, &source, Some(photo.created))?;
        if let Some(small) = file.small.as_ref().and_then(|at| std::fs::read(at).ok()) {
            // The photo is there without it, and the page draws its own.
            let _ = thumbs::put(
                self.node,
                &thumbs::key(self.node, &entry.content_hash),
                &small,
            );
        }
        self.account
            .note(path.clone(), entry.size, entry.content_hash, false);
        Ok(there(entry.content_hash, path))
    }

    /// `path`, when it is the photo `id`'s alone: an edit made again is a new
    /// version of it. A photo found in another folder of the account, or two
    /// alike on the phone, are not to be written over.
    fn own(&self, id: &str, path: &str) -> Option<String> {
        let others = self.before.iter().filter(|(other, _)| *other != id);
        let mut others = others.flat_map(|(_, sent)| &sent.files);
        (path.starts_with(&self.folder) && !others.any(|other| other.path == path))
            .then(|| path.to_owned())
    }
}

/// Why a file did not go in: this one, or no other would either.
enum Taken {
    This(String),
    Full(String),
}

impl From<Failure> for Taken {
    fn from(failure: Failure) -> Self {
        let full = matches!(
            &failure,
            Failure::Node(NodeError::Store(
                StoreError::OverBudget { .. } | StoreError::DiskFull { .. }
            ))
        );
        let why = failure.message();
        if full {
            Self::Full(why)
        } else {
            Self::This(why)
        }
    }
}

/// Which photos of the library (`listed`, as [`roll_wanted`] is given it) could
/// leave it, the oldest first: sent as they are now, taken before `before`, and
/// let go of by the account's store, which other machines proved once already. The application reads each again
/// and asks for the proof ([`super::offload_prove`]) before it deletes any.
///
/// `waiting` counts those that would be there too once other machines hold
/// them.
///
/// # Errors
///
/// When the account cannot be read.
pub fn roll_free(node: &Node, before: u64, listing: &str) -> Answer {
    let listing = read(listing)?;
    let rows = rows(&listing)?;
    let files: HashMap<String, _> = shown(node)?
        .0
        .into_iter()
        .map(|file| (file.path.clone(), file))
        .collect();
    let mut ready = Vec::new();
    let (mut waiting, mut waiting_bytes) = (0_usize, 0_u64);
    let mut record = record(&node.home);
    for row in rows {
        let photo = listed(row)?;
        let Some(sent) = record.remove(&photo.id) else {
            continue;
        };
        if sent.modified != photo.modified {
            continue;
        }
        let known: Option<Vec<_>> = sent
            .files
            .iter()
            // The account's file is another one since.
            .map(|sent| {
                files
                    .get(&sent.path)
                    .filter(|file| file.content_hash == sent.content)
            })
            .collect();
        let Some(known) = known.filter(|known| !known.is_empty() && photo.created < before) else {
            continue;
        };
        let bytes: u64 = known.iter().map(|file| file.size).sum();
        if known.iter().any(|file| file.presence == Presence::Local) {
            waiting += 1;
            waiting_bytes += bytes;
        } else {
            ready.push((photo, sent, bytes));
        }
    }
    ready.sort_by_key(|(photo, ..)| photo.created);
    let rows: Vec<_> = ready
        .iter()
        .take(MOST_FREED)
        .map(|(photo, sent, bytes)| {
            let files: BTreeMap<_, _> = sent.files.iter().map(|f| (&f.name, &f.path)).collect();
            json!({ "id": photo.id, "modified": photo.modified, "bytes": bytes, "files": files })
        })
        .collect();
    Ok(json!({
        "photos": rows,
        "ready": ready.len(),
        "waiting": waiting,
        "waitingBytes": waiting_bytes,
    })
    .to_string())
}

#[cfg(test)]
mod tests;
