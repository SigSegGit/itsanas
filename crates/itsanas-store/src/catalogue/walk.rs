//! The walk of every log this device can read, and the last one kept: what
//! [`catalogue`](super::catalogue) and its neighbours answer from.
//!
//! Every folder a file manager opens, every page a phone shows and every round
//! asks for it, several times over, and it opens every segment of the account:
//! about a second for twenty thousand (ROADMAP, M11). So the last one is kept,
//! with what the logs were when it was made, and made again when they moved.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
};

use itsanas_crypto::{ChunkId, DeviceId, ObjectId};

#[cfg(doc)]
use super::Catalogue;
use crate::error::Result;
use crate::oplog::{FileEntry, LogEntry, Operation};
use crate::store::Store;
use crate::vault::Vault;
use crate::version::{CausalOrder, VersionVector};

/// The most a kept walk may hold, about: twenty thousand photos of 3 MB. A
/// larger one is made each time, as every walk was: held for good, it would
/// fill a small machine's memory.
const KEPT_BYTES: usize = 64 << 20;

/// What a path of the walk takes beside its chunk ids, about, measured: the
/// name, the entry and its version vectors.
const PATH_BYTES: usize = 1_300;

/// What the logs were when a walk was made. Any segment taken in, sealed or
/// sealed again, and any entry written here, makes another.
#[derive(Debug, PartialEq, Eq)]
struct Logs {
    /// The end of each chain the vault holds for the account.
    heads: Vec<(DeviceId, ObjectId, u64)>,
    /// The end of this device's own.
    mine: Option<ObjectId>,
    /// Past the last entry written here, sealed or not.
    next: u64,
}

/// The last walk of a store's logs. One, whatever is asked.
#[derive(Debug, Default)]
pub(crate) struct Kept(Mutex<Option<(Logs, Arc<Walk>)>>);

/// The last word each path gets across every log this device can read: the
/// walk kept, or a new one when a log moved since.
///
/// Two threads that ask at once make one walk: the second waits for it, as
/// long as its own would have taken.
pub(super) fn walk_vault(store: &Store, vault: &Vault) -> Result<Arc<Walk>> {
    // Only a cache: a panic while it was held left it whole or empty.
    let mut kept = store
        .walked()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    // Read before the logs are. One that moves meanwhile leaves a walk kept
    // under what they no longer are, which the next call makes again.
    let logs = Logs {
        heads: vault.heads_for(store.owner())?,
        mine: store.head_segment()?,
        next: store.next_sequence()?,
    };
    if let Some((of, walk)) = kept.as_ref()
        && *of == logs
    {
        return Ok(Arc::clone(walk));
    }
    // Let go of before the next is made, or both are in memory at once.
    *kept = None;
    let walk = Arc::new(walk(store, vault)?);
    let chunks: usize = walk
        .latest
        .values()
        .flat_map(|latest| latest.file.iter().chain(&latest.aside))
        .map(|file| file.chunks.len())
        .sum();
    if walk.latest.len() * PATH_BYTES + chunks * size_of::<ChunkId>() <= KEPT_BYTES {
        *kept = Some((logs, Arc::clone(&walk)));
    }
    Ok(walk)
}

/// What the log says about one path, while the walk is in progress.
#[derive(Debug)]
pub(super) struct Latest {
    pub(super) version: VersionVector,
    /// `None` for a delete.
    ///
    /// The whole entry rather than its size and date, because the chunk list is
    /// what turns "you have a file you have not downloaded" into "here it is".
    /// Keeping two walks -- one for listing and one for fetching -- is how the
    /// listing and the fetch come to disagree about what a path is.
    pub(super) file: Option<FileEntry>,
    /// The concurrent versions that lost the path to `file`, of another
    /// content: each is a conflict copy wherever both are applied.
    pub(super) aside: Vec<FileEntry>,
    /// The latest deletes of the path, whatever was written there since: a
    /// version one of them saw is gone, even next to a file written anew once
    /// the delete's trace was let go, which does not say it comes after.
    deletes: Vec<VersionVector>,
    /// The name of a copy no log gives ([`name_the_copies`]).
    pub(super) copy: bool,
}

impl Latest {
    /// Note a delete that saw `version`.
    fn deleted(&mut self, version: &VersionVector) {
        if self.is_deleted(version) {
            return;
        }
        self.deletes.retain(|earlier| !version.dominates(earlier));
        self.deletes.push(version.clone());
    }

