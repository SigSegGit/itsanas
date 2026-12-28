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
use itsanas_store::{FolderCopy, albums, gallery};
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

mod dates;
mod found;
mod takeout;

use dates::Dates;
use found::{Entry, Found, From as Bytes, Shelf};

/// How long one stretch lasts, as going back to a date has them: the page
/// draws how far it is between two.
const STRETCH: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });
/// The most files one import takes: more than anybody's photos, and a bound on
/// what is kept in memory for a whole disk chosen by mistake.
const MOST: usize = 500_000;
/// How deep folders are followed.
const DEEPEST: usize = 40;
/// What an answer takes on its way: a look done this close to the end of the
/// asker's patience may not have been heard.
const HEARD_WITHIN: Duration = Duration::from_secs(5);
/// The files that could not be read, named one by one.
const NAMED: usize = 20;

/// One file to take.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    source: Bytes,
    /// Its path in the account, unless another file has it.
    path: String,
    size: u64,
    made: Option<u64>,
    /// The albums it goes in, by name.
    album: Option<String>,
    favourite: bool,
    /// Whether its day was written beside it, and not read from the disk.
    dated: bool,
    /// The folder of an export in parts it is of, and its name there, when its
    /// day was not found: another part may say it.
    waits: Option<(String, String)>,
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
    /// What lies beside the archives of Google, which alone are read.
    beside: usize,
    /// The folders and files that could not be read, and why.
    unread: Vec<String>,
    /// The parts of an archive whose number is passed over.
    missing: Vec<String>,
    /// The photos an earlier part brought whose day this one says: the folder
    /// and the name they wait under, their content, and what is said.
    due: Vec<(String, String, [u8; 32], takeout::Beside)>,
}

/// What was asked: the folder, where it goes, whether its folders of photos
/// become albums.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    home: PathBuf,
    folder: PathBuf,
    /// One of Google's archives in it, when that was chosen and not the folder.
    archive: Option<PathBuf>,
    into: String,
    albums: bool,
}

/// An import under way, kept between two stretches.
struct Under {
    wanted: Wanted,
    plan: Plan,
    shelf: Shelf,
    next: usize,
    done: usize,
    same: usize,
    /// Those brought in with no date of their own.
    undated: usize,
    /// Those of the account that got theirs.
    dated: usize,
    /// What waits for another part of an archive.
    dates: Dates,
    /// The photos met again whose day is known, since the last were looked at.
    better: Vec<dates::Dated>,
    failed: Vec<String>,
    /// Whether the look outlasted who asked for it: asked again, it is given
    /// and not done again, or a slow disk would never be looked at.
    unheard: bool,
}

/// One at a time on a machine: the disk is the same for two.
static UNDER: Mutex<Option<Under>> = Mutex::new(None);
/// The folder being looked at.
static LOOKING: Mutex<Option<Wanted>> = Mutex::new(None);
/// How far it is, for who asks while one long film is read, or whose last
/// answer was lost.
static FAR: Mutex<Option<(Wanted, Value)>> = Mutex::new(None);

/// The account's files, read once a stretch: read for each file, the import of
/// a whole life would read them as many times as there are photos.
#[derive(Default)]
pub(crate) struct Account {
    /// What each name holds, and whether it is in the trash.
    pub(crate) names: HashMap<String, ([u8; 32], bool)>,
    /// What is out of the trash, and one of the names it has.
    pub(crate) shown: HashMap<[u8; 32], String>,
    /// A file of another size is new without being read twice.
    pub(crate) sizes: HashSet<u64>,
}

impl Account {
    pub(crate) fn read(node: &Node) -> Result<Self, Failure> {
        let hidden = crate::phone::purged_trash(node)?;
        let mut account = Self::default();
        for file in itsanas_store::catalogue(&node.store, &node.vault)?.files {
            let trashed = hidden.contains_key(&file.path);
            account.note(file.path, file.size, file.content_hash, trashed);
        }
        Ok(account)
    }

