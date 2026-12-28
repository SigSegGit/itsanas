//! What a replay applies of the logs, and in what order.
//!
//! Every replay reads whole chains, whatever this device still has of what
//! they say: its content let go of, the trace of a delete gone with its year.
//! So what is over is told from the logs, here, and not from what is left.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_crypto::{DeviceId, UserId};
use itsanas_store::{
    CausalOrder, ChainRead, FileEntry, LogEntry, Operation, SegmentEnvelope, Store, StoreError,
    VersionVector,
};

use crate::{
    conflict,
    engine::{Replay, SyncReport},
    error::Result,
};

/// The order a replay applies its entries in, by their place in it.
#[derive(Debug)]
pub(crate) struct Plan {
    pub(crate) order: Vec<usize>,
    /// The upserts a later version of the same path supersedes.
    /// The upserts another one, made apart, keeps the path from; none in a
    /// replay of the others' logs alone, where that other one comes too.
    pub(crate) losers: BTreeSet<usize>,
    /// Those of them whose content another one's copy holds.
    pub(crate) alike: BTreeSet<usize>,
}

impl Plan {
    pub(crate) fn of(entries: &[Replayed], replay: Replay) -> Self {
        // Every entry a later one supersedes goes last: by then the later
        // version is in place and the old one is passed over without a fetch.
        // A replay from nothing (a restore, a new phone) thus downloads what
        // the account holds now, not its whole history, and finishes in one
        // round once the old chunks were collected, which would otherwise
        // defer for ever.
        let superseded = superseded_upserts(entries);
        let order = (0..entries.len())
            .filter(|at| !superseded.contains(at))
            .chain(superseded.iter().copied())
            .collect();
        // Only what was asked for comes in such a replay, and a copy may be.
        let (losers, alike) = match replay {
            Replay::IncludingOwn => set_aside_by_another(entries, &superseded),
            Replay::OthersOnly => <_>::default(),
        };
        Self {
            order,
            losers,
            alike,
        }
    }
}

/// How many concurrent versions of one path `superseded_upserts` follows.
const MAX_CONCURRENT_TRACKED: usize = 64;

/// One entry of a peer's log, with the device that wrote it and the account.
pub(crate) type Replayed = (DeviceId, UserId, LogEntry);

/// The entries of whole chains, each segment checked and opened once, and let go
/// of before the next one is read.
#[derive(Debug, Default)]
pub struct Checked(pub(crate) Vec<Replayed>);

impl Checked {
    /// Take the chain of `device` that `each` gives, oldest first, until it is
    /// told to stop. A segment that does not verify, does not follow the one
    /// before or does not open is answered, and then nothing of the chain stays.
    ///
    /// # Errors
    ///
    /// When `each` fails: the disk's word, not the chain's.
    pub fn take(
        &mut self,
        store: &Store,
        device: DeviceId,
        each: impl FnOnce(&mut dyn FnMut(SegmentEnvelope) -> bool) -> itsanas_store::Result<()>,
    ) -> itsanas_store::Result<Option<StoreError>> {
        let before = self.0.len();
        let mut chain = ChainRead::default();
        let mut refused = None;
        each(&mut |envelope| {
            let opened = chain
                .next(&envelope)
                .and_then(|()| store.open_segment(&envelope));
            match opened {
                Ok(body) => {
                    let entries = body.entries.into_iter();
                    self.0
                        .extend(entries.map(|entry| (device, envelope.owner, entry)));
                }
                Err(error) => refused = Some(error),
            }
            refused.is_none()
        })?;
        if refused.is_some() {
            self.0.truncate(before);
        }
        Ok(refused)
    }

    /// [`Self::take`], of a chain in memory.
    ///
    /// # Errors
    ///
    /// None: a chain that fails is answered.
    pub fn take_all(
        &mut self,
        store: &Store,
        device: DeviceId,
        chain: Vec<SegmentEnvelope>,
    ) -> itsanas_store::Result<Option<StoreError>> {
        self.take(store, device, |visit| {
            chain.into_iter().all(visit);
            Ok(())
        })
    }
}

