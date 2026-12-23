//! What shared folders hold and held, by path, as the account's logs say: what
//! two accounts compare ([`crate::sharing::rule`]). The walk keeps the last
//! word of each path; this reads the logs again for all of them, of the shared
//! folders alone, and is kept like the walk until a log moves.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, PoisonError},
};

use itsanas_crypto::DeviceId;

use super::{Latest, Walk, after_what_lost, each_body, still_a_file, walk::Logs, walk_vault};
use crate::{
    conflict,
    deletion::{self, Trashed},
    error::Result,
    oplog::{FileEntry, LogEntry, Operation},
    sharing::rule::{Content, Word},
    store::Store,
    vault::Vault,
    version::VersionVector,
};

/// How many earlier contents of a path are told, the newest: a side further
/// behind than that finds an edit of its own beside the file, never lost.
pub const MAX_PAST: usize = 40;

/// How many groups the paths of a folder are compared by: two sides that hold
/// the same in one say nothing more of it.
pub const GROUPS: usize = 256;

/// A file as the account has it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub size: u64,
    /// How many chunks this account cut it in.
    pub chunks: u32,
    /// The file's date.
    pub modified_unix: u64,
    pub content_hash: [u8; 32],
    /// What was known when this version was written.
    pub version: VersionVector,
    pub author: DeviceId,
}

impl Shown {
    fn of(entry: &FileEntry) -> Self {
        Self {
            size: entry.size,
            chunks: u32::try_from(entry.chunks.len()).unwrap_or(u32::MAX),
            modified_unix: entry.modified_unix,
            content_hash: entry.content_hash,
            version: entry.version.clone(),
            author: entry.author,
        }
    }
}

/// One path of a shared folder: what it holds and what it held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// `None` when it was deleted, or waits in the trash.
    pub now: Option<Shown>,
    /// The file's date, or when it was deleted.
    pub at: u64,
    /// The contents before, the newest first, at most [`MAX_PAST`].
    pub past: Vec<Content>,
}

impl Row {
    /// What the rule reads of it.
    #[must_use]
    pub fn word(&self) -> Word<'_> {
        Word {
            now: self.now.as_ref().map(|shown| shown.content_hash),
            at: self.at,
            past: &self.past,
        }
    }
}

/// A folder of the account, by path under it.
#[derive(Debug, Default)]
pub struct Folder {
    pub rows: BTreeMap<String, Row>,
    /// How many of them are files now.
    pub live: u64,
    /// What each group of paths holds, in one figure.
    pub groups: Vec<[u8; 8]>,
}

impl Folder {
    fn of(rows: BTreeMap<String, Row>) -> Self {
        let mut hashers = vec![blake3::Hasher::new(); GROUPS];
        let mut live = 0;
        for (path, row) in &rows {
            if let Some(shown) = &row.now {
                live += 1;
                let hasher = &mut hashers[group_of(path)];
                hasher.update(&(path.len() as u64).to_le_bytes());
                hasher.update(path.as_bytes());
                hasher.update(&shown.content_hash);
            }
        }
        let first = |hasher: blake3::Hasher| {
            let mut short = [0; 8];
            short.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
            short
        };
        Self {
            rows,
            live,
            groups: hashers.into_iter().map(first).collect(),
        }
    }
}

/// The group of `path`, the same in every account.
#[must_use]
pub fn group_of(path: &str) -> usize {
    usize::from(blake3::hash(path.as_bytes()).as_bytes()[0])
}

/// The shared folders as the logs were at one time.
#[derive(Debug)]
pub struct Folders {
    walk: Arc<Walk>,
    by_place: BTreeMap<String, Arc<Folder>>,
    /// The last entry each device of the account is known to have written.
    known: BTreeMap<DeviceId, u64>,
}

/// The last one kept, with what it was asked for and what the logs were.
#[derive(Debug, Default)]
pub(crate) struct Kept(Mutex<Option<Asked>>);

type Asked = (Logs, Vec<String>, Arc<Folders>);

/// The folders at `places`, each with its history.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn folders(store: &Store, vault: &Vault, places: &[String]) -> Result<Arc<Folders>> {
    let mut kept = store
        .shared()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let logs = Logs::now(store, vault)?;
    if let Some((of, asked, folders)) = kept.as_ref()
        && *of == logs
        && asked == places
    {
        return Ok(Arc::clone(folders));
    }
    *kept = None;
    let folders = Arc::new(Folders::read(store, vault, places)?);
    *kept = Some((logs, places.to_vec(), Arc::clone(&folders)));
    Ok(folders)
}

