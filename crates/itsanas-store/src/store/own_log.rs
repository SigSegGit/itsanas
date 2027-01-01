//! This device's own log, longer elsewhere than here: its disk was put back to
//! an older image, or a virtual machine to a snapshot. What it wrote since is
//! on the machines it had sent it to, signed by its own key.
//!
//! Nothing here can tell such a disk from any other, and one segment sealed
//! before the rest of the log is back forks it for good. So a run that knows of
//! other machines seals nothing until its log was compared with one of them
//! ([`Store::hold_log`]). What is written meanwhile is in the index, as durable
//! as any segment, and is numbered after what comes back.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, MutexGuard},
    time::Instant,
};

use itsanas_crypto::{DeviceId, ObjectId};

use super::Store;
use crate::{
    conflict,
    error::{Result, StoreError},
    index::{Index, Renumbered, now_unix},
    oplog::{FileEntry, LogEntry, Operation, SegmentBody, SegmentEnvelope, validate_chain},
    traces::CLOCK_FLOOR,
    version::{CausalOrder, VersionVector},
};

/// How long what is written waits for a machine that holds this log, once one
/// that has none of it was met.
const FOR_A_HOLDER: u64 = 60 * 60;

/// How long it waits for each machine that may hold more of it, on a disk that
/// was put back.
const FOR_ALL_HOLDERS: u64 = 3 * 24 * 60 * 60;

/// How long a machine that meets nobody seals nothing and keeps the deletions
/// that are due, over all its runs. One put back to an older image that comes
/// back on line meanwhile has its own log again.
const ALONE: u64 = 24 * 60 * 60;

/// The versions of each path, none of which another has seen.
type Latest = BTreeMap<String, Vec<FileEntry>>;

/// What this run knows of its own log ([`Store::hold_log`]).
#[derive(Debug, Default)]
pub(super) struct OwnLog {
    /// Since when this run seals nothing, until the log was compared, and how
    /// many seconds the runs before it had not.
    held: Option<(Instant, u64)>,
    /// When that began, as the index has it: it stays there until the log was
    /// compared, so that a machine that meets nobody is not held anew at each
    /// start.
    alone_since: Option<u64>,
    /// When this disk was seen to have been put back, as the index has it.
    put_back: Option<u64>,
    /// Those that named an end unknown here, as the index has them: each holds
    /// the log once, until what it named is shown.
    doubted: BTreeSet<DeviceId>,
    /// Whether another machine was met at all.
    met: bool,
    /// Those that hold this log, and no more of it than is here.
    compared: BTreeSet<DeviceId>,
    /// Those that had none of it when this run met them.
    without: BTreeSet<DeviceId>,
    /// The files of the part still to be applied, and the length of the chain
    /// they were read from.
    unread: Option<(u64, Arc<Latest>)>,
}

impl OwnLog {
    pub(super) fn read(index: &Index) -> Result<Self> {
        Ok(Self {
            put_back: index.put_back_at()?,
            alone_since: index.alone_since()?,
            doubted: index.doubted()?,
            ..Self::default()
        })
    }

    /// Whether the log is held, and has not been for [`ALONE`] yet. In this run
    /// by a clock nobody sets.
    fn waits_alone(&self) -> bool {
        self.held
            .is_some_and(|(at, before)| before.saturating_add(at.elapsed().as_secs()) < ALONE)
    }
}

/// The latest versions the operations of `bodies` write, oldest first.
fn latest(bodies: &[SegmentBody]) -> Latest {
    let mut latest = Latest::new();
    for entry in bodies.iter().flat_map(|body| &body.entries) {
        let version = entry.operation.version();
        if let Some(files) = latest.get_mut(entry.operation.path()) {
            files.retain(|file| !version.dominates(&file.version));
        }
        if let Operation::Upsert { path, entry } = &entry.operation {
            latest.entry(path.clone()).or_default().push(entry.clone());
        }
    }
    latest
}

/// `file`, a version of `path`, under the name of its conflict copy.
fn beside(path: &str, file: &FileEntry) -> Operation {
    let (author, sequence) = file.authorship();
    Operation::Upsert {
        path: conflict::sibling_path(path, author, sequence),
        entry: file.clone(),
    }
}

