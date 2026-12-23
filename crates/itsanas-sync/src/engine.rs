//! Applying another device's operations to this one.
//!
//! Everything here is a pure decision about *causality*: given what this device
//! already believes about a path and what a peer is claiming, which of the two
//! survives, and does the other need somewhere to live?
//!
//! # The decision table
//!
//! | Local state | Remote says | Outcome |
//! | --- | --- | --- |
//! | nothing | upsert | adopt |
//! | nothing | remove | record the tombstone |
//! | file, older | upsert | adopt |
//! | file, newer or equal | anything | ignore |
//! | file, concurrent | upsert | **conflict** — both survive, one moves aside |
//! | file, concurrent | remove | keep the file; the delete loses |
//! | tombstone, older | upsert | adopt — the file comes back |
//! | tombstone, concurrent | upsert | adopt — the edit beats the delete |
//! | tombstone, newer or equal | upsert | stay deleted |
//!
//! # Why a delete loses every race it does not clearly win
//!
//! A delete that is concurrent with an edit is discarded, and the file stays.
//! That is deliberate asymmetry. If the delete wins, somebody's edit is gone
//! and no action they can take recovers it. If the edit wins, somebody sees a
//! file they thought they had deleted, and deleting it again takes one second.
//! The two errors are not remotely equal in cost, so the tie goes to the edit.
//!
//! A delete that *demonstrably saw* the edit — its version dominates — is
//! honoured normally. This rule only governs genuine races.

use std::collections::BTreeSet;

use itsanas_crypto::{ChunkId, DeviceId, UserId};
use itsanas_store::{
    CausalOrder, FileEntry, LogEntry, Operation, SegmentEnvelope, Store, Tombstone, VersionVector,
};

use crate::{
    conflict,
    error::Result,
    history::{Plan, entries_to_apply, leave_out_the_past, written_in},
    source::ChunkSource,
};

/// What applying one operation did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    /// The remote version was newer, or the path was unknown. Taken.
    Adopted,
    /// This device already knew this exact version.
    AlreadyKnown,
    /// This device holds something strictly newer. Nothing to do.
    Superseded,
    /// Concurrent edits. Both survive; the loser was written to `sibling`.
    Conflicted {
        /// Where the losing version now lives.
        sibling: String,
        /// Whether the incoming version is the one that kept the original path.
        remote_kept_original: bool,
    },
    /// A delete raced an edit and lost. The file stays.
    DeleteLostToEdit,
    /// The operation could not be applied because its chunks are not available
    /// from any host this device can currently reach.
    ///
    /// Not an error: the usual cause is that the device holding them is asleep.
    /// The operation is simply retried on a later sync round.
    Deferred {
        /// How many of the operation's chunks are missing. None when the file
        /// was written, deleted or let go of here while they came: the next
        /// round decides again, on what is here by then.
        missing: usize,
    },
    /// The file would take this device past what its disk may hold for the
    /// account -- the rest is owed to other people's pledged data -- so none
    /// of it was fetched. Counted as deferred as well: the round is not
    /// finished, and the file comes in once room appears.
    NoRoom {
        /// The file's size.
        incoming: u64,
        /// What this disk could still take for the account.
        room: u64,
    },
    /// The file is not here and this device chose not to have it
    /// ([`ChunkSource::leaves_out`]). Nothing is waited for: not a deferral.
    LeftOut,
}

/// One operation's outcome, with the path it applied to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub path: String,
    pub applied: Applied,
}

/// How many refused devices a [`SyncReport`] names; past it they are counted.
///
/// A device key is free, so a host can serve one forged chain per key it
/// minted: naming every one would hand it the length of the owner's line.
pub const REFUSED_DEVICES_NAMED: usize = 3;