/// What one entry of a log did to a path.
#[derive(Clone, Debug)]
enum Did {
    Wrote([u8; 32], VersionVector),
    Deleted(VersionVector),
    /// A marker put it in the account's trash, or was taken out of it.
    Trashed(String),
    Restored(String),
}

#[derive(Clone, Debug)]
struct Event {
    at: u64,
    device: DeviceId,
    sequence: u64,
    did: Did,
}

#[derive(Default)]
struct Reading<'a> {
    places: &'a [String],
    events: BTreeMap<String, Vec<Event>>,
    known: BTreeMap<DeviceId, u64>,
}

impl Reading<'_> {
    fn shared(&self, path: &str) -> bool {
        self.places.iter().any(|place| under(path, place).is_some())
    }

    fn take(&mut self, device: DeviceId, entries: Vec<LogEntry>) {
        for entry in entries {
            let last = self.known.entry(device).or_default();
            *last = entry.sequence.max(*last);
            let trashed = entry
                .operation
                .path()
                .starts_with(deletion::SHARED)
                .then(|| deletion::parse_marker(entry.operation.path()))
                .flatten()
                .filter(|trashed| self.shared(&trashed.path));
            let event = |did| Event {
                at: entry.recorded_unix,
                device,
                sequence: entry.sequence,
                did,
            };
            let (path, event) = match (trashed, entry.operation) {
                (Some(trashed), Operation::Upsert { path, .. }) => {
                    (trashed.path, event(Did::Trashed(path)))
                }
                (Some(trashed), Operation::Remove { path, .. }) => {
                    (trashed.path, event(Did::Restored(path)))
                }
                (None, Operation::Upsert { path, entry }) if self.shared(&path) => {
                    let did = Did::Wrote(entry.content_hash, entry.version);
                    (path, event(did))
                }
                (None, Operation::Remove { path, version }) if self.shared(&path) => {
                    (path, event(Did::Deleted(version)))
                }
                (None, _) => continue,
            };
            self.events.entry(path).or_default().push(event);
        }
    }
}

fn under<'a>(path: &'a str, place: &str) -> Option<&'a str> {
    path.strip_prefix(place)?.strip_prefix('/')
}

impl Folders {
    fn read(store: &Store, vault: &Vault, places: &[String]) -> Result<Self> {
        let walk = walk_vault(store, vault)?;
        let mut reading = Reading {
            places,
            ..Reading::default()
        };
        for (device, _, _) in vault.heads_for(store.owner())? {
            if device == store.device_id() {
                continue;
            }
            // Folded apart: a chain with a body that does not open is no word
            // of the account, as for the listing.
            let mut chain = Reading {
                places,
                ..Reading::default()
            };
            if each_body(store, vault, device, |entries| chain.take(device, entries))? {
                for (path, events) in chain.events {
                    reading.events.entry(path).or_default().extend(events);
                }
                reading.known.append(&mut chain.known);
            }
        }
        let me = store.device_id();
        store.each_segment(|envelope| {
            reading.take(me, store.open_segment(&envelope)?.entries);
            Ok(())
        })?;
        reading.take(me, store.unsealed_entries()?);

        let trash = deletion::shared(store, vault)?;
        let mut by_place = BTreeMap::new();
        for place in places {
            let folder = folder_at(store, &walk, &reading, &trash, place)?;
            by_place.insert(place.clone(), Arc::new(folder));
        }
        Ok(Self {
            walk,
            by_place,
            known: reading.known,
        })
    }

    /// The folder at `place`, one of those asked for.
    #[must_use]
    pub fn at(&self, place: &str) -> Option<&Arc<Folder>> {
        self.by_place.get(place)
    }

