//! `itsanas import` and the gallery's "Import a folder"
//! (`/api/photos/import`): a folder of this computer copied into the account,
//! and what Google Photos gives when it is left, with the dates, the albums
//! and the favourites it writes beside each photo ([`takeout`]).
//!
//! Nothing in the folder is changed. A photo the account has already, whatever
//! its name, is not written twice. An import cut short goes on from there: what
//! was done is found done.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use itsanas_node::config::format_size;
use itsanas_store::{albums, gallery};
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

mod takeout;

/// How long one stretch lasts, as going back to a date has them: the page
/// draws how far it is between two.
const STRETCH: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });
/// The most files one import takes: more than anybody's photos, and a bound on
/// what is kept in memory for a whole disk chosen by mistake.
const MOST: usize = 500_000;
/// How deep folders are followed.
const DEEPEST: usize = 40;
/// The files that could not be read, named one by one.
const NAMED: usize = 20;

/// One file to take.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    source: PathBuf,
    /// Its path in the account, unless another file has it.
    path: String,
    size: u64,
    made: Option<u64>,
    /// The albums it goes in, by name.
    album: Option<String>,
    favourite: bool,
    /// Whether its day was written beside it, and not read from the disk.
    dated: bool,
}

/// What a folder holds, as it would come in.
#[derive(Clone, Debug, Default)]
struct Plan {
    items: Vec<Item>,
    /// Whether Google Photos wrote it.
    takeout: bool,
    /// Those Google had in its trash, links, and what a machine keeps for
    /// itself.
    left_out: usize,
}

/// What was asked: the folder, where it goes, whether its folders of photos
/// become albums.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    home: PathBuf,
    folder: PathBuf,
    into: String,
    albums: bool,
}

/// An import under way, kept between two stretches.
struct Under {
    wanted: Wanted,
    plan: Plan,
    next: usize,
    done: usize,
    same: usize,
    failed: Vec<String>,
}

/// One at a time on a machine: the disk is the same for two.
static UNDER: Mutex<Option<Under>> = Mutex::new(None);
/// How far it is, for who asks while one long film is read, or whose last
/// answer was lost.
static FAR: Mutex<Option<(Wanted, Value)>> = Mutex::new(None);

/// The account's files, read once a stretch: read for each file, the import of
/// a whole life would read them as many times as there are photos.
#[derive(Default)]
struct Account {
    /// What each name holds, and whether it is in the trash.
    names: HashMap<String, ([u8; 32], bool)>,
    /// What is out of the trash, whatever its name.
    shown: HashSet<[u8; 32]>,
    /// A file of another size is new without being read twice.
    sizes: HashSet<u64>,
}

impl Account {
    fn read(node: &Node) -> Result<Self, Failure> {
        let hidden = crate::phone::purged_trash(node)?;
        let mut account = Self::default();
        for file in itsanas_store::catalogue(&node.store, &node.vault)?.files {
            let trashed = hidden.contains_key(&file.path);
            account.note(file.path, file.size, file.content_hash, trashed);
        }
        Ok(account)
    }

    fn note(&mut self, path: String, size: u64, content: [u8; 32], trashed: bool) {
        self.names.insert(path, (content, trashed));
        self.sizes.insert(size);
        if !trashed {
            self.shown.insert(content);
        }
    }

    /// Where `content` goes when `path` is asked for: that name, or the same
    /// with a number when another file has it.
    fn place(&self, path: &str, content: Option<[u8; 32]>) -> Option<Place> {
        let slash = path.rfind('/').map_or(0, |at| at + 1);
        let (stem, ending) = match path[slash..].rfind('.') {
            Some(dot) if dot > 0 => path.split_at(slash + dot),
            _ => (path, ""),
        };
        (1..=9_999).find_map(|turn| {
            let name = if turn == 1 {
                path.to_owned()
            } else {
                format!("{stem} ({turn}){ending}")
            };
            match self.names.get(&name) {
                None => Some(Place::Free(name)),
                Some((there, _)) if Some(*there) != content => None,
                Some((_, true)) => Some(Place::Trashed(name)),
                Some((_, false)) => Some(Place::There),
            }
        })
    }
}

