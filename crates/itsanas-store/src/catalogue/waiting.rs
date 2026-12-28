//! What was written on a device and is in no sealed log yet
//! ([`Store::hold_log`]), on a cold copy of the account: sealed for the account
//! beside the logs, and said again by the machine the copy is read into, in its
//! own log. Put in the log of the device that wrote it, it would fork that log.

//!
//! It may have been written on a disk put back to an older image, under numbers
//! that the part of its log the image lacks had given already: a number says
//! which came last only once it is known what was written under it.

use std::collections::{BTreeMap, btree_map::Entry};

use itsanas_crypto::DeviceId;
use serde::{Deserialize, Serialize};

use super::{
    still_a_file,
    walk::{Walk, each_body},
    walk_vault,
};
use crate::{
    conflict,
    error::Result,
    index::now_unix,
    oplog::{FileEntry, LogEntry, Operation},
    store::{Store, is_said},
    vault::Vault,
    version::VersionVector,
};

/// What the list of what waits is sealed as.
const PURPOSE: &str = "waiting-entries";

/// An entry that is in no sealed log yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// The device that wrote it.
    from: DeviceId,
    /// The first number past the end of its log as it was there.
    began: u64,
    /// What stands in versions for all that waited there with it ([`run_of`]).
    run: DeviceId,
    entry: LogEntry,
}

/// How much of the name of a run is the run's own: the rest is its device's.
const OF_THE_RUN: usize = 16;

/// The end of the names of all runs of `from`.
fn runs_of(from: &DeviceId) -> [u8; 32] {
    blake3::derive_key("itsanas v1 runs of a device", from.as_bytes())
}

/// The name of what `from` wrote from `first` on, `first` being the first entry
/// past its log. No device has it: another run of the same device, on the same
/// image, gives the same numbers, and not the same name.
fn run_of(from: &DeviceId, first: &LogEntry) -> Result<DeviceId> {
    let mut hasher = blake3::Hasher::new_derive_key("itsanas v1 what waited on a device");
    hasher.update(from.as_bytes());
    hasher.update(&postcard::to_stdvec(first)?);
    let mut name = runs_of(from);
    name[..OF_THE_RUN].copy_from_slice(&hasher.finalize().as_bytes()[..OF_THE_RUN]);
    Ok(DeviceId::from_bytes(name))
}

impl Waiting {
    fn path(&self) -> &str {
        self.entry.operation.path()
    }

    /// Its version, with the numbers that a longer log of the same device may
    /// have given to something else said of its run instead.
    fn apart(&self) -> VersionVector {
        let version = self.entry.operation.version();
        let at = version.get(&self.from);
        if at < self.began {
            return version.clone();
        }
        let mut apart = version.without(|device, _| *device == self.from);
        if self.began > 1 {
            apart.observe(self.from, self.began - 1);
        }
        apart.observe(self.run, at);
        apart
    }

    /// Whether `version` has seen another run of the same device, whose numbers
    /// may be the same.
    fn is_after_another(&self, version: &VersionVector) -> bool {
        let runs = runs_of(&self.from);
        let another = |device: &DeviceId, _| {
            *device != self.run && device.as_bytes()[OF_THE_RUN..] == runs[OF_THE_RUN..]
        };
        version.without(another).len() < version.len()
    }

    /// The operation, at `version`. A file of its device is by its run: the name
    /// of its copy is then of no version of the log.
    fn at(self, version: VersionVector) -> Operation {
        match self.entry.operation {
            Operation::Upsert { path, mut entry } => {
                if entry.author == self.from {
                    entry.author = self.run;
                }
                entry.version = version;
                Operation::Upsert { path, entry }
            }
            Operation::Remove { path, .. } => Operation::Remove { path, version },
        }
    }
}

/// What waits here.
fn waiting_here(store: &Store) -> Result<Vec<Waiting>> {
    let pending = store.unsealed_entries()?;
    let Some(first) = pending.first() else {
        return Ok(Vec::new());
    };
    let from = store.device_id();
    let (began, run) = (first.sequence, run_of(&from, first)?);
    let waiting = pending.into_iter().map(|entry| Waiting {
        from,
        began,
        run,
        entry,
    });
    Ok(waiting.collect())
}