    /// Of the version at the path and those set aside from it, the one that
    /// keeps the name: another may, once the one it had lost to was edited or
    /// deleted.
    fn contest(&mut self) {
        let wins = |one: &FileEntry, other: &FileEntry| {
            crate::conflict::wins_original_path(one.authorship(), other.authorship())
        };
        let best = (0..self.aside.len()).reduce(|best, at| {
            if wins(&self.aside[at], &self.aside[best]) {
                at
            } else {
                best
            }
        });
        let Some(best) = best else { return };
        if self
            .file
            .as_ref()
            .is_none_or(|had| wins(&self.aside[best], had))
        {
            let next = self.aside.swap_remove(best);
            self.version = next.version.clone();
            self.aside.extend(self.file.replace(next));
        }
    }

    fn is_deleted(&self, version: &VersionVector) -> bool {
        self.deletes.iter().any(|gone| gone.dominates(version))
    }
}

/// The last word each path gets across every log this device can read.
///
/// # Including this device's own
///
/// The obvious version walked only *other* devices' chains, on the reasoning
/// that the index is the authority for anything this machine wrote. That stopped
/// being true the day a device could let go of content: a file this device
/// created and then released has no index entry and no entry in anybody else's
/// chain either, so it vanished from its own listing entirely and `itsanas get`
/// answered "no such file" for a file two other machines were holding.
///
/// Found by running it, not by reading it: a 200 KiB file put on a Raspberry Pi
/// with a 300 KiB limit, pushed to two hosts, released as designed, and then
/// absent from `itsanas ls` on the machine that had made it.
fn walk(store: &Store, vault: &Vault) -> Result<Walk> {
    let mut latest: BTreeMap<String, Latest> = BTreeMap::new();
    let mut complete = true;
    let mut left_out = Vec::new();

    for (device, _, _) in vault.heads_for(store.owner())? {
        if device == store.device_id() {
            continue;
        }

        // A body that does not open under the account's key was not written by
        // it: a free device key signing under this account id, which any vault
        // keeps because it checks a signature and not membership. That chain is
        // left out whole, as the pull leaves it out, or one forgery fails every
        // listing and every on-demand open for good. Left out *and said*: a
        // genuine sibling's segment damaged on this disk lands here too, and
        // its files and deletes must not vanish from a listing calling itself
        // complete.
        //
        // Folded apart for that, and whole: cut at its first 256 segments, a
        // sibling's newer files, deletes and rules were never listed.
        let mut chain = BTreeMap::new();
        if !each_body(store, vault, device, |entries| fold(entries, &mut chain))? {
            complete = false;
            left_out.push(device);
            continue;
        }
        merge(chain, &mut latest);
    }

    // And this device's own chain. Strict here: it failing to open is its own
    // disk or key gone wrong, not a stranger's word, and a listing should say so.
    store.each_segment(|envelope| {
        fold(store.open_segment(&envelope)?.entries, &mut latest);
        Ok(())
    })?;

    // Including what this device has written and not yet announced. A file
    // written and released before the next flush would otherwise be in no log
    // this walk reads, which is the same disappearance by a narrower door.
    fold(store.unsealed_entries()?, &mut latest);
    name_the_copies(&mut latest);

    left_out.sort_unstable();
    Ok(Walk {
        latest,
        complete,
        left_out,
    })
}

/// Give each version that lost its path the name of its copy, where the engine
/// puts it ([`crate::conflict::sibling_path`]): no log names a copy before it
/// is edited, deleted or left behind by an edit, and it is a file of the
/// account like any other. A machine with a limit, or that only lists, did not
/// show it; and before its limit counted it, made it again at every round.
fn name_the_copies(latest: &mut BTreeMap<String, Latest>) {
    let mut copies = Vec::new();
    for (path, known) in &*latest {
        for lost in &known.aside {
            let (author, sequence) = lost.authorship();
            let copy = crate::conflict::sibling_path(path, author, sequence);
            if !latest.contains_key(&copy) {
                copies.push((copy, lost.clone()));
            }
        }
    }
    for (copy, lost) in copies {
        record(latest, copy.clone(), lost.version.clone(), Some(lost));
        if let Some(copy) = latest.get_mut(&copy) {
            copy.copy = true;
        }
    }
}