/// Statistics for one sync round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub adopted: usize,
    pub already_known: usize,
    pub superseded: usize,
    pub conflicted: usize,
    pub deletes_lost: usize,
    pub deferred: usize,
    /// Of `deferred`, the files left elsewhere because this disk had no room.
    pub no_room: usize,
    /// Files this device chose not to have. Not deferred: no later round is
    /// expected to bring them.
    pub left_out: usize,
    /// Device chains left out of this round because a segment on them failed
    /// its signature, its chain or its seal. Said apart from `deferred`: a
    /// sleeping peer fixes itself, a refused chain waits for an honest copy.
    pub refused_chains: usize,
    /// The first [`REFUSED_DEVICES_NAMED`] of those devices, in id order, so
    /// the owner can tell a stranger's key from a stale sibling of their own.
    pub refused_devices: Vec<DeviceId>,
    /// Device chains left out because their device is not on this account's
    /// roster: a stranger's key, or a sibling whose claim has not reached
    /// this node yet. Applied on a later round once its claim is admitted.
    pub unrostered_chains: usize,
    /// How many log segments this session brought.
    pub segments_read: usize,
    /// How many of a long log are still to come. None of what is here is
    /// applied before: its start says that files deleted since are there.
    pub segments_unread: u64,
}

impl SyncReport {
    fn record(&mut self, applied: &Applied) {
        match applied {
            Applied::Adopted => self.adopted += 1,
            Applied::AlreadyKnown => self.already_known += 1,
            Applied::Superseded => self.superseded += 1,
            Applied::Conflicted { .. } => self.conflicted += 1,
            Applied::DeleteLostToEdit => self.deletes_lost += 1,
            Applied::Deferred { .. } => self.deferred += 1,
            Applied::NoRoom { .. } => {
                self.deferred += 1;
                self.no_room += 1;
            }
            Applied::LeftOut => self.left_out += 1,
        }
    }

    /// Add `other`'s counts to this one, all but the refused chains.
    ///
    /// Destructured field by field so that a counter added later fails to
    /// compile here instead of being dropped when per-chain reports are summed.
    /// The refused chains are left to [`Self::note_refused`].
    pub fn absorb(&mut self, other: &Self) {
        let Self {
            adopted,
            already_known,
            superseded,
            conflicted,
            deletes_lost,
            deferred,
            no_room,
            left_out,
            refused_chains,
            refused_devices,
            unrostered_chains,
            segments_read,
            segments_unread,
        } = other;
        self.adopted += adopted;
        self.already_known += already_known;
        self.superseded += superseded;
        self.conflicted += conflicted;
        self.deletes_lost += deletes_lost;
        self.deferred += deferred;
        self.no_room += no_room;
        self.left_out += left_out;
        self.unrostered_chains += unrostered_chains;
        self.segments_read += segments_read;
        self.segments_unread = self.segments_unread.max(*segments_unread);
        // Not summed. The refused chains are a set of devices, set whole by
        // `note_refused` once a round knows them all: two reports that each
        // refused the same stranger's chain would add up to two chains, and
        // the sync line would say "and 1 more" of a device that is not there.
        let _ = (refused_chains, refused_devices);
    }

    /// Count and name the devices whose chain this round refused.
    ///
    /// Set from the whole refused set rather than summed, because a chain
    /// refused at two stages of one round is still one device.
    pub fn note_refused(&mut self, refused: &BTreeSet<DeviceId>) {
        self.refused_chains = refused.len();
        self.refused_devices = refused
            .iter()
            .copied()
            .take(REFUSED_DEVICES_NAMED)
            .collect();
    }

    /// Whether anything still needs another round.
    #[must_use]
    pub const fn needs_another_round(&self) -> bool {
        self.deferred > 0 || self.segments_unread > 0
    }

    /// Whether this round changed anything at all.
    #[must_use]
    pub const fn changed_anything(&self) -> bool {
        self.adopted > 0 || self.conflicted > 0
    }
}