/// The last words of `waiting` on each path: those no other one has seen.
fn last_words(waiting: Vec<Waiting>) -> Vec<Waiting> {
    let mut last: BTreeMap<String, Vec<(VersionVector, Waiting)>> = BTreeMap::new();
    for one in waiting {
        let version = one.apart();
        let words = last.entry(one.path().to_owned()).or_default();
        if words.iter().any(|(word, _)| word.dominates(&version)) {
            continue;
        }
        words.retain(|(word, _)| !version.dominates(word));
        words.push((version, one));
    }
    let words = last.into_values().flatten();
    words.map(|(_, one)| one).collect()
}

/// Whether one of the versions of `path` known here `is`.
fn any_known(
    store: &Store,
    walk: &Walk,
    path: &str,
    is: impl Fn(&VersionVector) -> bool,
) -> Result<bool> {
    let logged = walk.latest.get(path);
    Ok(logged.is_some_and(|latest| is(&latest.version)) || is(&store.version_at(path)?))
}

/// Whether `version` of `path` is known here, or something that came after it.
fn is_known(store: &Store, walk: &Walk, path: &str, version: &VersionVector) -> Result<bool> {
    any_known(store, walk, path, |known| known.dominates(version))
}

/// What the log of `from` says from number `began` on, as far as it is here.
fn said_since(store: &Store, vault: &Vault, from: DeviceId, began: u64) -> Result<Vec<LogEntry>> {
    let mut since = Vec::new();
    let mut take = |entries: Vec<LogEntry>| {
        since.extend(entries.into_iter().filter(|one| one.sequence >= began));
    };
    if from == store.device_id() {
        store.each_segment(|envelope| {
            take(store.open_segment(&envelope)?.entries);
            Ok(())
        })?;
        take(store.unsealed_entries()?);
    } else if !each_body(store, vault, from, take)? {
        since.clear();
    }
    Ok(since)
}

/// Those of `waiting` that this machine never heard of, each with its version as
/// it is to be read here.
fn unheard(
    store: &Store,
    vault: &Vault,
    walk: &Walk,
    waiting: Vec<Waiting>,
) -> Result<Vec<(Waiting, VersionVector)>> {
    let mut logs: BTreeMap<(DeviceId, u64), Vec<LogEntry>> = BTreeMap::new();
    for one in &waiting {
        if let Entry::Vacant(log) = logs.entry((one.from, one.began)) {
            log.insert(said_since(store, vault, one.from, one.began)?);
        }
    }
    let mut unheard = Vec::new();
    for one in waiting {
        let since = &logs[&(one.from, one.began)];
        if since.iter().any(|said| is_said(said, &one.entry)) {
            continue;
        }
        let mut version = one.apart();
        if is_known(store, walk, one.path(), &version)? {
            continue;
        }
        let first = since.first().map(|first| run_of(&one.from, first));
        let same_log = first.transpose()?.is_none_or(|run| run == one.run);
        let after_another =
            any_known(store, walk, one.path(), |known| one.is_after_another(known))?;
        // Its numbers were given once: they say what they always do.
        if same_log && !after_another {
            let plain = one.entry.operation.version();
            if is_known(store, walk, one.path(), plain)? {
                continue;
            }
            version.merge(plain);
        }
        unheard.push((one, version));
    }
    Ok(unheard)
}

/// What a copy is to hold beside the logs: what waits here, and of `earlier`,
/// what the copy already held, all this machine never heard of.
///
/// To be asked before the logs are read: what is sealed meanwhile is then in
/// both, and not in neither.
///
/// # Errors
///
/// If the store or the vault cannot be read.
pub fn waiting_for_copy(
    store: &Store,
    vault: &Vault,
    earlier: Vec<Waiting>,
) -> Result<Vec<Waiting>> {
    let mut waiting = waiting_here(store)?;
    if !earlier.is_empty() {
        let walk = walk_vault(store, vault)?;
        for (one, _) in unheard(store, vault, &walk, earlier)? {
            waiting.push(one);
        }
    }
    Ok(last_words(waiting))
}

/// `waiting`, sealed so that the account alone reads it.
///
/// # Errors
///
/// When it cannot be sealed.
pub fn seal_waiting(store: &Store, waiting: &[Waiting]) -> Result<Vec<u8>> {
    store.seal_apart(PURPOSE, &postcard::to_stdvec(waiting)?)
}