/// What one walk of the vault found.
#[derive(Debug)]
pub(crate) struct Walk {
    /// The last word on each path.
    pub(super) latest: BTreeMap<String, Latest>,
    /// Whether every segment was read: see [`Catalogue::complete`].
    pub(super) complete: bool,
    /// Chains left out because a segment does not open: see [`Catalogue::left_out`].
    pub(super) left_out: Vec<DeviceId>,
}

/// Read `device`'s chain from the vault, a segment at a time: a whole history
/// is never in memory. False, and no further, when a segment does not open
/// under the account's key; the caller then drops what it took of the chain.
pub(super) fn each_body(
    store: &Store,
    vault: &Vault,
    device: DeviceId,
    mut take: impl FnMut(Vec<LogEntry>),
) -> Result<bool> {
    let mut opens = true;
    vault.each_segment(store.owner(), device, |envelope| {
        match store.open_segment(&envelope) {
            Ok(body) => take(body.entries),
            Err(_) => opens = false,
        }
        opens
    })?;
    Ok(opens)
}

/// Apply a run of log entries to the running answer.
fn fold(entries: Vec<LogEntry>, latest: &mut BTreeMap<String, Latest>) {
    for entry in entries {
        let version = entry.operation.version().clone();
        let (path, file) = match entry.operation {
            Operation::Upsert { path, entry } => (path, Some(entry)),
            Operation::Remove { path, .. } => (path, None),
        };
        record(latest, path, version, file);
    }
}

/// Add what one whole chain said to the running answer.
fn merge(chain: BTreeMap<String, Latest>, latest: &mut BTreeMap<String, Latest>) {
    for (path, said) in chain {
        for version in &said.deletes {
            record(latest, path.clone(), version.clone(), None);
        }
        record(latest, path.clone(), said.version, said.file);
        for lost in said.aside {
            record(latest, path.clone(), lost.version.clone(), Some(lost));
        }
    }
}

/// Keep the operation that should decide what a listing shows.
fn record(
    latest: &mut BTreeMap<String, Latest>,
    path: String,
    version: VersionVector,
    file: Option<FileEntry>,
) {
    match latest.get_mut(&path) {
        None => {
            let deletes = file.is_none().then(|| version.clone());
            latest.insert(
                path,
                Latest {
                    version,
                    file,
                    aside: Vec::new(),
                    deletes: deletes.into_iter().collect(),
                    copy: false,
                },
            );
        }
        Some(held) => {
            if file.is_none() {
                held.deleted(&version);
            } else if held.is_deleted(&version) {
                return;
            }
            // Nor is one that a version set aside has seen.
            if held
                .aside
                .iter()
                .any(|lost| lost.version.dominates(&version))
            {
                return;
            }
            // A version another has seen is no conflict any more.
            held.aside
                .retain(|lost| version.compare(&lost.version) != CausalOrder::After);
            record_over(held, version, file);
            held.contest();
        }
    }
}