/// Apply a peer's segments to `store`, fetching any chunks it needs.
///
/// Segments must be presented oldest first. Their envelopes are verified and
/// their chain checked before anything is applied, so a host that tampered with
/// or dropped a segment is caught before its content can influence local state.
pub fn apply_segments(
    store: &Store,
    segments: &[SegmentEnvelope],
    source: &dyn ChunkSource,
) -> Result<(SyncReport, Vec<Outcome>)> {
    apply_replaying(store, segments.to_vec(), source, Replay::OthersOnly)
}

/// Whether to replay this device's own chain as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replay {
    /// The ordinary rule: a device's own segments are already reflected in its
    /// index, so replaying them is pointless work.
    OthersOnly,
    /// Replay this device's own chain too.
    ///
    /// For the one case where the ordinary rule is false. A device that has
    /// *released* content -- let go of the bytes while the file stays in the
    /// account -- has an operation in its own chain and no index entry, so its
    /// own log is the only log that describes the file. Without this, asking
    /// for that file back answers "no such file" while two other machines are
    /// holding it.
    ///
    /// Only safe with a source that serves a chosen set: replaying with a source
    /// that serves everything would undo every release on the next round.
    IncludingOwn,
}

/// Apply segments, choosing whether this device's own chain is replayed.
///
/// Takes them: a whole history is let go of as it is read, not held beside what
/// was read from it.
///
/// # Errors
///
/// If a chain is broken, a segment fails verification, or the store cannot be
/// written.
pub fn apply_replaying(
    store: &Store,
    segments: Vec<SegmentEnvelope>,
    source: &dyn ChunkSource,
    replay: Replay,
) -> Result<(SyncReport, Vec<Outcome>)> {
    let mut report = SyncReport::default();
    let mut entries = entries_to_apply(store, segments, replay, &mut report)?;
    leave_out_the_past(store, &mut entries, replay)?;
    let source = &crate::source::AskedOnce::new(source);

    let named: BTreeSet<&str> = written_in(&entries).collect();
    let Plan {
        order,
        superseded,
        losers,
    } = Plan::of(&entries, replay);
    let passed: BTreeSet<&str> = superseded
        .iter()
        .map(|at| entries[*at].2.operation.path())
        .collect();
    let mut settled: std::collections::BTreeMap<&str, Vec<&VersionVector>> =
        std::collections::BTreeMap::new();
    let mut outcomes = Vec::with_capacity(entries.len());
    for index in order {
        let (device, owner, entry) = &entries[index];
        let (path, version) = (entry.operation.path(), entry.operation.version());
        // The version that came after this one is in place, or beside a third
        // made apart from both: met again there, this one would be a conflict
        // nobody made.
        if superseded.contains(&index)
            && let Some(later) = settled.get(path)
            && later.iter().any(|later| later.dominates(version))
        {
            report.record(&Applied::Superseded);
            outcomes.push(Outcome {
                path: path.to_owned(),
                applied: Applied::Superseded,
            });
            continue;
        }
        // A file another machine deletes outright is kept here first,
        // when this machine's rules protect (HANDOVER §8 13).
        itsanas_store::deletion::protect(
            store,
            device,
            &entry.operation,
            itsanas_store::now_unix(),
        )?;
        let was_here = store.stat(path)?.is_some();
        let outcome = match &entry.operation {
            Operation::Upsert { entry, .. } if losers.contains(&index) && !was_here => Outcome {
                path: path.to_owned(),
                applied: apply_as_a_copy(store, path, entry, *owner, source)?,
            },
            _ => apply_entry(store, *device, entry, *owner, source)?,
        };
        if !matches!(
            outcome.applied,
            Applied::Deferred { .. } | Applied::NoRoom { .. }
        ) {
            if passed.contains(path) {
                settled.entry(path).or_default().push(version);
            }
            // So is a copy made of a version when what came after it was not
            // here yet, unless a log names it.
            let deleted = was_here && store.stat(path)?.is_none();
            store.settle_copies(path, version, deleted, |copy| named.contains(copy))?;
        }
        report.record(&outcome.applied);
        outcomes.push(outcome);
    }

    Ok((report, outcomes))
}