    /// Give each conflict copy of this account in the folders a name that means
    /// the same in the other's ([`conflict::beside`]), and no more to this one:
    /// the conflict is over, and both files are files like any other. Whether
    /// there was one.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub fn settle(&self, store: &Store, vault: &Vault) -> Result<bool> {
        let trash = deletion::shared(store, vault)?;
        let shared = |path: &str| {
            self.by_place
                .keys()
                .any(|place| under(path, place).is_some())
        };
        let mut copies: BTreeSet<String> = (self.walk.latest.keys())
            .filter(|path| conflict::is_sibling(path) && shared(path))
            .cloned()
            .collect();
        // One this machine alone kept, its original deleted since where the
        // account heard of it: no log names it.
        for place in self.by_place.keys() {
            let here = store.paths_under(&format!("{place}/"))?;
            copies.extend(here.into_iter().filter(|path| conflict::is_sibling(path)));
        }
        let mut settled = Vec::new();
        for path in copies.iter().filter(|path| !trash.contains_key(*path)) {
            let content = self
                .now_at(store, path)?
                .map(|(entry, _)| entry.content_hash);
            let named = (content.zip(original(path)))
                .map(|(content, first)| conflict::beside(&first, &content));
            let Some(named) = named.filter(|named| crate::path::validate(named).is_ok()) else {
                continue;
            };
            self.keep_beside(store, path, &named)?;
            settled.push(path.as_str());
        }
        super::remove_known_many(store, vault, settled.iter().copied())?;
        Ok(!settled.is_empty())
    }

    /// Keep the file at `path` under the name `copy` too: what this account
    /// had, before the other's takes its place. Nothing when there is one.
    ///
    /// # Errors
    ///
    /// If the store cannot be read or written.
    pub fn keep_beside(&self, store: &Store, path: &str, copy: &str) -> Result<()> {
        let taken = self.walk.latest.get(copy).map(|latest| &latest.file);
        if matches!(taken, Some(Some(_))) || store.stat(copy)?.is_some() {
            return Ok(());
        }
        let seen = self.walk.latest.get(copy).map(|latest| &latest.version);
        if let Some((entry, held)) = self.now_at(store, path)? {
            store.place_beside(copy, &entry, held, seen)?;
        }
        Ok(())
    }

    /// The file at `path`, and whether this machine holds it: the one the logs
    /// say, whose newest version may be another machine's, or the one only the
    /// index here still has.
    fn now_at(&self, store: &Store, path: &str) -> Result<Option<(FileEntry, bool)>> {
        let here = store.stat(path)?;
        Ok(match self.file(store, path)? {
            Some(entry) => {
                let held = here.is_some_and(|here| here.content_hash == entry.content_hash);
                Some((entry.clone(), held))
            }
            None => here.map(|entry| (entry, true)),
        })
    }

    fn file(&self, store: &Store, path: &str) -> Result<Option<&FileEntry>> {
        match self.walk.latest.get(path) {
            Some(latest) => still_a_file(store, path, latest),
            None => Ok(None),
        }
    }

    /// Whether the file the logs say is at `path`, in the trash or not, holds
    /// `content` already.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn holds(&self, store: &Store, path: &str, content: &[u8; 32]) -> Result<bool> {
        let file = self.file(store, path)?;
        Ok(file.is_some_and(|entry| entry.content_hash == *content))
    }

    /// Write at `path` what another account has there, read from `reader`:
    /// whole and as `theirs` says, or not at all. False, and nothing written,
    /// when the path changed here since these folders were read.
    ///
    /// # Errors
    ///
    /// If what is read is not that content, there is no room for it, or the
    /// store cannot be read or written.
    pub fn take<R: std::io::Read>(
        &self,
        store: &Store,
        path: &str,
        theirs: &Shown,
        reader: R,
    ) -> Result<bool> {
        let empty = VersionVector::new();
        let latest = self.walk.latest.get(path);
        let seen = latest.map_or(&empty, |latest| &latest.version);
        // Another machine of this account wrote it and its log is not here
        // whole: a version that says so without the entry would hide it.
        let ours: BTreeSet<DeviceId> = store.members()?.into_iter().collect();
        let me = store.device_id();
        let next = store.next_sequence()?;
        let version = theirs.version.without(|device, sequence| {
            if *device == me {
                sequence >= next
            } else {
                (ours.contains(device) || self.known.contains_key(device))
                    && sequence > self.known.get(device).copied().unwrap_or(0)
            }
        });
        if let Some(latest) = latest {
            after_what_lost(store, path, latest)?;
        }
        let whole = version == theirs.version;
        let theirs = Shown {
            version,
            ..theirs.clone()
        };
        store.take_shared(path, seen, &theirs, whole, reader)
    }
}

/// `path` without the markers [`conflict::sibling_path`] put in its name.
fn original(path: &str) -> Option<String> {
    let (folder, name) = path.rsplit_once('/')?;
    let marker = format!(".{}-", conflict::CONFLICT_MARKER);
    let (first, _) = name.split_once(&marker as &str)?;
    let (_, last) = name.rsplit_once(&marker as &str)?;
    let end = last.find('.').map_or("", |dot| &last[dot..]);
    Some(format!("{folder}/{first}{end}"))
}