/// What is at the name a file asks for.
enum Place {
    Free(String),
    /// This very file, already.
    There,
    /// This very file, in the trash, where it would go for good.
    Trashed(String),
}

/// A file of the folder being read, which says when it is the one at fault: a
/// bad sector of an old card stops that photo and no other.
struct Source {
    file: std::fs::File,
    broken: Option<String>,
}

impl Read for Source {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let read = self.file.read(into);
        if let Err(error) = &read {
            self.broken = Some(error.to_string());
        }
        read
    }
}

fn refuse(why: impl Into<String>) -> Failure {
    Failure::Usage(why.into())
}

impl Wanted {
    fn read(node: &Node, folder: &str, into: &str, albums: bool) -> Result<Self, Failure> {
        let folder = std::fs::canonicalize(folder.trim())
            .map_err(|error| refuse(format!("{folder} could not be opened: {error}")))?;
        if !folder.is_dir() {
            return Err(refuse(format!("{} is not a folder", folder.display())));
        }
        let within = |outer: &Path| {
            std::fs::canonicalize(outer)
                .is_ok_and(|outer| folder.starts_with(&outer) || outer.starts_with(&folder))
        };
        if folder.ancestors().any(holds_keys)
            || within(&node.home)
            || node.config.vault.as_deref().is_some_and(within)
        {
            return Err(refuse(
                "That folder holds ITSaNAS's own files: choose another.",
            ));
        }
        if node.config.folder.as_deref().is_some_and(within) {
            return Err(refuse(
                "That is the synchronised folder, or holds it: what is in it is in the account already.",
            ));
        }
        let into = into.trim().replace('\\', "/");
        let into = into.trim_matches('/');
        Ok(Self {
            home: node.home.clone(),
            into: if into.is_empty() {
                String::new()
            } else {
                itsanas_store::path::holdable(into)
            },
            folder,
            albums,
        })
    }

    /// Where it goes when nobody said: a folder of its own name.
    fn place(&self, plan: &Plan) -> String {
        if !self.into.is_empty() {
            return self.into.clone();
        }
        if plan.takeout {
            return "Google Photos".to_owned();
        }
        let name = self.folder.file_name().map(|name| name.to_string_lossy());
        itsanas_store::path::holdable(name.as_deref().unwrap_or("Imported"))
    }
}

/// Whether a node of ITSaNAS, this one or another of this machine, lives there.
fn holds_keys(folder: &Path) -> bool {
    folder.join("keystore.bin").is_file()
}

/// Every file under `folder`, by its folder.
fn walk(folder: &Path, left_out: &mut usize) -> Result<BTreeMap<PathBuf, Vec<PathBuf>>, Failure> {
    let mut found: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    let mut count = 0;
    let mut to_read = vec![(folder.to_owned(), 0)];
    while let Some((at, depth)) = to_read.pop() {
        let entries = match std::fs::read_dir(&at) {
            Ok(entries) => entries,
            Err(error) if depth == 0 => {
                return Err(refuse(format!(
                    "{} could not be read: {error}",
                    at.display()
                )));
            }
            Err(_) => {
                *left_out += 1;
                continue;
            }
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            // A link may lead out of what was chosen, or round and round.
            let Ok(kind) = entry.file_type() else {
                *left_out += 1;
                continue;
            };
            let hidden = name.to_string_lossy().starts_with('.');
            if hidden || itsanas_folder::scan::is_ignored(&name.to_string_lossy()) {
                *left_out += usize::from(kind.is_file());
            } else if kind.is_dir() && depth < DEEPEST && !holds_keys(&path) {
                to_read.push((path, depth + 1));
            } else if kind.is_file() {
                count += 1;
                if count > MOST {
                    return Err(refuse(format!(
                        "There are more than {MOST} files there: import one folder of it at a time."
                    )));
                }
                found.entry(at.clone()).or_default().push(path);
            } else {
                *left_out += 1;
            }
        }
    }
    for files in found.values_mut() {
        files.sort();
    }
    Ok(found)
}