/// Take in `remote`, which another version keeps `path` from, when that other
/// one is not here: under the name of its copy. At the path, it was shown for
/// the file, and the next edit replaced the version it had lost to.
fn apply_as_a_copy(
    store: &Store,
    path: &str,
    remote: &FileEntry,
    owner: UserId,
    source: &dyn ChunkSource,
) -> Result<Applied> {
    let (author, sequence) = remote.authorship();
    let copy = conflict::sibling_path(path, author, sequence);
    if let Some(settled) = sibling_settled(store, &copy, &remote.version)? {
        return Ok(settled);
    }
    if source.leaves_out(&copy) {
        return Ok(Applied::LeftOut);
    }
    if let Some(room) = store.pull_room(&copy, remote.size, false)? {
        return Ok(Applied::NoRoom {
            incoming: remote.size,
            room,
        });
    }
    let missing = fetch_missing(store, owner, &remote.chunks, source)?;
    if missing > 0 {
        return Ok(Applied::Deferred { missing });
    }
    store.note_set_aside(path, remote)?;
    let seen = store.version_at(&copy)?;
    adopt(store, &[(&copy, &seen, remote)], Applied::Adopted)
}

/// Apply one log entry.
fn apply_entry(
    store: &Store,
    device: DeviceId,
    entry: &LogEntry,
    owner: UserId,
    source: &dyn ChunkSource,
) -> Result<Outcome> {
    let path = entry.operation.path().to_owned();

    let applied = match &entry.operation {
        Operation::Upsert {
            entry: remote_entry,
            ..
        } => apply_upsert(store, &path, remote_entry, owner, source)?,
        Operation::Remove { version, .. } => apply_remove(store, &path, entry, version, device)?,
    };

    Ok(Outcome { path, applied })
}

fn apply_upsert(
    store: &Store,
    path: &str,
    remote: &FileEntry,
    owner: UserId,
    source: &dyn ChunkSource,
) -> Result<Applied> {
    // Decide first, fetch second. Fetching is the expensive part, and most
    // incoming operations are ones this device already knows about.
    let local = store.stat(path)?;
    let mut seen = VersionVector::new();

    if let Some(local) = &local {
        seen.clone_from(&local.version);
        match local.version.compare(&remote.version) {
            CausalOrder::Equal => return Ok(Applied::AlreadyKnown),
            CausalOrder::After => return Ok(Applied::Superseded),
            CausalOrder::Before => {}
            CausalOrder::Concurrent => {
                return apply_conflict(store, path, remote, local, owner, source);
            }
        }
    } else if let Some(tombstone) = store.tombstone(path)? {
        match tombstone.version.compare(&remote.version) {
            // The delete saw this edit, or a later one. Stay deleted.
            CausalOrder::After | CausalOrder::Equal => return Ok(Applied::Superseded),
            // The edit came after the delete, or raced it. Either way the file
            // comes back — see the module docs for why a race resurrects.
            CausalOrder::Before | CausalOrder::Concurrent => {}
        }
        seen = tombstone.version;
    }

    if local.is_none() && source.leaves_out(path) {
        return Ok(Applied::LeftOut);
    }

    // Before the first chunk: a refusal half-way would leave fetched chunks
    // on disk that no index entry counts. See `Store::pull_room`.
    if let Some(room) = store.pull_room(path, remote.size, local.is_some())? {
        return Ok(Applied::NoRoom {
            incoming: remote.size,
            room,
        });
    }

    match fetch_missing(store, owner, &remote.chunks, source)? {
        0 => adopt(store, &[(path, &seen, remote)], Applied::Adopted),
        missing => Ok(Applied::Deferred { missing }),
    }
}

