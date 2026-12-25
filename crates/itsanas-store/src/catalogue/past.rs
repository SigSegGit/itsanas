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
    sharing::{
        ShareId, id_of,
        rule::{Content, Word},
    },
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
    logs: Logs,
    walk: Arc<Walk>,
    by_share: BTreeMap<ShareId, (String, Arc<Folder>)>,
    /// The last entry each device of the account is known to have written.
    known: BTreeMap<DeviceId, u64>,
}

/// The last one kept, with what it was asked for and what the logs were.
#[derive(Debug, Default)]
pub(crate) struct Kept(Mutex<Option<Asked>>);

type Asked = (Logs, Vec<Place>, Arc<Folders>);

/// A folder of the account and the share it is read for.
pub type Place = (ShareId, String);

/// The folders at `places`, each with its history as its share counts it: a
/// file deleted before this account agreed to the share is one it never had, or
/// sharing a folder again deletes from the other what each did while apart.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn folders(store: &Store, vault: &Vault, places: &[Place]) -> Result<Arc<Folders>> {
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
    let folders = Arc::new(Folders::read(store, vault, places, logs.clone())?);
    *kept = Some((logs, places.to_vec(), Arc::clone(&folders)));
    Ok(folders)
}

/// What one entry of a log did to a path.
#[derive(Clone, Debug)]
enum Did {
    Wrote([u8; 32], VersionVector),
    Deleted(VersionVector),
    /// A marker put it in the account's trash, or was taken out of it.
    Trashed(String, VersionVector),
    Restored(String, VersionVector),
}

#[derive(Clone, Debug)]
struct Event {
    at: u64,
    device: DeviceId,
    sequence: u64,
    did: Did,
}

impl Event {
    /// More than that of any it had seen.
    fn weight(&self) -> u128 {
        match &self.did {
            Did::Wrote(_, version)
            | Did::Deleted(version)
            | Did::Trashed(_, version)
            | Did::Restored(_, version) => version.weight(),
        }
    }

    /// The marker it made or took away.
    fn marker(&self) -> &str {
        match &self.did {
            Did::Trashed(marker, _) | Did::Restored(marker, _) => marker,
            Did::Wrote(..) | Did::Deleted(_) => "",
        }
    }
}

/// When an entry was written: by its place in the log of its machine, by the
/// clocks between two.
#[derive(Clone, Copy, Debug)]
struct Moment {
    at: u64,
    device: DeviceId,
    sequence: u64,
}

impl Moment {
    fn is_before(&self, other: &Self) -> bool {
        if self.device == other.device {
            self.sequence < other.sequence
        } else {
            self.at < other.at
        }
    }
}

#[derive(Default)]
struct Reading<'a> {
    places: &'a [Place],
    events: BTreeMap<String, Vec<Event>>,
    /// When this account agreed to each share, the first time it said so.
    agreed: BTreeMap<ShareId, Moment>,
    known: BTreeMap<DeviceId, u64>,
}