/// What [`seal_waiting`] sealed.
///
/// # Errors
///
/// When it is damaged, or another account's.
pub fn open_waiting(store: &Store, sealed: &[u8]) -> Result<Vec<Waiting>> {
    let mut waiting: Vec<Waiting> = postcard::from_bytes(&store.open_apart(PURPOSE, sealed)?)?;
    waiting.retain_mut(|one| one.entry.operation.fit());
    Ok(waiting)
}

/// What came of [`bring_waiting`], in changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Brought {
    /// Said again here.
    pub said: usize,
    /// Not said: the content is not here, and an older one is.
    pub left: usize,
}

/// Say again what waited on the device a copy was made of, once the copy's logs
/// and contents are in: a version of a file edited apart since stays beside it,
/// and a delete takes no edit it did not see. Done again, it says nothing twice.
///
/// # Errors
///
/// If the store or the vault cannot be read or written.
pub fn bring_waiting(store: &Store, vault: &Vault, waiting: Vec<Waiting>) -> Result<Brought> {
    let mut brought = Brought::default();
    let walk = walk_vault(store, vault)?;
    for (word, version) in unheard(store, vault, &walk, last_words(waiting))? {
        let operation = word.at(version);
        let said = match &operation {
            Operation::Upsert { path, entry } => bring_file(store, &walk, path, entry)?,
            Operation::Remove { .. } => bring_delete(store, &walk, &operation)?,
        };
        if said {
            brought.said += 1;
        } else {
            brought.left += 1;
        }
    }
    store.flush_segment()?;
    Ok(brought)
}

/// What the account has at `path` as far as is known here, on this disk or not.
fn there(store: &Store, walk: &Walk, path: &str) -> Result<Option<FileEntry>> {
    if let Some(here) = store.stat(path)? {
        return Ok(Some(here));
    }
    let Some(latest) = walk.latest.get(path) else {
        return Ok(None);
    };
    Ok(still_a_file(store, path, latest)?.cloned())
}

/// Write `other`, what is at `path`, again: it knows of `version` now, which is
/// settled so for every machine, and for the copy.
fn stays(store: &Store, path: &str, other: &FileEntry, version: &VersionVector) -> Result<()> {
    let is_here = store.stat(path)?.is_some();
    let mut both = other.version.clone();
    both.merge(version);
    store.place(path, other, is_here, Some(&both))?;
    Ok(())
}

/// Say `file` at `path`, or beside what was written there apart; false when it
/// has to wait for its content.
fn bring_file(store: &Store, walk: &Walk, path: &str, file: &FileEntry) -> Result<bool> {
    let whole = file.chunks.iter().all(|chunk| store.has_chunk(chunk));
    let seen = Some(&file.version);
    let there = there(store, walk, path)?;
    let Some(other) = there
        .as_ref()
        .filter(|other| !file.version.dominates(&other.version))
    else {
        // An older content that opens is better than a newer one that does not.
        if there.is_some() && !whole {
            return Ok(false);
        }
        store.place(path, file, whole, seen)?;
        return Ok(true);
    };
    // The account's own notes have no copies: the one there stays.
    if !conflict::alike(other, file) && !crate::deletion::is_reserved(path) {
        let (author, sequence) = file.authorship();
        let copy = conflict::sibling_path(path, author, sequence);
        if !is_known(store, walk, &copy, &file.version)? {
            store.place(&copy, file, whole, seen)?;
        }
    }
    stays(store, path, other, &file.version)?;
    Ok(true)
}

/// [`bring_file`], for a delete.
fn bring_delete(store: &Store, walk: &Walk, operation: &Operation) -> Result<bool> {
    let (path, version) = (operation.path(), operation.version());
    let there = there(store, walk, path)?;
    if let Some(edited) = there.filter(|other| !version.dominates(&other.version)) {
        stays(store, path, &edited, version)?;
        return Ok(true);
    }
    // Made on another machine, whichever: this one's rules may keep the file.
    let another = DeviceId::from_bytes([0; 32]);
    crate::deletion::protect(store, &another, operation, now_unix())?;
    store.remove_unheld(path, version)?;
    Ok(true)
}