/// Install `entries`, as decided on what was here, and answer `applied`; or put
/// the operation off when one of the paths changed since ([`Store::adopt`]).
fn adopt(
    store: &Store,
    entries: &[(&str, &VersionVector, &FileEntry)],
    applied: Applied,
) -> Result<Applied> {
    Ok(if store.adopt(entries)? {
        applied
    } else {
        Applied::Deferred { missing: 0 }
    })
}

fn apply_conflict(
    store: &Store,
    path: &str,
    remote: &FileEntry,
    local: &FileEntry,
    owner: UserId,
    source: &dyn ChunkSource,
) -> Result<Applied> {
    // Authorship, not "who is running this code". The local copy may itself
    // have been adopted from a third device, and using this device's identity
    // for it would make two devices reach different verdicts about the same
    // pair of versions.
    if remote.content_hash == local.content_hash && remote.size == local.size {
        return same_content(store, path, remote, local, owner, source);
    }
    let (remote_device, remote_sequence) = remote.authorship();
    let (local_device, local_sequence) = local.authorship();

    let remote_wins = conflict::wins_original_path(
        (remote_device, remote_sequence),
        (local_device, local_sequence),
    );

    let (loser, loser_device, loser_sequence) = if remote_wins {
        (local, local_device, local_sequence)
    } else {
        (remote, remote_device, remote_sequence)
    };
    let sibling = conflict::sibling_path(path, loser_device, loser_sequence);
    // Before any way out: the next edit here comes after both versions, on
    // this device too when its limit leaves the copy out.
    store.note_set_aside(path, loser)?;

    // Idempotence. Hosts re-serve segments freely — there is no acknowledgement
    // protocol telling one it can stop — so applying the same conflicting
    // operation twice must be a no-op. Without this check a resolved conflict
    // is re-resolved on every sync round, and a settle loop that stops when
    // nothing changes would never stop.
    // The copy may also have been edited or deleted here since: an edit or a
    // delete that saw the losing version settles it, and the replay must not
    // put the old version back over it.
    let aside = store.version_at(&sibling)?;
    let settled = sibling_settled(store, &sibling, &loser.version)?;
    let copy_settled = settled.is_some();
    if !remote_wins && let Some(outcome) = settled {
        return Ok(outcome);
    }
    // Over this device's limit: made here, the copy would be let go of and
    // made again at every round. Ours moving aside is already here, and goes
    // the way any file over the limit does.
    if !remote_wins && source.leaves_out(&sibling) {
        return Ok(Applied::LeftOut);
    }

    // Both versions are about to exist, so the incoming one is charged whole
    // (nothing is replaced) and needs its chunks. After the idempotence check:
    // a conflict resolved earlier costs nothing more and must not read as a
    // disk with no room.
    if let Some(room) = store.pull_room(path, remote.size, false)? {
        return Ok(Applied::NoRoom {
            incoming: remote.size,
            room,
        });
    }
    let missing = fetch_missing(store, owner, &remote.chunks, source)?;
    if missing > 0 {
        return Ok(Applied::Deferred { missing });
    }

    let here = &local.version;
    let conflicted = Applied::Conflicted {
        sibling: sibling.clone(),
        remote_kept_original: remote_wins,
    };
    if remote_wins {
        // The incoming version takes the original path; ours moves aside,
        // unless the copy here already went past it. Aside first: stopped in
        // between, the replay finds the conflict again and finishes it, where
        // the other order had it find nothing to do and ours was gone.
        if copy_settled {
            return adopt(store, &[(path, here, remote)], Applied::Adopted);
        }
        adopt(
            store,
            &[(&sibling, &aside, local), (path, here, remote)],
            conflicted,
        )
    } else {
        // We keep the original path; the incoming version moves aside.
        adopt(store, &[(&sibling, &aside, remote)], conflicted)
    }
}