/// Every entry of `segments` this round may apply, chain by chain, each chain
/// checked before any of its entries is read.
pub(crate) fn entries_to_apply(
    store: &Store,
    segments: Vec<SegmentEnvelope>,
    replay: Replay,
    report: &mut SyncReport,
) -> Result<Checked> {
    // Chains are per device. A host serves segments from several devices
    // interleaved, so they have to be separated before any chain can be
    // checked — validating the interleaved sequence would report a break on
    // every alternation.
    let mut by_device: BTreeMap<DeviceId, Vec<SegmentEnvelope>> = BTreeMap::new();
    for envelope in segments {
        by_device.entry(envelope.device).or_default().push(envelope);
    }

    let mut checked = Checked::default();
    // BTreeMap iterates in device-id order, so two devices given the same
    // segments apply them in the same order. The merge rules are designed to
    // be order-independent anyway, but determinism here means a divergence
    // shows up as a reproducible test failure rather than a flaky one.
    for (device, mut chain) in by_device {
        // A device's own segments are normally already reflected in its state,
        // so replaying them is pointless work. The exception is a device that
        // has released content: the file is still in the account and still in
        // this chain, and there is no index entry left. See [`Replay`].
        if replay == Replay::OthersOnly && device == store.device_id() {
            continue;
        }
        // A body lifted from this account and re-signed under a host's own
        // key verifies and opens: only the roster says that key is not ours
        // (HANDOVER §10 7). Deferred, not refused: a real sibling whose claim
        // has not arrived yet is applied once it does.
        // A withdrawn device's stops where it was withdrawn.
        if !store.cut_at_its_end(&device, &mut chain)? {
            report.unrostered_chains += 1;
            continue;
        }

        if let Some(error) = checked.take_all(store, device, chain)? {
            return Err(error.into());
        }
    }
    Ok(checked)
}

/// The upserts of `entries` that another entry of the same path supersedes:
/// its version comes strictly after. Removes keep their place: one applied
/// after a later edit would read as a delete that lost to an edit.
///
/// Through the maximal versions of each path, which are few (concurrent
/// edits), so a file saved ten thousand times costs ten thousand comparisons
/// with one version, not with each other.
fn superseded_upserts(entries: &[Replayed]) -> BTreeSet<usize> {
    let mut latest: BTreeMap<&str, Vec<&VersionVector>> = BTreeMap::new();
    for (_, _, entry) in entries {
        let version = entry.operation.version();
        let maxima = latest.entry(entry.operation.path()).or_default();
        if maxima.iter().any(|known| {
            matches!(
                known.compare(version),
                CausalOrder::After | CausalOrder::Equal
            )
        }) {
            continue;
        }
        maxima.retain(|known| known.compare(version) != CausalOrder::Before);
        // Past the cap, a path's later versions are not tracked: an entry is
        // still only marked superseded by a version truly after it, so the
        // replay stays right and merely stops saving fetches on that path,
        // where thousands of concurrent versions would cost their square.
        if maxima.len() < MAX_CONCURRENT_TRACKED {
            maxima.push(version);
        }
    }
    entries
        .iter()
        .enumerate()
        .filter(|(_, (_, _, entry))| {
            matches!(entry.operation, Operation::Upsert { .. })
                && latest[entry.operation.path()]
                    .iter()
                    .any(|known| known.compare(entry.operation.version()) == CausalOrder::After)
        })
        .map(|(index, _)| index)
        .collect()
}

/// The paths `entries` write a file at.
pub(crate) fn written_in(entries: &[Replayed]) -> impl Iterator<Item = &str> {
    entries
        .iter()
        .filter(|(_, _, entry)| matches!(entry.operation, Operation::Upsert { .. }))
        .map(|(_, _, entry)| entry.operation.path())
}

/// Take out of `entries` every version of a file that a delete saw, or an edit
/// made here: the logs say it is not the file whether or not this device still
/// has what came after it.
///
/// The traces of deletes go after the time the account keeps them
/// ([`itsanas_store::traces`]) and this device's content goes under a limit or
/// freed by hand; the logs stay, and any later replay reads them whole. A pull
/// replays the other devices' logs alone, so without this one's own a file it
/// had deleted came back, here only, the day its trace went; one it had edited
/// and let go of came back as it was before the edit, and the next edit was
/// made over that, with the date to replace the first; and one written anew at
/// a deleted name had the deleted content set beside it as a conflict. So with
/// a version set aside whose copy was since deleted: it was made again.
pub(crate) fn leave_out_the_past(
    store: &Store,
    entries: &mut Vec<Replayed>,
    replay: Replay,
) -> Result<()> {
    let written: BTreeSet<&str> = written_in(entries).collect();
    let mut later: BTreeMap<String, Vec<VersionVector>> = BTreeMap::new();
    let copies = format!(".{}-", conflict::CONFLICT_MARKER);
    let mut note = |operation: &Operation| {
        let (path, version) = (operation.path(), operation.version());
        if written.contains(path) || path.contains(&copies) {
            let known = later.entry(path.to_owned()).or_default();
            // Only the latest: a name used and deleted a thousand times.
            known.retain(|earlier| !version.dominates(earlier));
            known.push(version.clone());
        }
    };
    for (_, _, entry) in entries.iter() {
        if matches!(entry.operation, Operation::Remove { .. }) {
            note(&entry.operation);
        }
    }
    if replay == Replay::OthersOnly && !written.is_empty() {
        store.each_segment(|envelope| {
            for entry in store.open_segment(&envelope)?.entries {
                note(&entry.operation);
            }
            Ok(())
        })?;
    }
    // A version set aside whose copy was deleted or edited since is over too,
    // and with it every one it came after.
    if later.keys().any(|path| path.contains(&copies)) {
        for (path, entry) in settled_by_their_copy(entries, &later) {
            store.note_over(&path, &entry)?;
            later.entry(path).or_default().push(entry.version);
        }
    }
    entries.retain(|(_, _, entry)| match &entry.operation {
        Operation::Upsert { path, entry } => !later
            .get(path)
            .is_some_and(|later| later.iter().any(|later| later.dominates(&entry.version))),
        Operation::Remove { .. } => true,
    });
    Ok(())
}