/// [`record`], where the path is already known.
fn record_over(held: &mut Latest, version: VersionVector, file: Option<FileEntry>) {
    match version.compare(&held.version) {
        CausalOrder::After => {
            held.version = version;
            held.file = file;
        }
        CausalOrder::Before | CausalOrder::Equal => {}
        // Concurrent. A delete racing an edit loses, because an unexpected
        // file costs a second and a lost edit is unrecoverable — the same
        // asymmetry the merge engine applies. So if either side is a file,
        // the listing shows a file.
        CausalOrder::Concurrent => {
            let Some(incoming) = file else {
                return;
            };
            let Some(had) = held.file.as_ref() else {
                held.version = version;
                held.file = Some(incoming);
                return;
            };
            // Two edits: the one the engine puts at the path, or the
            // listing would name a version no machine shows there.
            let same = had.content_hash == incoming.content_hash;
            let wins = crate::conflict::wins_original_path(incoming.authorship(), had.authorship());
            let lost = if wins {
                held.file.replace(incoming)
            } else {
                Some(incoming)
            };
            if same {
                held.version.merge(&version);
            } else {
                if wins {
                    held.version = version;
                }
                held.aside.extend(lost);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    fn store(root: &std::path::Path, seed: u8) -> Store {
        Store::open_for_testing(
            root,
            UserKeys::derive(&MasterSecret::from_bytes([0xE4; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
            crate::ChunkerConfig::default(),
        )
        .expect("store")
    }

    /// A listing with nothing changed opens no segment again, and any change of
    /// a log is in the next one: an entry not sealed yet, a segment of this
    /// device, one of another. Sabotage: keep no walk; or answer the kept one
    /// whatever the logs are.
    #[test]
    fn red_team_the_logs_are_walked_again_when_they_moved_and_only_then() {
        let dir = tempfile::tempdir().expect("temp dir");
        let here = store(&dir.path().join("here"), 1);
        let sibling = store(&dir.path().join("sibling"), 2);
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        let walked = || walk_vault(&here, &vault).expect("walk");
        let mut last = walked();
        let mut moved = |paths: usize, why: &str| {
            let now = walked();
            assert!(!Arc::ptr_eq(&last, &now), "{why}: the old walk answers");
            assert_eq!(now.latest.len(), paths, "{why}");
            assert!(Arc::ptr_eq(&now, &walked()), "{why}: walked for nothing");
            last = now;
        };

        here.write_file("a.txt", b"a").expect("write");
        moved(1, "written, not sealed");
        here.flush_segment().expect("flush");
        moved(1, "sealed");
        sibling.write_file("b.txt", b"b").expect("write");
        let segment = sibling.flush_segment().expect("flush").expect("one");
        vault.put_segment(&segment).expect("put");
        moved(2, "a sibling's segment");
    }

    /// Whatever order the logs are read in, one version keeps the name and the
    /// same ones are set aside: a delete, an edit that saw the version it lost
    /// to, a file written anew once a delete's trace was gone. Sabotages: no
    /// contest once the winner was edited; a version one set aside has seen
    /// taken for another; a delete forgotten once something was written since.
    #[test]
    fn red_team_a_path_reads_the_same_in_whatever_order_the_logs_come() {
        use itsanas_crypto::DeviceId;
        let device = |byte: u8| DeviceId::from_bytes([byte; 32]);
        let after = |seen: &VersionVector, byte: u8, at: u64| seen.advanced(device(byte), at);
        let base = after(&VersionVector::new(), 5, 1);
        for authors in [
            [1, 2, 3],
            [1, 3, 2],
            [2, 1, 3],
            [2, 3, 1],
            [3, 1, 2],
            [3, 2, 1],
        ] {
            let [one, two, three] = authors;
            let apart = after(&base, one, 10);
            let first = after(&base, two, 10);
            let second = after(&first, three, 20);
            let gone = after(&base, one, 30);
            let anew = after(&VersionVector::new(), two, 40);
            let histories: [&[(&VersionVector, u8)]; 3] = [
                &[(&base, 5), (&apart, one), (&first, two), (&second, three)],
                &[(&base, 5), (&gone, 0), (&anew, two)],
                &[(&apart, one), (&first, two), (&gone, 0), (&second, three)],
            ];
            for history in histories {
                let mut answers = std::collections::BTreeSet::new();
                for order in orders(history.len()) {
                    let mut latest = BTreeMap::new();
                    for at in order {
                        let (version, author) = history[at];
                        let file = (author > 0).then(|| FileEntry {
                            size: at as u64,
                            modified_unix: 0,
                            content_hash: *blake3::hash(format!("{author} {at}").as_bytes())
                                .as_bytes(),
                            chunks: Vec::new(),
                            version: version.clone(),
                            author: device(author),
                        });
                        record(&mut latest, "a".to_owned(), version.clone(), file);
                    }
                    let known = &latest["a"];
                    let name = |file: &FileEntry| file.version.key();
                    let mut aside: Vec<String> = known.aside.iter().map(name).collect();
                    aside.sort();
                    answers.insert((known.file.as_ref().map(name), aside));
                }
                assert_eq!(answers.len(), 1, "{authors:?}: {answers:#?}");
            }
        }
    }

    /// Every order of `count` things.
    fn orders(count: usize) -> Vec<Vec<usize>> {
        (0..count).fold(vec![Vec::new()], |orders, next| {
            let put = |order: &Vec<usize>, at: usize| {
                let mut order = order.clone();
                order.insert(at, next);
                order
            };
            orders
                .iter()
                .flat_map(|order| {
                    (0..=order.len())
                        .map(|at| put(order, at))
                        .collect::<Vec<_>>()
                })
                .collect()
        })
    }
}