impl Reading<'_> {
    fn shared(&self, path: &str) -> bool {
        self.places
            .iter()
            .any(|(_, place)| under(path, place).is_some())
    }

    fn agreed(&mut self, share: ShareId, moment: Moment) {
        let first = self.agreed.entry(share).or_insert(moment);
        if moment.is_before(first) {
            *first = moment;
        }
    }

    fn take(&mut self, device: DeviceId, entries: Vec<LogEntry>) {
        for entry in entries {
            if let Operation::Upsert { path, .. } = &entry.operation
                && let Some(share) = id_of(path)
            {
                let (at, sequence) = (entry.recorded_unix, entry.sequence);
                self.agreed(
                    share,
                    Moment {
                        at,
                        device,
                        sequence,
                    },
                );
            }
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
                (Some(trashed), Operation::Upsert { path, entry }) => {
                    (trashed.path, event(Did::Trashed(path, entry.version)))
                }
                (Some(trashed), Operation::Remove { path, version }) => {
                    (trashed.path, event(Did::Restored(path, version)))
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
    fn read(store: &Store, vault: &Vault, places: &[Place], logs: Logs) -> Result<Self> {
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
                for (share, moment) in chain.agreed {
                    reading.agreed(share, moment);
                }
            }
        }
        let me = store.device_id();
        store.each_segment(|envelope| {
            reading.take(me, store.open_segment(&envelope)?.entries);
            Ok(())
        })?;
        reading.take(me, store.unsealed_entries()?);

        let trash = deletion::shared(store, vault)?;
        let mut by_share = BTreeMap::new();
        for (share, place) in places {
            let folder = folder_at(store, &walk, &reading, &trash, (*share, place))?;
            by_share.insert(*share, (place.clone(), Arc::new(folder)));
        }
        Ok(Self {
            logs,
            walk,
            by_share,
            known: reading.known,
        })
    }

    /// The folder of `share`, one of those asked for.
    #[must_use]
    pub fn of(&self, share: ShareId) -> Option<&Arc<Folder>> {
        self.by_share.get(&share).map(|(_, folder)| folder)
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
            self.by_share
                .values()
                .any(|(place, _)| under(path, place).is_some())
        };
        let mut copies: BTreeSet<String> = (self.walk.latest.keys())
            .filter(|path| conflict::is_sibling(path) && shared(path))
            .cloned()
            .collect();
        // One this machine alone kept, its original deleted since where the
        // account heard of it: no log names it.
        let mut ended = false;
        for (place, _) in self.by_share.values() {
            let here = store.paths_under(&format!("{place}/"))?;
            ended |= self.end_what_is_over(store, vault, &here)?;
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
        Ok(ended || !settled.is_empty())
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

    /// Delete those of the files `held` here that the logs say are over: this
    /// machine has a version that lost its name to another, deleted since by
    /// somebody who had not seen it, and whose copy was settled. No other
    /// machine of the account shows it, none would hear why, and nothing the
    /// other account sends could be written over it. Only while the logs are
    /// those read: a newer one would be deleted with it.
    fn end_what_is_over(&self, store: &Store, vault: &Vault, held: &[String]) -> Result<bool> {
        let over = |path: &&String| {
            let latest = self.walk.latest.get(*path);
            !conflict::is_sibling(path) && latest.is_some_and(|latest| latest.file.is_none())
        };
        let over: Vec<&String> = held.iter().filter(over).collect();
        if over.is_empty() {
            return Ok(false);
        }
        store.remove_while(&over, || Ok(Logs::now(store, vault)? == self.logs))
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

/// The folder at the place of a share, of what `reading` found.
fn folder_at(
    store: &Store,
    walk: &Walk,
    reading: &Reading<'_>,
    trash: &BTreeMap<String, Trashed>,
    (share, place): (ShareId, &str),
) -> Result<Folder> {
    let agreed = reading.agreed.get(&share);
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
        let row = row_of(events, now, agreed);
        if let Some(row) =
            row.filter(|row| row.now.is_some() || row.past.iter().any(Option::is_some))
        {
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

/// What the trash did to one path, by date; but a file is taken out of it after
/// it went there, whatever the clocks of the two machines say. Out of order, a
/// file put back was never seen to be, and of three accounts two that said
/// otherwise had the third delete it and take it again at every session.
fn trash_in_order(mut events: Vec<Event>) -> Vec<Event> {
    events.sort_by(|a, b| {
        let of_one = |event: &Event| (event.weight(), event.at, event.device, event.sequence);
        (a.marker(), of_one(a)).cmp(&(b.marker(), of_one(b)))
    });
    // Within a second: out of the trash first, then in and out, then in.
    let mut ranked: Vec<(u8, Event)> = Vec::new();
    for mut event in events {
        let mut rank = 2;
        if let Some((before, last)) = ranked.last_mut()
            && last.marker() == event.marker()
        {
            event.at = event.at.max(last.at);
            if matches!(event.did, Did::Restored(..)) {
                rank = u8::from(event.at == last.at);
                *before = if rank == 1 { 1 } else { *before };
            }
        }
        ranked.push((rank, event));
    }
    ranked.sort_by_key(|(rank, event)| (event.at, *rank));
    ranked.into_iter().map(|(_, event)| event).collect()
}

/// The history of one path: the versions in the order they were made, each
/// having seen the ones before, and what the trash did between them by its
/// date. A delete from before the share was `agreed` to is no word on it: none
/// when that is the last there was.
fn row_of(events: Vec<Event>, now: Option<Shown>, agreed: Option<&Moment>) -> Option<Row> {
    let (mut files, trash): (Vec<Event>, Vec<Event>) = events
        .into_iter()
        .partition(|event| matches!(event.did, Did::Wrote(..) | Did::Deleted(_)));
    files.sort_by_key(|event| (event.weight(), event.at, event.device, event.sequence));
    let mut so_far = 0;
    for event in &mut files {
        so_far = event.at.max(so_far);
        event.at = so_far;
    }
    for event in trash_in_order(trash) {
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
    let mut untold = false;
    let mut file: Content = None;
    let mut markers: BTreeSet<String> = BTreeSet::new();
    for event in files {
        let moment = Moment {
            at: event.at,
            device: event.device,
            sequence: event.sequence,
        };
        match event.did {
            Did::Wrote(hash, _) => file = Some(hash),
            Did::Deleted(_) => file = None,
            Did::Trashed(marker, _) => {
                markers.insert(marker);
            }
            Did::Restored(marker, _) => {
                markers.remove(&marker);
            }
        }
        let holds = file.filter(|_| markers.is_empty());
        untold = holds.is_none() && (untold || agreed.is_some_and(|from| moment.is_before(from)));
        if untold {
            continue;
        }
        if steps.last().map_or(holds.is_some(), |last| *last != holds) {
            steps.push(holds);
            deleted_at = event.at;
        }
    }
    let holds = now.as_ref().map(|shown| shown.content_hash);
    if untold && holds.is_none() {
        return None;
    }
    if steps.last() == Some(&holds) {
        steps.pop();
    }
    steps.reverse();
    steps.truncate(MAX_PAST);
    Some(Row {
        at: now.as_ref().map_or(deleted_at, |shown| shown.modified_unix),
        now,
        past: steps,
    })
}

#[cfg(test)]
mod tests;