/// The versions in `entries` whose copy something of `later` came after, and
/// those made apart from one of them that hold the same: whoever edited or
/// deleted that copy had their content before them.
fn settled_by_their_copy(
    entries: &[Replayed],
    later: &BTreeMap<String, Vec<VersionVector>>,
) -> Vec<(String, FileEntry)> {
    let written = || {
        entries
            .iter()
            .filter_map(|(_, _, entry)| match &entry.operation {
                Operation::Upsert { path, entry } => Some((path.as_str(), entry)),
                Operation::Remove { .. } => None,
            })
    };
    let mut over: BTreeMap<&str, Vec<&FileEntry>> = BTreeMap::new();
    for (path, entry) in written() {
        let (author, sequence) = entry.authorship();
        // A copy the log names at this very version is that copy.
        let after = |later: &VersionVector| later.compare(&entry.version) == CausalOrder::After;
        if later
            .get(&conflict::sibling_path(path, author, sequence))
            .is_some_and(|later| later.iter().any(after))
        {
            over.entry(path).or_default().push(entry);
        }
    }
    // One another edit came after is no conflict any more, and says nothing of
    // the others.
    let superseded = |path: &str, one: &FileEntry| {
        written().any(|(other, entry)| {
            other == path && entry.version.compare(&one.version) == CausalOrder::After
        })
    };
    let mut settled = Vec::new();
    for (path, gone) in &over {
        settled.extend(gone.iter().map(|one| ((*path).to_owned(), (*one).clone())));
        let last: Vec<_> = gone.iter().filter(|one| !superseded(path, one)).collect();
        for (_, entry) in written().filter(|(other, _)| other == path) {
            let same = |one: &&&FileEntry| {
                conflict::alike(one, entry)
                    && one.version.compare(&entry.version) == CausalOrder::Concurrent
            };
            if last.iter().any(same) {
                settled.push(((*path).to_owned(), entry.clone()));
            }
        }
    }
    settled
}

/// The upserts of `entries` that another, made apart, keeps the path from,
/// `superseded` ones left out; and those of them whose content is in the copy
/// of another ([`conflict::standing`]).
fn set_aside_by_another(
    entries: &[Replayed],
    superseded: &BTreeSet<usize>,
) -> (BTreeSet<usize>, BTreeSet<usize>) {
    let mut latest: BTreeMap<&str, Vec<(usize, &FileEntry)>> = BTreeMap::new();
    for (at, (_, _, entry)) in entries.iter().enumerate() {
        if let Operation::Upsert { path, entry } = &entry.operation
            && !superseded.contains(&at)
        {
            latest.entry(path).or_default().push((at, entry));
        }
    }
    let (mut losers, mut alike) = (BTreeSet::new(), BTreeSet::new());
    for all in latest.into_values().filter(|all| all.len() > 1) {
        let files: Vec<FileEntry> = all.iter().map(|(_, entry)| (*entry).clone()).collect();
        let Some(standing) = conflict::standing(&files) else {
            continue;
        };
        for (at, entry) in all {
            if conflict::alike(entry, &standing.at_path) {
                continue;
            }
            let has_copy = |copy: &FileEntry| copy.authorship() == entry.authorship();
            if standing.copies.iter().any(has_copy) {
                losers.insert(at);
            } else {
                alike.insert(at);
            }
        }
    }
    (losers, alike)
}