/// Whether `one`, of the log, is what `said` waits to say. Its number and
/// version are others when it waited on a disk put back before.
pub(crate) fn is_said(one: &LogEntry, said: &LogEntry) -> bool {
    one.recorded_unix == said.recorded_unix
        && one.operation.path() == said.operation.path()
        && match (&one.operation, &said.operation) {
            (Operation::Upsert { entry: one, .. }, Operation::Upsert { entry: said, .. }) => {
                conflict::alike(one, said)
            }
            (Operation::Remove { .. }, Operation::Remove { .. }) => true,
            _ => false,
        }
}

/// What of `pending` is not in `bodies`: an image taken while it waited holds
/// what was sealed since, and said again it would come after all of `bodies`.
///
/// And the number up to which `bodies` has just what this disk wrote.
fn unsaid(mut pending: Vec<LogEntry>, bodies: &[SegmentBody]) -> (Vec<LogEntry>, u64) {
    let mut log = bodies.iter().flat_map(|body| &body.entries);
    let mut shared = 0;
    let said = pending.iter().take_while(|said| {
        let one = log.find(|one| is_said(one, said));
        if let Some(one) = one {
            let same = one.sequence == said.sequence;
            shared = if same { one.sequence } else { 0 };
        }
        one.is_some()
    });
    let said = said.count();
    pending.drain(..said);
    (pending, shared)
}

/// `pending`, numbered from `next` on. What it writes to a path was made
/// without the versions `unread` has there, but for those up to `shared`: they
/// are named beside it.
fn renumbered(
    pending: Vec<LogEntry>,
    mine: DeviceId,
    next: u64,
    unread: &Latest,
    shared: u64,
) -> Renumbered {
    let began = pending.first().map_or(0, |entry| entry.sequence);
    let last: BTreeMap<String, u64> = pending
        .iter()
        .map(|entry| (entry.operation.path().to_owned(), entry.sequence))
        .collect();
    let mut out = Renumbered::default();
    let mut next = next..;
    let mut number = || next.next().unwrap_or(u64::MAX);
    for mut said in pending {
        let was = said.operation.version().clone();
        // A version named beside another is not one written here just then, nor
        // is one numbered by its content.
        let written_here = match &said.operation {
            Operation::Upsert { entry, .. } => entry.author == mine,
            Operation::Remove { .. } => true,
        } && was.get(&mine) >= said.sequence;
        if written_here {
            let path = said.operation.path().to_owned();
            // These numbers are of both logs, and say nothing of the other's.
            let mut known = was.without(|device, at| *device == mine && at >= began);
            known.observe(mine, shared);
            let mut is = was.clone();
            if last[&path] == said.sequence {
                for file in unread.get(&path).into_iter().flatten() {
                    if known.dominates(&file.version) {
                        continue;
                    }
                    let same = matches!(
                        &said.operation,
                        Operation::Upsert { entry, .. } if conflict::alike(entry, file)
                    );
                    if !same {
                        out.pending.push(LogEntry {
                            sequence: number(),
                            recorded_unix: said.recorded_unix,
                            operation: beside(&path, file),
                        });
                    }
                    is.merge(&file.version);
                }
            }
            said.sequence = number();
            is.observe(mine, said.sequence);
            match &mut said.operation {
                Operation::Upsert { entry, .. } => entry.version = is.clone(),
                Operation::Remove { version, .. } => *version = is.clone(),
            }
            out.moved.push((path, was, is));
        } else {
            said.sequence = number();
        }
        out.pending.push(said);
    }
    out
}

