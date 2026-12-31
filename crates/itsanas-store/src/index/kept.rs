//! What a walk of the whole index found, kept until something it read moves.
//!
//! A daemon asks the same questions for each machine it meets, and again for
//! each snapshot: how many copies there are, what is closest to being lost,
//! whether a machine lacks anything. Each answer read every row: on an account
//! of 34 000 chunks, ten gigabytes a round with nothing changed (2026-12-22).
//!
//! Counters move with the writes that matter; what depends on the clock or on
//! one machine's standing is part of what an answer is kept under. A kept
//! answer is therefore the one a walk would give now. The exception is written
//! down: a machine is asked again about records due a refresh up to
//! [`TOGETHER`] late. What releases or deletes a copy reads none of this: it
//! asks [`Index::holder_evidence`], from the tables, each time.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use itsanas_crypto::{ChunkId, DeviceId};

use super::Index;
use crate::{
    error::Result,
    holders::{self, AtRisk, Coverage},
    summary::{BUCKETS, Digest, bucket_of},
};

/// How many of the chunks closest to being lost are kept: more than a machine
/// is told of in one answer.
pub const AT_RISK_KEPT: usize = 64;

/// Machines whose last walk is remembered; past it, the memory starts again.
const PEERS_KEPT: usize = 256;

/// How long a record due a refresh may wait for others: a library sent over
/// hours has records that come due at each round for hours, and each would
/// have its bucket walked again. An hour of the three days and a half
/// ([`holders::REFRESH_AFTER`]) a record already goes unasked.
const TOGETHER: u64 = 60 * 60;

/// Where the writes to two tables stand: read before a walk, and the same
/// after it, they say nothing it read has changed.
type Moved = (u64, u64);

/// The chunks closest to being lost, and how many there are in all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Risks {
    /// At most [`AT_RISK_KEPT`], worst first.
    pub worst: Vec<AtRisk>,
    pub count: usize,
}

/// What an answer about copies depends on besides the ledger: which machines
/// count, at this clock.
type Standing = Vec<(DeviceId, bool)>;

#[derive(Debug)]
struct KeptRisks {
    at: (Moved, Standing, usize),
    /// The oldest record that counted, and the newest too old to.
    counted: u64,
    left_out: Option<u64>,
    risks: Risks,
}

/// One bucket in which the last walk for a machine found nothing to ask it.
#[derive(Clone, Copy, Debug)]
struct InOrder {
    /// The bucket's count of writes ([`Index::bucket_moved`]).
    at: u64,
    /// The oldest record the walk took as fresh.
    oldest: u64,
    /// Looked only at what the machine is recorded as holding: it was full.
    recorded_only: bool,
}

/// What the last sessions with one machine found.
#[derive(Clone, Debug)]
struct Quiet {
    in_order: Vec<Option<InOrder>>,
    /// Every chunk recorded for it is on this disk, at this count of
    /// [`Kept::away`].
    all_here: Option<u64>,
    /// When it last refused a chunk for a reason that does not change soon.
    refused: Option<u64>,
    /// [`Index::first_look`] was asked.
    looked: bool,
}

impl Default for Quiet {
    fn default() -> Self {
        Self {
            in_order: vec![None; BUCKETS],
            all_here: None,
            refused: None,
            looked: false,
        }
    }
}

/// The kept answers and the counters they are kept under.
#[derive(Debug)]
pub(super) struct Kept {
    /// Bumped after every committed write to `CHUNK_REFS`.
    pub(super) refs: AtomicU64,
    /// Bumped after every committed write to `HOLDERS` that changes who holds
    /// what: a record written again while it counts changes nothing here.
    pub(super) ledger: AtomicU64,
    /// Bumped after every committed write to `LOSSES`.
    pub(super) losses: AtomicU64,
    /// Bumped after what may leave a recorded chunk off this disk.
    pub(super) away: AtomicU64,
    /// Per bucket, bumped after a chunk came in or a record went.
    buckets: [AtomicU64; BUCKETS],
    held: Mutex<Option<(Moved, Vec<Digest>)>>,
    referenced: Mutex<Option<(u64, usize)>>,
    coverage: Mutex<Option<(Moved, Standing, Coverage)>>,
    risks: Mutex<Option<KeptRisks>>,
    quiet: Mutex<BTreeMap<DeviceId, Quiet>>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            refs: AtomicU64::new(0),
            ledger: AtomicU64::new(0),
            losses: AtomicU64::new(0),
            away: AtomicU64::new(0),
            buckets: std::array::from_fn(|_| AtomicU64::new(0)),
            held: Mutex::new(None),
            referenced: Mutex::new(None),
            coverage: Mutex::new(None),
            risks: Mutex::new(None),
            quiet: Mutex::new(BTreeMap::new()),
        }
    }
}