fn plan(wanted: &Wanted) -> Result<Plan, Failure> {
    let mut plan = Plan::default();
    let found = walk(&wanted.folder, &mut plan.left_out)?;
    let google = takeout::Takeout::read(&found);
    plan.takeout = google.is_some();
    let place = wanted.place(&plan);
    if itsanas_store::deletion::is_reserved(&place) {
        return Err(refuse(
            "That name is kept for ITSaNAS itself: choose another.",
        ));
    }
    for (dir, files) in &found {
        let said = google.as_ref().and_then(|google| google.folder(dir));
        for source in files {
            let Ok(about) = std::fs::metadata(source) else {
                plan.left_out += 1;
                continue;
            };
            let name = source
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let shot = gallery::kind(&name).is_some();
            let mut item = Item {
                source: source.clone(),
                path: String::new(),
                size: about.len(),
                made: about
                    .modified()
                    .ok()
                    .and_then(|made| made.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|made| made.as_secs()),
                album: None,
                favourite: false,
                dated: false,
            };
            if let Some(said) = said {
                if takeout::is_beside(&name) {
                    continue;
                }
                let beside = said.of(&name);
                if beside.is_some_and(|beside| beside.trashed) {
                    plan.left_out += 1;
                    continue;
                }
                item.made = beside.map(|beside| beside.taken).or(item.made);
                item.dated = beside.is_some();
                item.favourite = beside.is_some_and(|beside| beside.favourite);
                item.album.clone_from(&said.album);
                let made = i64::try_from(item.made.unwrap_or(0)).unwrap_or(0);
                let (year, month, _) = gallery::civil(made.div_euclid(86_400));
                item.path = format!("{place}/{year:04}/{month:02}/{name}");
            } else {
                let under = source.strip_prefix(&wanted.folder).unwrap_or(source);
                let under = under
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                item.path = format!("{place}/{under}");
                if wanted.albums && shot && *dir != wanted.folder {
                    item.album = dir
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                }
            }
            item.path = itsanas_store::path::holdable(&item.path);
            plan.items.push(item);
        }
    }
    // Of a photo there twice, the one whose day is known comes in.
    plan.items.sort_by_key(|item| !item.dated);
    Ok(plan)
}

impl Under {
    fn begin(wanted: Wanted) -> Result<Self, Failure> {
        let plan = plan(&wanted)?;
        Ok(Self {
            wanted,
            plan,
            next: 0,
            done: 0,
            same: 0,
            failed: Vec::new(),
        })
    }