/// The folder at `place` of what `reading` found.
fn folder_at(
    store: &Store,
    walk: &Walk,
    reading: &Reading<'_>,
    trash: &BTreeMap<String, Trashed>,
    place: &str,
) -> Result<Folder> {
    let from = format!("{place}/");
    let mut paths: BTreeSet<&str> = BTreeSet::new();
    let named = reading.events.range(from.clone()..).map(|(path, _)| path);
    paths.extend(
        named
            .take_while(|path| path.starts_with(&from))
            .map(String::as_str),
    );
    let latest = walk.latest.range(from.clone()..).map(|(path, _)| path);
    paths.extend(
        latest
            .take_while(|path| path.starts_with(&from))
            .map(String::as_str),
    );
    let mut rows = BTreeMap::new();
    // Not this account's own conflict copies, until they are settled
    // ([`Folders::settle`]): their name says which version of its own is over.
    for path in paths.into_iter().filter(|path| !conflict::is_sibling(path)) {
        let events = reading.events.get(path).cloned().unwrap_or_default();
        let now = shown(store, walk.latest.get(path), trash.get(path), path)?;
        let row = row_of(events, now);
        if row.now.is_some() || row.past.iter().any(Option::is_some) {
            rows.insert(path[from.len()..].to_owned(), row);
        }
    }
    Ok(Folder::of(rows))
}

/// What a person sees at `path`: not a file in the trash, unless it was edited
/// since it went there.
fn shown(
    store: &Store,
    latest: Option<&Latest>,
    trashed: Option<&Trashed>,
    path: &str,
) -> Result<Option<Shown>> {
    let Some(latest) = latest else {
        return Ok(None);
    };
    let Some(entry) = still_a_file(store, path, latest)? else {
        return Ok(None);
    };
    let tag = deletion::version_tag(entry.modified_unix, entry.size);
    let waits = trashed.is_some_and(|trashed| {
        trashed
            .version
            .as_ref()
            .is_none_or(|deleted| *deleted == tag)
    });
    Ok((!waits).then(|| Shown::of(entry)))
}

/// The history of one path: the versions in the order they were made, each
/// having seen the ones before, and what the trash did between them by its
/// date.
fn row_of(events: Vec<Event>, now: Option<Shown>) -> Row {
    let (mut files, mut trash): (Vec<Event>, Vec<Event>) = events
        .into_iter()
        .partition(|event| matches!(event.did, Did::Wrote(..) | Did::Deleted(_)));
    let weight = |event: &Event| match &event.did {
        Did::Wrote(_, version) | Did::Deleted(version) => version.weight(),
        Did::Trashed(_) | Did::Restored(_) => 0,
    };
    files.sort_by_key(|event| (weight(event), event.at, event.device, event.sequence));
    trash.sort_by_key(|event| (event.at, event.sequence, event.device));
    let mut so_far = 0;
    for event in &mut files {
        so_far = event.at.max(so_far);
        event.at = so_far;
    }
    for event in trash {
        let before = |file: &Event| {
            if file.device == event.device {
                file.sequence < event.sequence
            } else {
                file.at <= event.at
            }
        };
        let at = files.iter().rposition(before).map_or(0, |last| last + 1);
        files.insert(at, event);
    }

    let mut steps: Vec<Content> = Vec::new();
    let mut deleted_at = 0;
    let mut file: Content = None;
    let mut markers: BTreeSet<String> = BTreeSet::new();
    for event in files {
        match event.did {
            Did::Wrote(hash, _) => file = Some(hash),
            Did::Deleted(_) => file = None,
            Did::Trashed(marker) => {
                markers.insert(marker);
            }
            Did::Restored(marker) => {
                markers.remove(&marker);
            }
        }
        let holds = file.filter(|_| markers.is_empty());
        if steps.last().map_or(holds.is_some(), |last| *last != holds) {
            steps.push(holds);
            deleted_at = event.at;
        }
    }
    let holds = now.as_ref().map(|shown| shown.content_hash);
    if steps.last() == Some(&holds) {
        steps.pop();
    }
    steps.reverse();
    steps.truncate(MAX_PAST);
    Row {
        at: now.as_ref().map_or(deleted_at, |shown| shown.modified_unix),
        now,
        past: steps,
    }
}

#[cfg(test)]
mod tests;