impl Kept {
    /// There may be something to ask some machine about `chunks` again.
    pub(super) fn to_ask(&self, chunks: &[ChunkId]) {
        for chunk in chunks {
            self.buckets[usize::from(bucket_of(chunk))].fetch_add(1, Ordering::Release);
        }
    }
}

fn lock<T>(kept: &Mutex<T>) -> MutexGuard<'_, T> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Index {
    /// Where the writes to who holds what stand. Read *before* a walk: what is
    /// committed after it is then in the walk for nothing, or counted after it,
    /// never kept under a count it is not in.
    fn copies_moved(&self) -> Moved {
        (
            self.kept.refs.load(Ordering::Acquire),
            self.kept.ledger.load(Ordering::Acquire),
        )
    }

    /// Every machine with a record here, and whether it counts at `now`.
    fn standing(&self, now: u64) -> Result<Standing> {
        let mut standing: Standing = self
            .held_by_each(now)?
            .into_iter()
            .map(|held| (held.device, held.counted))
            .collect();
        standing.sort_unstable();
        Ok(standing)
    }

    /// How many complete copies of this node's data exist on other machines.
    ///
    /// The minimum holder count over every live chunk, not counting this
    /// machine. See [`Coverage`] for why a minimum rather than an average, and
    /// why this machine does not count.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn coverage(&self, now: u64) -> Result<Coverage> {
        let moved = self.copies_moved();
        let standing = self.standing(now)?;
        if let Some((at, stood, coverage)) = lock(&self.kept.coverage).as_ref()
            && (*at, stood) == (moved, &standing)
        {
            return Ok(*coverage);
        }
        let coverage = self.coverage_read(now)?;
        *lock(&self.kept.coverage) = Some((moved, standing, coverage));
        Ok(coverage)
    }

    /// [`Index::under_replicated`], the worst of them and their number.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn most_at_risk(&self, target: usize, now: u64) -> Result<Risks> {
        let at = (self.copies_moved(), self.standing(now)?, target);
        let live_since = now.saturating_sub(holders::LIVE_FOR);
        if let Some(kept) = lock(&self.kept.risks).as_ref()
            && kept.at == at
            && kept.counted >= live_since
            && kept.left_out.is_none_or(|stamp| stamp < live_since)
        {
            return Ok(kept.risks.clone());
        }
        let (mut worst, counted, left_out) = self.risks_read(target, now)?;
        let count = worst.len();
        worst.truncate(AT_RISK_KEPT);
        worst.shrink_to_fit();
        let risks = Risks { worst, count };
        *lock(&self.kept.risks) = Some(KeptRisks {
            at,
            counted,
            left_out,
            risks: risks.clone(),
        });
        Ok(risks)
    }

    /// The summary of what this node can actually serve of its own account:
    /// the live chunks less the ones known to be missing from disk.
    ///
    /// What a peer of the same account is answered with. Since §8 4c an
    /// agreeing summary re-stamps holder records without a `HaveChunks`, so a
    /// summary that kept counting a chunk the disk lost would keep this node
    /// counted as its copy. [`Self::chunk_summary`] stays the set this node
    /// *wants* held, which is what it compares against others.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn held_summary(&self) -> Result<Vec<Digest>> {
        let at = (
            self.kept.refs.load(Ordering::Acquire),
            self.kept.losses.load(Ordering::Acquire),
        );
        if let Some((kept, digests)) = lock(&self.kept.held).as_ref()
            && *kept == at
        {
            return Ok(digests.clone());
        }
        let digests = self.held_summary_read()?;
        *lock(&self.kept.held) = Some((at, digests.clone()));
        Ok(digests)
    }

    /// How many chunks this device's files use.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn referenced_count(&self) -> Result<usize> {
        let refs = self.kept.refs.load(Ordering::Acquire);
        if let Some((at, count)) = *lock(&self.kept.referenced)
            && at == refs
        {
            return Ok(count);
        }
        let count = self.referenced_read()?;
        *lock(&self.kept.referenced) = Some((refs, count));
        Ok(count)
    }

    /// Where the writes to `bucket` stand, read before it is walked.
    #[must_use]
    pub fn bucket_moved(&self, bucket: u8) -> u64 {
        self.kept.buckets[usize::from(bucket)].load(Ordering::Acquire)
    }

    /// Whether a walk of `bucket` for `device` would find nothing to ask it at
    /// `now`: the last one did not ([`Index::note_in_order`]), no chunk has
    /// come in, no record gone and none grown old since. `recorded_only` for a
    /// machine that is full, asked about nothing but what it is recorded as
    /// holding.
    #[must_use]
    pub fn in_order(&self, device: &DeviceId, bucket: u8, recorded_only: bool, now: u64) -> bool {
        let due = now.saturating_sub(holders::REFRESH_AFTER + TOGETHER);
        let last = lock(&self.kept.quiet)
            .get(device)
            .and_then(|quiet| quiet.in_order[usize::from(bucket)]);
        last.is_some_and(|last| {
            last.at == self.bucket_moved(bucket)
                && (recorded_only || !last.recorded_only)
                && last.oldest >= due
        })
    }

    /// Remember that a walk of `bucket` for `device`, begun when its writes
    /// stood at `at`, found nothing to ask, `oldest` being the oldest record it
    /// took as fresh.
    pub fn note_in_order(
        &self,
        device: &DeviceId,
        bucket: u8,
        at: u64,
        recorded_only: bool,
        oldest: u64,
    ) {
        self.quiet(device, |quiet| {
            quiet.in_order[usize::from(bucket)] = Some(InOrder {
                at,
                oldest,
                recorded_only,
            });
        });
    }

    /// Whether this is the first time it is asked of `device` since the
    /// program started.
    #[must_use]
    pub fn first_look(&self, device: &DeviceId) -> bool {
        let mut first = false;
        self.quiet(device, |quiet| {
            first = !std::mem::replace(&mut quiet.looked, true);
        });
        first
    }

    /// Where the writes that may leave a recorded chunk off this disk stand.
    #[must_use]
    pub fn away_moved(&self) -> u64 {
        self.kept.away.load(Ordering::Acquire)
    }

    /// Whether every chunk recorded for `device` is known to be on this disk.
    #[must_use]
    pub fn all_recorded_are_here(&self, device: &DeviceId) -> bool {
        let known = lock(&self.kept.quiet)
            .get(device)
            .and_then(|quiet| quiet.all_here);
        known == Some(self.away_moved())
    }

    /// Remember that a walk of the records of `device`, begun when those writes
    /// stood at `at`, found every chunk on this disk.
    pub fn note_all_recorded_here(&self, device: &DeviceId, at: u64) {
        self.quiet(device, |quiet| quiet.all_here = Some(at));
    }

    /// Remember that `device` refused a chunk at `now`, for a reason that lasts.
    pub fn note_refused(&self, device: &DeviceId, now: u64) {
        self.quiet(device, |quiet| quiet.refused = Some(now));
    }

    /// When `device` last did ([`Self::note_refused`]), if this process saw it.
    #[must_use]
    pub fn refused_since(&self, device: &DeviceId) -> Option<u64> {
        lock(&self.kept.quiet).get(device).and_then(|q| q.refused)
    }

    fn quiet(&self, device: &DeviceId, note: impl FnOnce(&mut Quiet)) {
        let mut quiet = lock(&self.kept.quiet);
        if quiet.len() >= PEERS_KEPT && !quiet.contains_key(device) {
            quiet.clear();
        }
        note(quiet.entry(*device).or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    /// Each kept answer beside the one the tables give now.
    fn check(index: &Index, now: u64, after: &str) {
        assert_eq!(
            index.coverage(now).expect("kept"),
            index.coverage_read(now).expect("read"),
            "after {after}: the copies counted are the ones from before it"
        );
        let (risks, ..) = index.risks_read(3, now).expect("read");
        let kept = index.most_at_risk(3, now).expect("kept");
        assert_eq!(
            (kept.worst, kept.count),
            (risks.clone(), risks.len()),
            "after {after}: a machine is told of the chunks that were short before it"
        );
        assert_eq!(
            index.held_summary().expect("kept"),
            index.held_summary_read().expect("read"),
            "after {after}: a peer is told this disk holds what it held before it"
        );
        assert_eq!(
            index.referenced_count().expect("kept"),
            index.referenced_chunks().expect("read").len(),
            "after {after}: the chunks counted are the ones from before it"
        );
    }

    /// Walks for device 7 as a push does, and says whether it found anything;
    /// the buckets it found in order are noted.
    fn walk(index: &Index, now: u64) -> bool {
        let since = now.saturating_sub(holders::REFRESH_AFTER);
        let mut asked = false;
        for bucket in 0..=u8::MAX {
            let at = index.bucket_moved(bucket);
            let (mut page, _) = index.live_chunks_page(None, 1_000).expect("page");
            page.retain(|chunk| bucket_of(chunk) == bucket);
            let (ask, oldest) = index.record_ages(&page, &device(7), since).expect("ages");
            if ask.is_empty() {
                index.note_in_order(&device(7), bucket, at, false, oldest);
            }
            asked |= !ask.is_empty();
        }
        asked
    }

    /// Whatever is written, and whatever the clock does, a kept answer is the
    /// one the tables give. Sabotage: any one write that no longer counts; an
    /// answer that ignores which machines count, or the age of the records.
    #[test]
    fn red_team_a_kept_answer_is_never_one_from_before_a_write() {
        let (_dir, index) = index();
        let now = 100 * holders::LIVE_FOR;
        index.put_file("a", &entry(&[1, 2, 3])).expect("put");
        check(&index, now, "the first file");
        let two = [chunk(1), chunk(2)];
        index.record_holders(&two, &device(7), now).expect("record");
        check(&index, now, "a record");
        let three = [chunk(1), chunk(2), chunk(3)];
        index
            .record_holders(&three, &device(7), now)
            .expect("record");
        check(&index, now, "one more of a machine known");
        index
            .record_stored(&three, &device(8), now)
            .expect("stored");
        check(&index, now, "a chunk stored");
        index
            .forget_holders(&two[..1], &device(8))
            .expect("forget some");
        check(&index, now, "a peer that lacks a chunk");
        index.forget_holder(&chunk(2), &device(8)).expect("forget");
        check(&index, now, "a failed challenge");
        index.record_holders(&two, &device(9), now).expect("record");
        check(&index, now, "another machine");
        index
            .note_draining(&device(9), now + 600, now)
            .expect("drain");
        check(&index, now, "a machine that drains");
        for _ in 0..crate::reliability::FAILURES_BEFORE_PAUSE {
            index.note_audit(&device(7), false, now).expect("audit");
        }
        check(&index, now, "a machine paused");
        index.forget_device(&device(7)).expect("left");
        check(&index, now, "a machine gone");
        index.put_file("b", &entry(&[4])).expect("put");
        check(&index, now, "another file");
        index.settle_losses(&[], &[chunk(4)], now).expect("lost");
        check(&index, now, "a chunk lost");
        index.settle_losses(&[chunk(4)], &[], now).expect("back");
        check(&index, now, "a chunk back");
        index.note_loss(&chunk(4), now).expect("lost");
        check(&index, now, "a chunk doctor missed");
        index.clear_loss(&chunk(4)).expect("back");
        check(&index, now, "a chunk repaired");
        index.record_holders(&two, &device(9), now).expect("record");
        check(&index, now, "a record again");
        index.forget_chunk(&chunk(1)).expect("collect");
        check(&index, now, "a chunk collected");
        index.release_chunk(&chunk(2)).expect("release");
        check(&index, now, "a chunk released");
    }

    /// With nothing written, records grow old and machines fall silent: what
    /// is a copy today is a memory in a fortnight, and back again under a
    /// clock set back. Sabotage: keep the answer whatever the clock says.
    #[test]
    fn red_team_a_kept_answer_ages_with_the_records_it_counted() {
        let (_dir, index) = index();
        let then = 100 * holders::LIVE_FOR;
        index.put_file("a", &entry(&[1, 2])).expect("put");
        let two = [chunk(1), chunk(2)];
        index.record_holders(&two, &device(7), then).expect("one");
        // Heard from again later, its records as old as they were: only the
        // records' own age changes the answer then.
        let step = holders::LIVE_FOR / 4;
        index
            .record_holders(&two, &device(8), then + step)
            .expect("two");
        index.note_seen(&device(7), then + 4 * step).expect("seen");
        index.note_seen(&device(8), then + 4 * step).expect("seen");
        for quarter in (0..16).chain((0..16).rev()) {
            check(&index, then + quarter * step, "some days");
            check(&index, then + quarter * step + 1, "a second more");
        }
        // Past their week and confirmed again: they count again.
        let late = then + 7 * step;
        check(&index, late, "a week and more");
        index.record_holders(&two, &device(7), late).expect("again");
        check(&index, late, "an old record confirmed again");
    }

    /// Nothing to ask stays nothing to ask only while no chunk has come into
    /// the bucket and no record has gone from it, and until the oldest record
    /// is due again. A machine asked about its records alone says nothing of
    /// what it lacks. Sabotage: forget any of them.
    #[test]
    fn red_team_a_machine_is_asked_again_as_soon_as_there_is_something_to_ask() {
        let (_dir, index) = index();
        let now = 100 * holders::LIVE_FOR;
        let d = device(7);
        let quiet = |index: &Index, bucket, at| index.in_order(&d, bucket, false, at);
        index.put_file("a", &entry(&[1, 2, 3])).expect("put");
        let three = [chunk(1), chunk(2), chunk(3)];
        index.record_holders(&three, &d, now).expect("record");
        assert!(!quiet(&index, 1, now), "never walked, and said in order");
        assert!(!walk(&index, now));
        assert!(quiet(&index, 1, now), "walked again with nothing moved");
        assert!(
            !index.in_order(&device(8), 1, false, now),
            "another machine"
        );
        let due = now + holders::REFRESH_AFTER + TOGETHER;
        assert!(quiet(&index, 1, due));
        assert!(
            !quiet(&index, 1, due + 1),
            "a record due was not asked about"
        );

        index.put_file("new", &entry(&[4])).expect("put");
        assert!(!quiet(&index, 4, now), "a new file is not offered");
        assert!(
            quiet(&index, 1, now),
            "a new file has everything walked again"
        );
        assert!(walk(&index, now));
        index.record_holders(&[chunk(4)], &d, now).expect("record");
        assert!(!walk(&index, now) && quiet(&index, 4, now));

        index.forget_holders(&three[..1], &d).expect("forget");
        assert!(
            !quiet(&index, 1, now),
            "a chunk it lacks is not offered again"
        );
        index.forget_holder(&three[1], &d).expect("forget");
        assert!(
            !quiet(&index, 2, now),
            "a chunk it lost is not offered again"
        );
        index.forget_device(&d).expect("left");
        assert!(
            !quiet(&index, 3, now),
            "a machine come back is offered nothing"
        );

        let at = index.bucket_moved(9);
        index.note_in_order(&d, 9, at, true, now);
        assert!(index.in_order(&d, 9, true, now));
        assert!(
            !quiet(&index, 9, now),
            "a host with room again is not offered it"
        );
    }

    /// The chunks recorded for a machine are looked for on this disk again once
    /// one may have left it. Sabotage: any one of those writes not counted.
    #[test]
    fn red_team_a_chunk_that_leaves_this_disk_is_asked_about_again() {
        let (_dir, index) = index();
        let now = 100 * holders::LIVE_FOR;
        let d = device(7);
        index.put_file("a", &entry(&[1, 2])).expect("put");
        let here = |index: &Index| {
            let at = index.away_moved();
            index.note_all_recorded_here(&d, at);
            assert!(index.all_recorded_are_here(&d));
        };
        assert!(!index.all_recorded_are_here(&d), "never looked");
        here(&index);
        let two = [chunk(1), chunk(2)];
        index.record_holders(&two, &d, now).expect("record");
        index.put_file("b", &entry(&[3])).expect("put");
        assert!(index.all_recorded_are_here(&d), "looked again for nothing");
        index.settle_losses(&[], &two[..1], now).expect("lost");
        assert!(!index.all_recorded_are_here(&d), "a chunk this disk lost");
        here(&index);
        index.note_loss(&chunk(2), now).expect("lost");
        assert!(!index.all_recorded_are_here(&d), "a chunk doctor missed");
        here(&index);
        index.release_chunk(&chunk(2)).expect("release");
        assert!(!index.all_recorded_are_here(&d), "a chunk released");
        here(&index);
        index.record_holders(&[chunk(9)], &d, now).expect("record");
        assert!(
            !index.all_recorded_are_here(&d),
            "a record of what is not here"
        );
    }

    /// A question asked again with nothing moved reads a few pages, however
    /// many records there are. Sabotage: walk each time.
    #[test]
    fn a_question_asked_again_reads_next_to_nothing() {
        crate::reads::cache(1);
        let (dir, index) = index();
        let now = 100 * holders::LIVE_FOR;
        let ids: Vec<ChunkId> = (0..2_000_u32)
            .map(|at| ChunkId::from_bytes(*blake3::hash(&at.to_le_bytes()).as_bytes()))
            .collect();
        let mut file = entry(&[]);
        file.chunks.clone_from(&ids);
        index.put_file("a", &file).expect("put");
        for holder in 1..=3 {
            index
                .record_holders(&ids, &device(holder), now)
                .expect("record");
        }
        let cost = |index: &Index| {
            let before = crate::reads::under(dir.path());
            index.coverage(now).expect("coverage");
            index.most_at_risk(3, now).expect("risks");
            index.held_summary().expect("summary");
            index.referenced_count().expect("count");
            index.holder_records().expect("records");
            index.file_count().expect("files");
            crate::reads::under(dir.path()) - before
        };
        let (first, again) = (cost(&index), cost(&index));
        assert!(
            again * 10 < first && again < 256 * 1024,
            "asked again with nothing moved, the index read {again} bytes, and {first} the first time"
        );
    }
}