    fn look(&self) -> Value {
        let items = &self.plan.items;
        let albums: BTreeSet<&str> = items.iter().filter_map(|i| i.album.as_deref()).collect();
        let shots = items
            .iter()
            .filter(|item| gallery::kind(&item.path).is_some());
        json!({
            "folder": self.wanted.folder.to_string_lossy().trim_start_matches(r"\\?\"),
            "into": self.wanted.place(&self.plan),
            "files": items.len(),
            "photos": shots.count(),
            "bytes": items.iter().map(|item| item.size).sum::<u64>(),
            "albums": albums.len(),
            "favourites": items.iter().filter(|item| item.favourite).count(),
            "takeout": self.plan.takeout,
            "left_out": self.plan.left_out,
        })
    }

    fn far(&self) -> Value {
        json!({
            "files": self.plan.items.len(),
            "done": self.done,
            "same": self.same,
            "left": self.plan.items.len() - self.next,
            "failed": self.failed.len(),
            "why": self.failed.iter().take(NAMED).collect::<Vec<_>>(),
        })
    }

    /// Take files until `end`, then write which albums they are in.
    fn go(&mut self, node: &Node, end: Instant) -> Result<(), Failure> {
        let mut into: BTreeMap<Option<String>, BTreeSet<albums::Print>> = BTreeMap::new();
        let mut stopped = Ok(());
        let mut account = Account::read(node)?;
        self.fits(node, &account)?;
        crate::phone::refresh_old_pledges(node, std::time::SystemTime::now());
        node.bound_writes()?;
        while let Some(item) = self.plan.items.get(self.next).cloned() {
            match self.take(node, &mut account, &item) {
                Ok(content) => {
                    if gallery::kind(&item.path).is_some() {
                        let photo = albums::print(&content);
                        if item.favourite {
                            into.entry(None).or_default().insert(photo);
                        }
                        if item.album.is_some() {
                            into.entry(item.album).or_default().insert(photo);
                        }
                    }
                }
                Err(Taking::This(why)) => self.failed.push(format!("{}: {why}", item.path)),
                Err(Taking::All(failure)) => {
                    stopped = Err(failure);
                    break;
                }
            }
            self.next += 1;
            self.say_far();
            if Instant::now() >= end {
                break;
            }
        }
        node.store.flush_segment()?;
        for (name, photos) in into {
            // An album refused leaves its photos where they are.
            if let Err(why) = fill(node, name.as_deref(), &photos) {
                let why = format!("{}: {}", name.unwrap_or_default(), why.message());
                if !self.failed.contains(&why) {
                    self.failed.push(why);
                }
            }
        }
        self.say_far();
        stopped
    }

    fn say_far(&self) {
        *lock(&FAR) = Some((self.wanted.clone(), self.far()));
    }

    /// Whether this disk has room for what is not in the account yet.
    fn fits(&self, node: &Node, account: &Account) -> Result<(), Failure> {
        let new = |item: &&Item| !account.sizes.contains(&item.size);
        let to_go = self.plan.items[self.next..].iter();
        let needed: u64 = to_go.filter(new).map(|item| item.size).sum();
        let free = fs4::available_space(&node.home).unwrap_or(u64::MAX);
        if needed < free {
            return Ok(());
        }
        Err(refuse(format!(
            "These files take {} and this machine has {} free: import one folder of it at a time.",
            format_size(needed),
            format_size(free)
        )))
    }

    /// Bring one file in, unless the account has it; what its content is.
    fn take(
        &mut self,
        node: &Node,
        account: &mut Account,
        item: &Item,
    ) -> Result<[u8; 32], Taking> {
        let this = |error: std::io::Error| Taking::This(error.to_string());
        // A copy of a photo is the photo. Another file has its reason to be
        // where it is, though one like it is elsewhere.
        let mut content = None;
        if account.sizes.contains(&item.size) {
            let mut read = blake3::Hasher::new();
            std::fs::File::open(&item.source)
                .and_then(|file| read.update_reader(file).map(|_| ()))
                .map_err(this)?;
            let hash = *read.finalize().as_bytes();
            content = Some(hash);
            if gallery::kind(&item.path).is_some() && account.shown.contains(&hash) {
                self.same += 1;
                return Ok(hash);
            }
        }
        let path = match account.place(&item.path, content) {
            None => return Err(Taking::This("too many files have this name".to_owned())),
            Some(Place::There) => {
                self.same += 1;
                return Ok(content.unwrap_or_default());
            }
            Some(Place::Trashed(path)) => {
                let hash = content.unwrap_or_default();
                crate::trash::put_again(node, &path).map_err(Failure::from)?;
                account.note(path, item.size, hash, false);
                self.done += 1;
                return Ok(hash);
            }
            Some(Place::Free(path)) => path,
        };
        itsanas_store::path::validate(&path).map_err(|why| Taking::This(why.to_string()))?;
        node.store
            .check_room(&path, item.size)
            .map_err(Failure::from)?;
        let mut source = Source {
            file: std::fs::File::open(&item.source).map_err(this)?,
            broken: None,
        };
        let written = node.store.write_stream_dated(&path, &mut source, item.made);
        let entry = match (written, source.broken) {
            (Ok(entry), _) => entry,
            (Err(_), Some(why)) => return Err(Taking::This(why)),
            (Err(failure), None) => return Err(Taking::All(failure.into())),
        };
        account.note(path, entry.size, entry.content_hash, false);
        self.done += 1;
        Ok(entry.content_hash)
    }
}

/// What went wrong with a file: with this one, or with every one after it.
enum Taking {
    This(String),
    All(Failure),
}

impl From<Failure> for Taking {
    fn from(failure: Failure) -> Self {
        Self::All(failure)
    }
}

/// Put `photos` in the album `name`, or with the favourites.
fn fill(node: &Node, name: Option<&str>, photos: &BTreeSet<albums::Print>) -> Result<(), Failure> {
    let id = match name {
        Some(name) => {
            let short: String = name.chars().take(albums::LONGEST).collect();
            albums::create(&node.store, &node.vault, &short)?
        }
        None => albums::FAVOURITES.to_owned(),
    };
    let photos: Vec<_> = photos.iter().copied().collect();
    for some in photos.chunks(albums::MOST_AT_ONCE) {
        let some = some.iter().copied().collect();
        albums::add(&node.store, &node.vault, &id, &some)?;
    }
    Ok(())
}

/// What importing `folder` would bring, or with `go` the next stretch of it:
/// `left` files are still to do, and asked again it goes on. A look comes
/// first, and forgets what was done before it.
pub(crate) fn import(
    node: &Node,
    folder: &str,
    into: &str,
    (albums, go): (bool, bool),
) -> Result<Value, Failure> {
    let wanted = Wanted::read(node, folder, into, albums)?;
    let far = |done: bool| {
        let known = lock(&FAR).clone().filter(|(of, _)| *of == wanted);
        known
            .map(|(_, far)| far)
            .filter(|far| !done || far["left"] == 0)
    };
    let patience = if go { STRETCH } else { Duration::ZERO };
    let Some(mut under) = turn(Instant::now() + patience) else {
        return go
            .then(|| far(false))
            .flatten()
            .ok_or_else(|| refuse("A folder is being imported already."));
    };
    if !go {
        *lock(&FAR) = None;
        let begun = Under::begin(wanted)?;
        let look = begun.look();
        *under = Some(begun);
        return Ok(look);
    }
    let mut it = match under.take().filter(|under| under.wanted == wanted) {
        Some(it) => it,
        // Done, and its answer lost.
        None => match far(true) {
            Some(done) => return Ok(done),
            None => Under::begin(wanted)?,
        },
    };
    if let Err(failure) = it.go(node, Instant::now() + STRETCH) {
        *lock(&FAR) = None;
        return Err(failure);
    }
    let said = it.far();
    if it.next < it.plan.items.len() {
        *under = Some(it);
    }
    Ok(said)
}

fn lock<T>(it: &Mutex<T>) -> MutexGuard<'_, T> {
    it.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The import under way, once nobody works on it; `None` past `until`.
fn turn(until: Instant) -> Option<MutexGuard<'static, Option<Under>>> {
    loop {
        match UNDER.try_lock() {
            Ok(under) => return Some(under),
            Err(TryLockError::Poisoned(broken)) => return Some(broken.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() >= until => return None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// `ask`, and again while the answer is that it is still being done: one film
/// of an old disk may take longer than an asker waits.
pub(crate) fn until_answered<T, E>(
    ask: impl Fn() -> Result<T, E>,
    said: impl Fn(&E) -> String,
) -> Result<T, E> {
    loop {
        match ask() {
            Err(error) if said(&error).contains(crate::desk::STILL) => {}
            answer => return answer,
        }
    }
}

pub(crate) fn command(
    home: &Path,
    folder: &Path,
    into: &str,
    albums: bool,
    look: bool,
) -> crate::error::Result<()> {
    // The daemon may stand in another folder than this terminal.
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    let folder = folder.to_string_lossy();
    let ask = |what: &str| -> crate::error::Result<Value> {
        let form = [
            ("folder", &*folder),
            ("into", into),
            ("albums", if albums { "true" } else { "false" }),
        ];
        crate::desk::shown(home, &Ask::new(what, &form))
    };
    let of = |value: &Value, key: &str| value[key].as_u64().unwrap_or(0);
    let found = ask("photo-import")?;
    println!(
        "{} files ({}), {} of them photos and films, {} albums, into {}",
        of(&found, "files"),
        format_size(of(&found, "bytes")),
        of(&found, "photos"),
        of(&found, "albums"),
        found["into"].as_str().unwrap_or_default(),
    );
    if of(&found, "left_out") > 0 {
        println!(
            "  left out: {} (links, system files, Google's own trash)",
            of(&found, "left_out")
        );
    }
    if look {
        return Ok(());
    }
    loop {
        let far = until_answered(|| ask("photos.import"), ToString::to_string)?;
        let (done, same, left) = (of(&far, "done"), of(&far, "same"), of(&far, "left"));
        println!("{done} brought in, {same} there already, {left} to go");
        if left == 0 {
            for why in far["why"].as_array().into_iter().flatten() {
                println!("  not read: {}", why.as_str().unwrap_or_default());
            }
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests;