impl Store {
    fn own_log(&self) -> Result<MutexGuard<'_, OwnLog>> {
        self.own_log.lock().map_err(|_| {
            StoreError::Corrupt("what is known of the log was poisoned by a panic".to_owned())
        })
    }

    /// Have this run seal nothing before its log was compared with a machine
    /// that holds it. What is written waits in the index, over a restart too.
    ///
    /// It waits a day where nobody is met, counted from the first run that held
    /// it since it was last compared; an hour once a machine was met and none of
    /// those that hold the log; and on a disk seen to have been put back, for
    /// each machine that may hold more, at most three days.
    pub fn hold_log(&self) {
        let Ok(mut own) = self.own_log() else {
            return;
        };
        if own.held.is_some() {
            return;
        }
        let now = now_unix();
        // A date to come, or from before the clock was set, tells nothing.
        let told = |since: &u64| *since <= now && (*since >= CLOCK_FLOOR || now < CLOCK_FLOOR);
        let since = own.alone_since.filter(told).unwrap_or(now);
        if own.alone_since != Some(since) {
            // Not written, it is counted from the next start.
            let _ = self.index.note_alone(Some(since));
            own.alone_since = Some(since);
        }
        own.held = Some((Instant::now(), now - since)).filter(|(_, before)| *before < ALONE);
    }

    /// The log goes on. Held for a day again at the next start, unless it is for
    /// having met nobody.
    fn let_log_go(&self) -> Result<()> {
        let since = {
            let mut own = self.own_log()?;
            own.held = None;
            own.alone_since.take()
        };
        since.map_or(Ok(()), |_| self.index.note_alone(None))
    }

    /// Whether this disk was put back and not all who may hold more of its log
    /// were heard.
    fn is_put_back(&self) -> Result<bool> {
        let Some(at) = self.own_log()?.put_back else {
            return Ok(false);
        };
        let now = now_unix();
        if at <= now {
            return Ok(now - at < FOR_ALL_HOLDERS);
        }
        // Found with a clock that was ahead: waited for from now on, or nothing
        // written here would leave before that date.
        self.index.note_put_back(Some(now))?;
        self.own_log()?.put_back = Some(now);
        Ok(true)
    }

    fn note_put_back(&self, now: Option<u64>) -> Result<()> {
        if self.is_put_back()? == now.is_some() {
            return Ok(());
        }
        self.index.note_put_back(now)?;
        self.own_log()?.put_back = now;
        Ok(())
    }

    /// Whether what is written here waits before it is sealed
    /// ([`Self::hold_log`]).
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn log_waits(&self) -> Result<bool> {
        let held = {
            let own = self.own_log()?;
            own.held.is_some() && (own.met || own.waits_alone())
        };
        Ok(held || self.is_put_back()?)
    }

    /// Whether `pending` is not to be sealed now.
    pub(super) fn must_wait(&self, pending: &[LogEntry]) -> Result<bool> {
        let mine = self.device_id();
        let (held, met, waits_alone) = {
            let own = self.own_log()?;
            (own.held.is_some(), own.met, own.waits_alone())
        };
        if self.is_put_back()? {
            return Ok(true);
        }
        // A version that counts further than this log says it is short too, but
        // for one that was already waited for.
        let counted = self.index.counted()?;
        let ahead = |(entry, after): (&LogEntry, u64)| {
            let known = entry.sequence.max(counted.saturating_add(after));
            entry.operation.version().get(&mine) > known
        };
        let short = self.own_log_short()?.is_some() || pending.iter().zip(1..).any(ahead);
        if !held && !short {
            return Ok(false);
        }
        if !met {
            if short || waits_alone {
                return Ok(true);
            }
            self.own_log()?.held = None;
            return Ok(false);
        }
        let since = pending.first().map_or(0, |entry| entry.recorded_unix);
        let limit = if short { FOR_ALL_HOLDERS } else { FOR_A_HOLDER };
        if now_unix().saturating_sub(since) < limit {
            return Ok(true);
        }
        // Nobody has the rest: the log goes on from here.
        if short {
            self.index.forget_known_head(&mine)?;
        }
        self.let_log_go()?;
        Ok(false)
    }

    /// Remember how far `sealed`, entries of this device's log, count this
    /// device, when that is further than the log itself.
    pub(super) fn note_counted(&self, sealed: &[LogEntry]) -> Result<()> {
        let mine = self.device_id();
        let counts = sealed
            .iter()
            .map(|entry| entry.operation.version().get(&mine));
        let most = counts.max().unwrap_or(0);
        let log = sealed.last().map_or(0, |entry| entry.sequence);
        if most > log && most > self.index.counted()? {
            self.index.note_counted(most)?;
        }
        Ok(())
    }

    /// `peer` was asked for this device's log. It has some of it, and no more
    /// than is here; or, when not `holds`, none.
    ///
    /// # Errors
    ///
    /// If the index cannot be read or written.
    pub fn note_log_compared(&self, peer: DeviceId, holds: bool) -> Result<()> {
        let put_back = self.is_put_back()?;
        let others = if put_back || self.own_log()?.held.is_some() {
            self.index.may_hold_the_log(&self.device_id())?
        } else {
            BTreeSet::new()
        };
        let mut own = self.own_log()?;
        own.met = true;
        // One that had none has since what this run gave it.
        if holds && !own.without.contains(&peer) {
            own.compared.insert(peer);
        } else {
            own.without.insert(peer);
        }
        let heard = |one: &DeviceId| own.compared.contains(one) || own.without.contains(one);
        if (own.compared.is_empty() || put_back) && !others.iter().all(heard) {
            return Ok(());
        }
        drop(own);
        self.let_log_go()?;
        self.note_put_back(None)
    }

    /// A machine of this account asked where this device's log ends or, when it
    /// said where its own copy does, for what comes `after`; `follows` says
    /// whether some does. The one way a machine that reaches nobody itself
    /// compares its log.
    ///
    /// # Errors
    ///
    /// If the index cannot be read or written.
    pub fn note_log_asked(
        &self,
        peer: DeviceId,
        after: Option<&ObjectId>,
        follows: bool,
    ) -> Result<()> {
        self.own_log()?.met = true;
        let Some(after) = after.filter(|_| peer != self.device_id()) else {
            return Ok(());
        };
        if !self.is_member(&peer)? {
            return Ok(());
        }
        if follows || self.head_segment()? == Some(*after) {
            return self.note_log_compared(peer, true);
        }
        if self.sealed_again(after)? {
            return Ok(());
        }
        // Anybody can name an id: a machine taken over held this one's log for
        // as long as it asked. The first time it may be true, and whoever can
        // show that end may be off.
        if self.is_put_back()? {
            return Ok(());
        }
        let doubted = {
            let mut own = self.own_log()?;
            if !own.doubted.insert(peer) {
                return Ok(());
            }
            own.doubted.clone()
        };
        self.index.note_doubted(&doubted)?;
        self.note_put_back(Some(now_unix()))
    }

    /// Whether what is due may be deleted for good: not on a disk that may have
    /// been put back, whose trash is an old one.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn may_empty_trash(&self) -> Result<bool> {
        let held = self.own_log()?.waits_alone();
        Ok(!held && !self.is_put_back()? && self.own_log_short()?.is_none())
    }

    /// Take `rest`, what another machine holds of this device's log past its
    /// end here: whether it was. What it says of files is applied by the next
    /// replay ([`Self::own_log_unread`]).
    ///
    /// What was written here and is not sealed yet bears numbers `rest` has
    /// already given: it is numbered after it, unless `rest` has it already. A newer version of the same file
    /// that `rest` has is named beside, as one of two edits made apart.
    ///
    /// Refused, with nothing done, when it does not follow what is here or does
    /// not open.
    ///
    /// # Errors
    ///
    /// When another disk writes under this identity, or the index cannot be
    /// read or written.
    pub fn take_own_log(&self, rest: &[SegmentEnvelope]) -> Result<bool> {
        let _guard = self.turn()?;
        let last = self.index.last_segment()?;
        let from = last.as_ref().map(|last| last.segment_id);
        let mine = self.device_id();
        let ours = |one: &SegmentEnvelope| one.device == mine && one.owner == self.owner();
        let whole: Vec<SegmentEnvelope> = last.into_iter().chain(rest.iter().cloned()).collect();
        let Some(end) = rest.last().map(|last| last.last_sequence) else {
            return Ok(false);
        };
        if rest[0].previous != from || validate_chain(&whole).is_err() || !rest.iter().all(ours) {
            return Ok(false);
        }
        let Ok(bodies) = rest
            .iter()
            .map(|one| self.open_segment(one))
            .collect::<Result<Vec<_>>>()
        else {
            return Ok(false);
        };
        let (pending, shared) = unsaid(self.index.pending_entries()?, &bodies);
        let next = end.saturating_add(1);
        let renumbered = renumbered(pending, mine, next, &latest(&bodies), shared);
        let now = now_unix();
        let taken = self.index.take_own_segments(rest, &renumbered, now)?;
        if taken {
            for body in &bodies {
                self.note_counted(&body.entries)?;
            }
            let mut own = self.own_log()?;
            own.put_back = Some(now);
            // It was true: whoever said it is heard again another time.
            own.doubted.clear();
            drop(own);
            self.index.note_doubted(&BTreeSet::new())?;
        }
        Ok(taken)
    }

    /// Whether what [`Self::take_own_log`] took is still to be applied: a
    /// replay leaves this device's own log out, which its index is ahead of.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn own_log_unread(&self) -> Result<bool> {
        Ok(self.index.own_log_unread()?.is_some())
    }

    /// A replay with the first `length` segments of this device's own log in it
    /// finished everything. A conflict copy that is in none yet is still to
    /// come.
    ///
    /// # Errors
    ///
    /// If the index cannot be read or written.
    pub fn note_own_log_read(&self, length: usize) -> Result<()> {
        if !self.own_log_unread()? {
            return Ok(());
        }
        let _guard = self.writing()?;
        let pending = self.index.pending_entries()?;
        let copy = |entry: &LogEntry| conflict::is_sibling(entry.operation.path());
        if !pending.iter().any(copy) {
            self.index.note_own_log_read(length as u64)?;
        }
        Ok(())
    }

    /// `seen`, and the versions of `path` in the part of this device's own log
    /// that is still to be applied: what is written next would come after them
    /// too, by its number, and replace them everywhere unseen. Each is put in
    /// the log beside first, but for one of the same `content`.
    ///
    /// The caller holds the store's turn.
    pub(super) fn beside_unread(
        &self,
        path: &str,
        mut seen: VersionVector,
        content: Option<([u8; 32], u64)>,
    ) -> Result<VersionVector> {
        let Some(from) = self.index.own_log_unread()? else {
            return Ok(seen);
        };
        let unread = self.unread_files(from)?;
        for file in unread.get(path).into_iter().flatten() {
            if matches!(
                seen.compare(&file.version),
                CausalOrder::Equal | CausalOrder::After
            ) {
                continue;
            }
            if content != Some((file.content_hash, file.size)) {
                self.announce(self.index.next_sequence()?, now_unix(), beside(path, file))?;
            }
            seen.merge(&file.version);
        }
        Ok(seen)
    }

    /// The paths of what waits to be sealed: no other machine can list these
    /// files as they are here, whoever holds their contents.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn unsealed_paths(&self) -> Result<BTreeSet<String>> {
        let pending = self.index.pending_entries()?.into_iter();
        Ok(pending
            .map(|entry| entry.operation.path().to_owned())
            .collect())
    }

    /// How many files here no other machine can list as they are
    /// ([`Self::unsealed_paths`]).
    pub(super) fn files_waiting(&self) -> Result<usize> {
        let mut waiting = 0;
        for path in self.unsealed_paths()? {
            waiting += usize::from(self.index.get_file(&path)?.is_some());
        }
        Ok(waiting)
    }

    /// The files of the segments from `position` on, read once.
    fn unread_files(&self, position: u64) -> Result<Arc<Latest>> {
        let length = self.chain_length()?;
        if let Some((read, files)) = &self.own_log()?.unread
            && *read == length
        {
            return Ok(Arc::clone(files));
        }
        let segments = self.index.segments_from(position)?;
        let bodies: Vec<_> = segments
            .iter()
            .map(|one| self.open_segment(one))
            .collect::<Result<_>>()?;
        let files = Arc::new(latest(&bodies));
        self.own_log()?.unread = Some((length, Arc::clone(&files)));
        Ok(files)
    }

    /// How many segments this device signed, when that is more than it has:
    /// what is here, and what a presence of its own said.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn own_log_short(&self) -> Result<Option<(u64, u64)>> {
        let mine = self.device_id();
        let mut said = self.index.known_heads()?.into_iter();
        let said = said
            .find(|(device, _)| *device == mine)
            .map_or(0, |(_, length)| length);
        let have = self.chain_length()?;
        Ok((have < said).then_some((have, said)))
    }
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    use super::*;

    /// What is written waits for a machine that may never come back, and is
    /// sealed in the end: after an hour once another was met, after three days
    /// where this machine is known to have signed more. Until one is met it is
    /// not its age that counts. Sabotage: wait for ever.
    #[test]
    fn red_team_what_waits_for_a_machine_that_is_gone_is_sealed_in_the_end() {
        let dir = tempfile::tempdir().expect("tempdir");
        let user = UserKeys::derive(&MasterSecret::from_bytes([7; 32]));
        let device = DeviceKeys::from_seed(&SecretBytes::new([8; 32]));
        let store = Store::open(dir.path(), user, device).expect("store");
        let other = |seed| DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
        store.admit_member(&other(9), false).expect("a member");
        store.hold_log();
        store.write_file("a.txt", b"a").expect("write");
        let waits = |hours: u64| {
            let mut pending = store.index.pending_entries().expect("pending");
            pending[0].recorded_unix -= hours * 60 * 60;
            store.must_wait(&pending).expect("read")
        };
        assert!(waits(1000), "sealed with nobody met");
        store.note_log_compared(other(10), false).expect("met");
        assert!(waits(0), "sealed without the one that may hold the log");
        assert!(!waits(2), "waits for a machine that is gone");
        assert!(!store.log_waits().expect("read"));

        store.note_known_head(&store.device_id(), 9).expect("note");
        assert!(waits(70), "sealed on a log known to be short");
        assert!(!waits(73), "waits for a log nobody has");
        assert!(store.flush_segment().expect("flush").is_some());
    }

    /// THE LOSS: a machine of the account, stolen, writes a version that counts
    /// this one far ahead, and every edit of that file from here is the equal of
    /// it: each machine takes it for one it has, for good. Nor does it hold the
    /// log back more than once. Sabotage: `advanced` that takes the number alone;
    /// or `must_wait` without `counted`.
    #[test]
    fn red_team_a_version_that_counts_this_machine_ahead_ends_no_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let user = UserKeys::derive(&MasterSecret::from_bytes([7; 32]));
        let device = DeviceKeys::from_seed(&SecretBytes::new([8; 32]));
        let store = Store::open(dir.path(), user, device).expect("store");
        let mine = store.device_id();
        let first = store.write_file("a.txt", b"a").expect("write");
        let mut planted = VersionVector::new();
        planted.observe(mine, 1 << 40);
        let planted = store.place("a.txt", &first, true, Some(&planted));
        let planted = planted.expect("planted").version;
        let next = store.write_file("a.txt", b"b").expect("write").version;
        assert!(next.dominates(&planted) && next != planted, "{next:?}");
        store.note_log_compared(mine, false).expect("met");
        let waits = |hours: u64| {
            let mut pending = store.index.pending_entries().expect("pending");
            pending[0].recorded_unix -= hours * 60 * 60;
            store.must_wait(&pending).expect("read")
        };
        assert!(waits(1), "a disk put back is not seen");
        assert!(!waits(73));
        let pending = store.index.pending_entries().expect("pending");
        store.note_counted(&pending).expect("noted");
        store.write_file("a.txt", b"c").expect("write");
        assert!(!waits(0), "one planted number holds every edit");
        store.flush_segment().expect("flush").expect("sealed");

        // One nothing can come after is not read.
        let mut last = VersionVector::new();
        last.observe(mine, u64::MAX - 1);
        store.place("b.txt", &first, true, Some(&last)).expect("b");
        let pending = store.index.pending_entries().expect("pending");
        store.note_counted(&pending).expect("noted");
        let sealed = store.flush_segment().expect("flush").expect("sealed");
        let read = store.open_segment(&sealed).expect("open");
        assert!(read.entries.is_empty(), "{read:?}");
    }

    /// A store of `account`, that has met other machines, opened again.
    fn held(dir: &std::path::Path) -> Store {
        let user = UserKeys::derive(&MasterSecret::from_bytes([7; 32]));
        let device = DeviceKeys::from_seed(&SecretBytes::new([8; 32]));
        let store = Store::open(dir, user, device).expect("store");
        store.hold_log();
        store
    }

    /// The one computer left of an account meets nobody and is switched off every
    /// night: what it writes is sealed, and its trash emptied, from a day after
    /// the first start on, and at every start after that. Compared since, the log
    /// is held for a day again; and a disk seen to have been put back waits
    /// longer. Sabotages: hold again at each start; or keep the date once the log
    /// was compared.
    #[test]
    fn red_team_a_machine_that_meets_nobody_goes_on_after_a_day() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ago = |hours: u64| Some(now_unix() - hours * 60 * 60);
        let other = DeviceKeys::from_seed(&SecretBytes::new([9; 32])).device_id();
        let seals = |store: &Store| store.flush_segment().expect("flush").is_some();
        let empties = |store: &Store| store.may_empty_trash().expect("read");

        let store = held(dir.path());
        store.write_file("a.txt", b"a").expect("write");
        assert!(!seals(&store) && !empties(&store));
        store.index.note_alone(ago(23)).expect("note");
        drop(store);
        let store = held(dir.path());
        assert!(!seals(&store) && !empties(&store), "before the day is over");
        store.index.note_alone(ago(25)).expect("note");
        drop(store);
        for name in ["b.txt", "c.txt"] {
            let store = held(dir.path());
            store.write_file(name, b"b").expect("write");
            assert!(empties(&store), "a trash that is never emptied");
            assert!(!store.log_waits().expect("read"));
            assert!(seals(&store), "{name} waits at every start");
        }

        let store = held(dir.path());
        store.note_log_compared(other, true).expect("met");
        drop(store);
        let store = held(dir.path());
        store.write_file("d.txt", b"d").expect("write");
        assert!(!seals(&store) && !empties(&store), "not held any more");
        store.index.note_alone(ago(25)).expect("note");
        store.index.note_put_back(ago(25)).expect("note");
        drop(store);
        let store = held(dir.path());
        assert!(!seals(&store) && !empties(&store), "on a disk put back");
    }

    /// A clock that was not set yet, or was far ahead, when the log began to wait
    /// says nothing of how long it did. Sabotage: go by the date as it is.
    #[test]
    fn red_team_a_wait_dated_by_a_clock_that_was_wrong_begins_again() {
        for wrong in [1_000, now_unix() + 1_000_000] {
            let dir = tempfile::tempdir().expect("tempdir");
            let store = held(dir.path());
            store.index.note_alone(Some(wrong)).expect("note");
            drop(store);
            let store = held(dir.path());
            store.write_file("a.txt", b"a").expect("write");
            assert!(store.flush_segment().expect("flush").is_none(), "{wrong}");
            let since = store.index.alone_since().expect("read").expect("a date");
            assert!(now_unix().abs_diff(since) < 60, "dated {since}");
        }
    }

    /// A disk put back is told an end it does not know by a phone, which cannot
    /// show it, and the one that can is off: it waits the three days. THE ATTACK:
    /// a machine of the account names one nobody has, over and over, so that
    /// this one never sends what it writes: once. Sabotages: wait an hour;
    /// forget who named one.
    #[test]
    fn red_team_an_end_only_named_holds_the_log_for_days_and_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let other = DeviceKeys::from_seed(&SecretBytes::new([9; 32])).device_id();
        let asked = |store: &Store, byte| {
            let unknown = ObjectId::from_bytes([byte; 32]);
            store
                .note_log_asked(other, Some(&unknown), false)
                .expect("asked");
        };
        let store = held(dir.path());
        store.admit_member(&other, false).expect("a member");
        store.note_log_compared(other, true).expect("met");
        assert!(!store.log_waits().expect("read"));
        asked(&store, 1);
        let at = store.index.put_back_at().expect("read").expect("a date");
        assert!(now_unix().abs_diff(at) < 60, "dated {at}");
        let ended = |hours: u64| {
            let at = now_unix() - hours * 3600;
            store.index.note_put_back(Some(at)).expect("note");
            store.own_log().expect("own").put_back = Some(at);
            !store.is_put_back().expect("read")
        };
        assert!(!ended(60), "the one that can show it was off two days");
        assert!(ended(73));
        drop(store);

        let store = held(dir.path());
        store.note_log_compared(other, true).expect("met");
        asked(&store, 2);
        assert!(!store.log_waits().expect("read"), "held again on a word");
    }

    /// A machine withdrawn from the account, lost or with its keys replaced, once
    /// held pieces of the files. The others are all heard on a disk that was put
    /// back: it is not waited for. Sabotage: wait for all who hold something.
    #[test]
    fn red_team_a_withdrawn_machine_is_not_waited_for_on_a_disk_put_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = held(dir.path());
        let other = |seed| DeviceKeys::from_seed(&SecretBytes::new([seed; 32])).device_id();
        let (nas, lost) = (other(9), other(10));
        store.admit_member(&nas, false).expect("a member");
        store.admit_member(&lost, false).expect("a member");
        let entry = store.write_file("a.txt", b"a").expect("write");
        for holder in [nas, lost] {
            store
                .record_stored_at(&entry.chunks, &holder, now_unix())
                .expect("record");
        }
        store.note_put_back(Some(now_unix())).expect("note");
        store.note_log_compared(nas, true).expect("met");
        assert!(store.log_waits().expect("read"), "the other is a member");

        store.admit_member(&lost, true).expect("withdrawn");
        assert!(store.is_revoked(&lost).expect("read"));
        store.note_log_compared(nas, true).expect("met");
        assert!(!store.log_waits().expect("read"));
        assert!(store.flush_segment().expect("flush").is_some());
    }
}