/// Two devices wrote the same content apart: one file, not a conflict. A phone
/// set up again writes every file of its folder a second time under a new
/// device, and each made a copy beside itself (2026-12-13).
///
/// It keeps the winner's entry under a version that has seen both, so neither
/// comes back as news, and a later edit here supersedes both.
fn same_content(
    store: &Store,
    path: &str,
    remote: &FileEntry,
    local: &FileEntry,
    owner: UserId,
    source: &dyn ChunkSource,
) -> Result<Applied> {
    // Cut otherwise, the same content has other chunks.
    let remote_wins = conflict::wins_original_path(remote.authorship(), local.authorship())
        && fetch_missing(store, owner, &remote.chunks, source)? == 0;
    let mut kept = if remote_wins { remote } else { local }.clone();
    kept.version.merge(&remote.version);
    kept.version.merge(&local.version);
    adopt(
        store,
        &[(path, &local.version, &kept)],
        Applied::AlreadyKnown,
    )
}

/// Whether the conflict copy at `sibling` already holds the losing version,
/// or something that saw it: a later edit, or a delete.
fn sibling_settled(store: &Store, sibling: &str, loser: &VersionVector) -> Result<Option<Applied>> {
    let seen = match store.stat(sibling)? {
        Some(existing) => existing.version.compare(loser),
        None => match store.tombstone(sibling)? {
            Some(tombstone) => tombstone.version.compare(loser),
            None => return Ok(None),
        },
    };
    Ok(match seen {
        CausalOrder::Equal => Some(Applied::AlreadyKnown),
        CausalOrder::After => Some(Applied::Superseded),
        CausalOrder::Before | CausalOrder::Concurrent => None,
    })
}

fn apply_remove(
    store: &Store,
    path: &str,
    entry: &LogEntry,
    version: &VersionVector,
    device: DeviceId,
) -> Result<Applied> {
    let mut tombstone = Tombstone {
        version: version.clone(),
        removed_unix: entry.recorded_unix,
        author: device,
    };
    let mut seen = VersionVector::new();
    if let Some(local) = store.stat(path)? {
        match local.version.compare(version) {
            // We hold a version the delete never saw. The edit wins.
            CausalOrder::Concurrent | CausalOrder::After => {
                return Ok(Applied::DeleteLostToEdit);
            }
            CausalOrder::Before | CausalOrder::Equal => {}
        }
        seen = local.version;
    } else if let Some(existing) = store.tombstone(path)? {
        match existing.version.compare(version) {
            CausalOrder::Equal => return Ok(Applied::AlreadyKnown),
            CausalOrder::After => return Ok(Applied::Superseded),
            CausalOrder::Before => {}
            // Two machines deleted the same file apart. Replacing one trace
            // with the other, a third machine swapped between them for ever
            // and the account never settled. Both deletes are kept as one: the
            // union of what they saw, so any later copy of either is older,
            // dated and signed by the same rule on every machine.
            CausalOrder::Concurrent => {
                tombstone.version.merge(&existing.version);
                (tombstone.removed_unix, tombstone.author) =
                    (existing.removed_unix, existing.author).max((entry.recorded_unix, device));
            }
        }
        seen = existing.version;
    }

    Ok(if store.adopt_tombstone(path, &seen, &tombstone)? {
        Applied::Adopted
    } else {
        Applied::Deferred { missing: 0 }
    })
}

/// Fetch any of `chunks` this store does not already hold.
///
/// Returns how many are still missing afterwards.
fn fetch_missing(
    store: &Store,
    owner: UserId,
    chunks: &[ChunkId],
    source: &dyn ChunkSource,
) -> Result<usize> {
    let mut once = std::collections::BTreeSet::new();
    let wanted: Vec<ChunkId> = chunks
        .iter()
        .filter(|address| !store.has_chunk(address) && once.insert(**address))
        .copied()
        .collect();
    let mut missing = 0;
    source.fetch_each(owner, &wanted, &mut |address, sealed| {
        match sealed {
            // Bytes that do not open under their address were never the
            // chunk. Counting them as fetched adopted the file with a hole in
            // it, reported the round finished, and let the session move its
            // markers past the segment -- so nothing would ask again.
            Some(sealed) if store.accept_chunk(address, &sealed)? => {}
            Some(_) | None => missing += 1,
        }
        Ok(())
    })?;

    Ok(missing)
}