    pub(crate) fn note(&mut self, path: String, size: u64, content: [u8; 32], trashed: bool) {
        self.sizes.insert(size);
        // Written over: what it held is no longer there.
        if let Some((before, _)) = self.names.get(&path)
            && *before != content
            && self.shown.get(before) == Some(&path)
        {
            self.shown.remove(before);
        }
        if !trashed {
            self.shown.entry(content).or_insert_with(|| path.clone());
        }
        self.names.insert(path, (content, trashed));
    }

    /// Where `content` goes when `path` is asked for: that name, or the same
    /// with a number when another file has it.
    pub(crate) fn place(&self, path: &str, content: Option<[u8; 32]>) -> Option<Place> {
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
pub(crate) enum Place {
    Free(String),
    /// This very file, already.
    There,
    /// This very file, in the trash, where it would go for good.
    Trashed(String),
}

/// A file of the folder being read, which says when it is the one at fault: a
/// bad sector of an old card stops that photo and no other.
struct Source<'a> {
    file: Box<dyn Read + 'a>,
    broken: Option<String>,
}

impl Read for Source<'_> {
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

fn not_noted(error: &std::io::Error) -> Failure {
    refuse(format!(
        "The dates of the archive could not be noted: {error}"
    ))
}

impl Wanted {
    fn read(node: &Node, folder: &str, into: &str, albums: bool) -> Result<Self, Failure> {
        let folder = std::fs::canonicalize(folder.trim())
            .map_err(|error| refuse(format!("{folder} could not be opened: {error}")))?;
        let archive = folder.is_file().then(|| folder.clone());
        if archive.is_none() && !folder.is_dir() {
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
            folder: match &archive {
                Some(archive) => archive.parent().unwrap_or(&folder).to_owned(),
                None => folder,
            },
            archive,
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

/// What `wanted` holds, with `dates` noted for the parts still to come.
fn plan(wanted: &Wanted, shelf: &mut Shelf, dates: &mut Dates) -> Result<Plan, Failure> {
    let mut plan = Plan::default();
    let found = Found::read(&wanted.folder, wanted.archive.as_deref())?;
    plan.missing = found.missing;
    let exports = found.exports;
    plan.left_out = found.left_out;
    plan.beside = found.beside;
    plan.unread = found.unread;
    let found = found.folders;
    // How a folder of an export is noted: nothing is, of one unpacked by hand,
    // whose photos lie beside their dates.
    let noted = |dir: &Path| {
        let of_google = exports
            .iter()
            .any(|root| *root != wanted.folder && dir.starts_with(root));
        let under = dir.strip_prefix(&wanted.folder).ok()?;
        let name = parts_of(under).filter(|name| !name.contains(['\t', '\n', '\r']));
        name.filter(|_| of_google)
    };
    let before = |dir: &Path| {
        let of = noted(dir).and_then(|name| dates.said.get(&name));
        of.cloned().unwrap_or_default()
    };
    let google = takeout::Takeout::read(&found, shelf, before);
    plan.takeout = google.is_some();
    let place = wanted.place(&plan);
    if itsanas_store::deletion::is_reserved(&place) {
        return Err(refuse(
            "That name is kept for ITSaNAS itself: choose another.",
        ));
    }
    for (dir, files) in &found {
        let said = google.as_ref().and_then(|google| google.folder(dir));
        let part = noted(dir);
        let mut used = HashSet::new();
        let root = exports.iter().find(|root| dir.starts_with(root));
        let root = root.unwrap_or(&wanted.folder);
        for Entry {
            name,
            size,
            made,
            from,
        } in files
        {
            let shot = gallery::kind(name).is_some();
            let mut item = Item {
                source: from.clone(),
                path: String::new(),
                size: *size,
                made: *made,
                album: None,
                favourite: false,
                dated: false,
                waits: None,
            };
            if let Some(said) = said {
                if said.is_read(name) {
                    continue;
                }
                let beside = said.of(name);
                used.extend(beside.map(std::ptr::from_ref));
                if beside.is_some_and(|beside| beside.trashed) {
                    plan.left_out += 1;
                    continue;
                }
                item.made = beside.map(|beside| beside.taken).or(item.made);
                item.dated = beside.is_some();
                item.favourite = beside.is_some_and(|beside| beside.favourite);
                item.album.clone_from(&said.album);
                item.path = dates::filed(&place, item.made.unwrap_or(0), name);
                if beside.is_none() && shot {
                    item.waits = part.clone().map(|part| (part, name.clone()));
                }
            } else {
                let under = dir.strip_prefix(root).unwrap_or(dir).join(name);
                item.path = format!("{place}/{}", parts_of(&under).unwrap_or_default());
                if wanted.albums && shot && dir != root {
                    item.album = dir
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                }
            }
            item.path = itsanas_store::path::holdable(&item.path);
            plan.items.push(item);
        }
        let (Some(said), Some(part)) = (said, part) else {
            continue;
        };
        for (name, content) in dates.undated.get(&part).into_iter().flatten() {
            if let Some(beside) = said.of(name) {
                (plan.due).push((part.clone(), name.clone(), *content, *beside));
            }
        }
        let waits = said.said.iter();
        let waits = waits.filter(|(_, beside)| !used.contains(&std::ptr::from_ref(*beside)));
        let waits = waits.map(|(key, beside)| (key.clone(), *beside));
        dates.said.entry(part).or_default().extend(waits);
    }
    // Of a photo there twice, the one whose day is known comes in.
    plan.items.sort_by_key(|item| !item.dated);
    Ok(plan)
}

/// The names of `path`, as the account writes them.
fn parts_of(path: &Path) -> Option<String> {
    let parts = path.components();
    let names: Vec<_> = parts
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    (!names.is_empty()).then(|| names.join("/"))
}

impl Plan {
    /// Those of `items` that come in: Google gives a photo of an album twice,
    /// under one name.
    fn once<'a>(&self, items: &'a [Item]) -> impl Iterator<Item = &'a Item> + use<'a> {
        let mut seen = HashSet::new();
        let takeout = self.takeout;
        items.iter().filter(move |item| {
            let name = item.path.rsplit('/').next().unwrap_or_default();
            let twice = takeout && gallery::kind(name).is_some();
            !twice || seen.insert((name, item.size))
        })
    }
}

impl Under {
    fn begin(wanted: Wanted) -> Result<Self, Failure> {
        let mut shelf = Shelf::default();
        let begun = Instant::now();
        let mut dates = Dates::load(&wanted.home);
        let plan = plan(&wanted, &mut shelf, &mut dates)?;
        // Now, and not once it is brought in: a part may hold dates alone.
        dates
            .save(&wanted.home)
            .map_err(|error| not_noted(&error))?;
        Ok(Self {
            failed: plan.unread.clone(),
            unheard: begun.elapsed() + HEARD_WITHIN > crate::desk::ANSWERS,
            wanted,
            plan,
            shelf,
            next: 0,
            done: 0,
            same: 0,
            undated: 0,
            dated: 0,
            dates,
            better: Vec::new(),
        })
    }

    fn look(&self) -> Value {
        let items = &self.plan.items;
        let albums: BTreeSet<&str> = items.iter().filter_map(|i| i.album.as_deref()).collect();
        let shots = items
            .iter()
            .filter(|item| gallery::kind(&item.path).is_some());
        // Those dated come first: of a photo there twice, one says it for both.
        let undated =
            |item: &&Item| self.plan.takeout && !item.dated && gallery::kind(&item.path).is_some();
        json!({
            "folder": self.wanted.folder.to_string_lossy().trim_start_matches(r"\\?\"),
            "into": self.wanted.place(&self.plan),
            "files": items.len(),
            "photos": shots.count(),
            "bytes": self.plan.once(items).map(|item| item.size).sum::<u64>(),
            "undated": self.plan.once(items).filter(undated).count(),
            "missing": self.plan.missing.iter().take(NAMED).collect::<Vec<_>>(),
            "due": self.plan.due.len(),
            "albums": albums.len(),
            "favourites": items.iter().filter(|item| item.favourite).count(),
            "takeout": self.plan.takeout,
            "left_out": self.plan.left_out,
            "beside": self.plan.beside,
            "failed": self.failed.len(),
            "why": self.failed.iter().take(NAMED).collect::<Vec<_>>(),
        })
    }

    fn far(&self) -> Value {
        json!({
            "files": self.plan.items.len(),
            "done": self.done,
            "same": self.same,
            "undated": self.undated,
            "dated": self.dated,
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
        crate::phone::refresh_old_pledges(node, std::time::SystemTime::now());
        node.bound_writes()?;
        self.fits(node, &account)?;
        while let Some(item) = self.plan.items.get(self.next).cloned() {
            match self.bring(node, &mut account, &item) {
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
        self.mend(node, &mut account, &mut into)?;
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

    /// Date the photos of the account whose day was met since, and once every
    /// file is in those an earlier part brought.
    fn mend(
        &mut self,
        node: &Node,
        account: &mut Account,
        into: &mut BTreeMap<Option<String>, BTreeSet<albums::Print>>,
    ) -> Result<(), Failure> {
        let place = self.wanted.place(&self.plan);
        let mut better = std::mem::take(&mut self.better);
        if self.next == self.plan.items.len() {
            for (part, name, content, beside) in std::mem::take(&mut self.plan.due) {
                if beside.favourite && account.shown.contains_key(&content) {
                    let favourites = into.entry(None).or_default();
                    favourites.insert(albums::print(&content));
                }
                let path = dates::filed(&place, beside.taken, &name);
                let path = itsanas_store::path::holdable(&path);
                better.push((content, path, beside.taken));
                if let Some(waiting) = self.dates.undated.get_mut(&part) {
                    waiting.remove(&name);
                }
            }
        }
        self.dated += dates::mend(node, account, &place, &better)?;
        self.dates
            .save(&node.home)
            .map_err(|error| not_noted(&error))
    }

    fn say_far(&self) {
        *lock(&FAR) = Some((self.wanted.clone(), self.far()));
    }

    /// Whether this disk has room for what is not in the account yet.
    fn fits(&self, node: &Node, account: &Account) -> Result<(), Failure> {
        let new = |item: &&Item| !account.sizes.contains(&item.size);
        let to_go = self.plan.once(&self.plan.items[self.next..]);
        let needed: u64 = to_go.filter(new).map(|item| item.size).sum();
        let mut free = fs4::available_space(&node.home).unwrap_or(u64::MAX);
        // The synchronised folder then gets its own copy of each.
        let budget = node.store.write_budget()?;
        let twice = match budget.map(|budget| budget.folder_copy) {
            Some(FolderCopy::SameVolume { .. }) => true,
            Some(FolderCopy::OtherVolume { room, .. }) => {
                free = free.min(room);
                false
            }
            _ => false,
        };
        let takes = needed.saturating_mul(1 + u64::from(twice));
        if takes < free {
            return Ok(());
        }
        let copy = if twice {
            ", with the copy in the synchronised folder,"
        } else {
            ""
        };
        Err(refuse(format!(
            "These files{copy} take {} and this machine has {} free: import one folder of it at a time.",
            format_size(takes),
            format_size(free)
        )))
    }

    /// Bring one file in ([`Self::take`]), and note what it says of a date, or
    /// that it waits for one.
    fn bring(
        &mut self,
        node: &Node,
        account: &mut Account,
        item: &Item,
    ) -> Result<[u8; 32], Taking> {
        let (done, same) = (self.done, self.same);
        let content = self.take(node, account, item)?;
        let shot = self.plan.takeout && gallery::kind(&item.path).is_some();
        if let Some(made) = item.made.filter(|_| shot && item.dated && self.same > same) {
            self.better.push((content, item.path.clone(), made));
        }
        self.undated += usize::from(shot && !item.dated && self.done > done);
        if let Some((part, name)) = &item.waits {
            let waiting = self.dates.undated.entry(part.clone()).or_default();
            waiting.insert(name.clone(), content);
        }
        Ok(content)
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
            self.shelf
                .open(&item.source)
                .and_then(|file| read.update_reader(file).map(|_| ()))
                .map_err(this)?;
            let hash = *read.finalize().as_bytes();
            content = Some(hash);
            if gallery::kind(&item.path).is_some() && account.shown.contains_key(&hash) {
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
            file: self.shelf.open(&item.source).map_err(this)?,
            broken: None,
        };
        let written = node.store.write_stream_new(&path, &mut source, item.made);
        let broken = source.broken.take();
        drop(source);
        let entry = match (written, broken) {
            (Ok(Some(entry)), _) => entry,
            // Another machine's came there since the names were read.
            (Ok(None), _) => {
                let there = node.store.stat(&path).map_err(Failure::from)?;
                let (size, content) = there.map_or((0, [0; 32]), |e| (e.size, e.content_hash));
                account.note(path, size, content, false);
                return self.take(node, account, item);
            }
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
    // Asked again while it is being done, a look is waited for.
    let looking = !go && lock(&LOOKING).as_ref() == Some(&wanted);
    let patience = if go || looking {
        STRETCH
    } else {
        Duration::ZERO
    };
    let Some(mut under) = turn(Instant::now() + patience) else {
        if looking {
            return Err(refuse(crate::desk::STILL));
        }
        return go
            .then(|| far(false))
            .flatten()
            .ok_or_else(|| refuse("A folder is being imported already."));
    };
    if !go {
        if let Some(done) = under
            .as_mut()
            .filter(|it| it.unheard && it.wanted == wanted)
        {
            done.unheard = false;
            return Ok(done.look());
        }
        *lock(&FAR) = None;
        *lock(&LOOKING) = Some(wanted.clone());
        let begun = Under::begin(wanted);
        *lock(&LOOKING) = None;
        let begun = begun?;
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

fn not_read(far: &Value) {
    for why in far["why"].as_array().into_iter().flatten() {
        println!("  not read: {}", why.as_str().unwrap_or_default());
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
    let found = until_answered(|| ask("photo-import"), ToString::to_string)?;
    let missing = found["missing"].as_array().into_iter().flatten();
    for part in missing.filter_map(Value::as_str) {
        println!("  a part of the archive is not there: {part}");
    }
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
    if of(&found, "undated") > 0 {
        println!(
            "  {} photos have no date: the part of the archive that says it may be missing. They get theirs when it is imported",
            of(&found, "undated")
        );
    }
    if of(&found, "due") > 0 {
        println!(
            "  {} photos of the account get their date from it",
            of(&found, "due")
        );
    }
    if of(&found, "beside") > 0 {
        println!(
            "  only the archives of Google are read there: {} other files and folders stay out",
            of(&found, "beside")
        );
    }
    if look {
        not_read(&found);
        return Ok(());
    }
    loop {
        let far = until_answered(|| ask("photos.import"), ToString::to_string)?;
        let (done, same, left) = (of(&far, "done"), of(&far, "same"), of(&far, "left"));
        println!("{done} brought in, {same} there already, {left} to go");
        if left == 0 {
            if of(&far, "undated") > 0 {
                println!("  {} brought in without their date", of(&far, "undated"));
            }
            if of(&far, "dated") > 0 {
                println!("  {} got their date", of(&far, "dated"));
            }
            not_read(&far);
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests;