/// Every path both stores agree on, for convergence checking.
///
/// Two devices have converged when this returns no differences.
pub fn diff(left: &Store, right: &Store) -> Result<Vec<Divergence>> {
    let mut differences = Vec::new();

    let left_files: std::collections::BTreeMap<String, FileEntry> =
        left.entries()?.into_iter().collect();
    let right_files: std::collections::BTreeMap<String, FileEntry> =
        right.entries()?.into_iter().collect();

    for (path, entry) in &left_files {
        match right_files.get(path) {
            None => differences.push(Divergence::OnlyOnLeft { path: path.clone() }),
            Some(other) if other.content_hash != entry.content_hash => {
                differences.push(Divergence::ContentDiffers { path: path.clone() });
            }
            Some(_) => {}
        }
    }

    for path in right_files.keys() {
        if !left_files.contains_key(path) {
            differences.push(Divergence::OnlyOnRight { path: path.clone() });
        }
    }

    Ok(differences)
}

/// One way in which two stores disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Divergence {
    OnlyOnLeft { path: String },
    OnlyOnRight { path: String },
    ContentDiffers { path: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_counts_every_outcome_kind() {
        let mut report = SyncReport::default();
        for applied in [
            Applied::Adopted,
            Applied::AlreadyKnown,
            Applied::Superseded,
            Applied::Conflicted {
                sibling: "x".to_owned(),
                remote_kept_original: true,
            },
            Applied::DeleteLostToEdit,
            Applied::Deferred { missing: 2 },
            Applied::NoRoom {
                incoming: 10,
                room: 3,
            },
        ] {
            report.record(&applied);
        }

        assert_eq!(report.adopted, 1);
        assert_eq!(report.already_known, 1);
        assert_eq!(report.superseded, 1);
        assert_eq!(report.conflicted, 1);
        assert_eq!(report.deletes_lost, 1);
        assert_eq!(report.deferred, 2, "a file with no room is deferred too");
        assert_eq!(report.no_room, 1);
        assert!(report.needs_another_round());
        assert!(report.changed_anything());
    }

    #[test]
    fn a_quiet_round_reports_no_work_and_no_retry() {
        let mut report = SyncReport::default();
        report.record(&Applied::AlreadyKnown);

        assert!(!report.needs_another_round());
        assert!(
            !report.changed_anything(),
            "a round that only recognised things it already knew reported \
             progress; a sync loop would never settle"
        );
    }

    /// Sabotage: name every refused device -- a host minting one key per
    /// forgery then sets how long the owner's sync line is; sum the refused
    /// counts in `absorb` -- one stranger refused by two reports is said as
    /// two devices.
    #[test]
    fn a_report_names_the_first_refused_devices_and_counts_them_all() {
        let refused: BTreeSet<DeviceId> = (1..=5u8)
            .map(|seed| DeviceId::from_bytes([seed; 32]))
            .collect();
        let mut report = SyncReport::default();
        report.note_refused(&refused);

        assert_eq!(report.refused_chains, 5, "a refused chain went uncounted");
        assert_eq!(
            report.refused_devices,
            refused
                .iter()
                .copied()
                .take(REFUSED_DEVICES_NAMED)
                .collect::<Vec<_>>(),
            "the report did not name exactly the first refused devices"
        );

        // Summing reports leaves the refused set to `note_refused`.
        let mut total = SyncReport::default();
        let mut one = SyncReport::default();
        one.note_refused(&refused.iter().copied().take(1).collect());
        total.absorb(&one);
        total.absorb(&one);
        assert_eq!(
            (total.refused_chains, total.refused_devices.len()),
            (0, 0),
            "absorb summed the refused chains: one stranger refused by two reports is \
             said as two devices on the sync line"
        );
    }
}
