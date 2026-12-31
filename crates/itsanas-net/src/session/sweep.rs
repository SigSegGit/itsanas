//! What a peer is asked about: the have/missing sweep, the summary that
//! narrows it to the buckets the two sides disagree on, and the ledger of
//! released chunks corrected from the peer's answers.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use itsanas_crypto::{ChunkId, DeviceId, UserId};
use itsanas_store::{Store, summary};

use crate::{
    error::Result,
    protocol::MAX_HAVE_BATCH,
    transport::{Offer, PeerClient, Refusal},
};

use super::PushReport;

/// Ask the peer about the chunks this device holds, and send what it lacks.
///
/// `only` narrows it to the buckets a summary said the two sides disagree
/// about; `None` means all of them, which is what happens against a peer too
/// old to summarise and on the periodic full walk of the ledger.
///
/// # What a narrowed round asks
///
/// Not the whole bucket. A bucket at a terabyte holds some sixty-five thousand
/// chunks and costs 2.1 MB to list, so one saved photograph cost 2.1 MB a peer
/// and the 100 MB/day budget bought about three megabytes of change a day
/// (`docs/DESIGN.md` §6.5). Within a named bucket only the chunks with **no
/// fresh record for this peer** are asked about: the new ones, and the ones it
/// last confirmed more than [`holders::REFRESH_AFTER`] ago. A chunk it confirmed
/// within that window is taken at its word until the next full walk.
///
/// What that gives up, stated: a peer that silently drops a chunk it recently
/// confirmed is not caught by a narrowed round. It is caught by the full walk,
/// which asks about everything whatever the records say and is due at most
/// [`holders::REFRESH_AFTER`] after the last one -- inside
/// [`holders::LIVE_FOR`], the window in which repair would have counted that
/// record anyway -- and by the audit, and by the peer's own drop notice. A
/// chunk not asked about keeps its record and loses nothing.
///
/// [`holders::REFRESH_AFTER`]: itsanas_store::holders::REFRESH_AFTER
/// [`holders::LIVE_FOR`]: itsanas_store::holders::LIVE_FOR
fn sweep(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    only: Option<&[u8]>,
    since: Option<u64>,
    full: &mut Full,
) -> Result<()> {
    let Some(buckets) = only else {
        walk(store, client, report, None, None, since, full)?;
        return Ok(());
    };

    // Each bucket is a contiguous range of the index, because its number is the
    // first byte of the id. Reading only those ranges is what makes one
    // differing bucket cost one bucket of disk reads: the first version paged
    // the whole live-chunk index and filtered, so one saved file walked every
    // row this device holds, on an SD card, every round.
    let mut buckets = buckets.to_vec();
    buckets.sort_unstable();
    buckets.dedup();
    for bucket in buckets {
        walk(
            store,
            client,
            report,
            Some(bucket),
            bucket_floor(bucket),
            since,
            full,
        )?;
    }
    Ok(())
}

/// The id just below `bucket`, as an exclusive start for a page of the index.
///
/// `None` for bucket 0, which starts at the beginning. The id itself belongs to
/// the previous bucket, so skipping it -- `after` is exclusive -- can only ever
/// skip a chunk this walk would have filtered out anyway.
fn bucket_floor(bucket: u8) -> Option<ChunkId> {
    let below = bucket.checked_sub(1)?;
    let mut bytes = [0xFF; itsanas_crypto::ID_LEN];
    bytes[0] = below;
    Some(ChunkId::from_bytes(bytes))
}

/// Whether the peer is full, and when "now" is, for one round's walks.
pub(crate) struct Full {
    pub(crate) now: u64,
    /// Set at the start of the round from the last refusal, and the moment a
    /// refusal arrives during it.
    pub(crate) yes: bool,
    /// A placed push: a refusal for a full *account share* stops offering
    /// too, and records are stamped at the round's clock. Off for
    /// `everyone`, which must behave exactly as it did before placement.
    pub(crate) placed: bool,
    /// The peer refused for a full account share during this push (§E).
    pub(crate) share_spent: bool,
    /// What the peer refused during this push: not offered to it again by the
    /// walk that follows [`whole_files`], nor for a second file that has it.
    /// At most what one session's time lets go out.
    refused: BTreeSet<ChunkId>,
}

impl Full {
    /// The state at the start of a push: full if the peer refused within
    /// [`FULL_RETRY`], or refused this account's chunks since as slowly.
    pub(crate) fn at(store: &Store, peer: &DeviceId, now: u64, placed: bool) -> Result<Self> {
        let lately = |since: u64| since >= now.saturating_sub(FULL_RETRY);
        Ok(Self {
            now,
            yes: store.peer_full_since(peer)?.is_some_and(lately)
                || store.refused_since(peer).is_some_and(lately),
            placed,
            share_spent: false,
            refused: BTreeSet::new(),
        })
    }
}

/// Page through the index from `after`, asking the peer about what is found.
///
/// With `bucket`, stops at the end of that bucket; without, walks everything.
/// With `since`, asks only about the chunks this peer has no record for since
/// then.
///
/// `Some` when it went to the end and found nothing to ask, with the oldest
/// record that made it so.
#[allow(clippy::too_many_arguments)]
fn walk(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    bucket: Option<u8>,
    after: Option<ChunkId>,
    since: Option<u64>,
    full: &mut Full,
) -> Result<Option<u64>> {
    let peer = client.peer_device();
    let mut cursor = after;
    let (mut in_order, mut oldest) = (true, u64::MAX);
    loop {
        if out_of_time(client, report) {
            return Ok(None);
        }
        let (mut page, next) = store.live_chunks_page(cursor.as_ref(), MAX_HAVE_BATCH)?;
        let mut finished = next.is_none();

        if let Some(bucket) = bucket {
            // Pages are in id order, so the first chunk past the bucket ends it.
            if let Some(past) = page
                .iter()
                .position(|chunk| !summary::in_bucket(chunk, bucket))
            {
                page.truncate(past);
                finished = true;
            }
        }
        // What the peer confirmed since then is not asked again. Not on a due
        // walk, but for what [`whole_files`] heard just before it: there a
        // differing bucket is asked about in full, because the agreeing ones
        // are about to be taken on the summary's word and this is the only
        // listing left (§8 4c).
        if let Some(since) = since {
            let stamp;
            (page, stamp) = store.record_ages(&page, &peer, since)?;
            oldest = oldest.min(stamp);
        }

        // A full peer would refuse what it lacks, so asking about chunks it has
        // no record for buys nothing. What it is recorded as holding is still
        // asked, on the same rules: that is what keeps those records honest.
        if full.yes {
            page = store.with_record(&page, &peer)?;
        }
        in_order &= page.is_empty();
        page.retain(|chunk| !full.refused.contains(chunk));

        if !page.is_empty() {
            ask(store, client, report, &page, full)?;
        }

        match next {
            Some(next) if !finished => cursor = Some(next),
            _ => break,
        }
    }
    Ok(in_order.then_some(oldest))
}

/// Whether the time for sending is over ([`PeerClient::send_for`]), which
/// leaves something for the next session.
fn out_of_time(client: &PeerClient, report: &mut PushReport) -> bool {
    let over = Instant::now() >= client.sends_until();
    report.more |= over;
    over
}

/// One have/missing exchange over `batch`: send what the peer lacks, and
/// correct the ledger from its answer in both directions.
pub(crate) fn ask(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    batch: &[ChunkId],
    full: &mut Full,
) -> Result<()> {
    let owner = store.owner();
    let peer = client.peer_device();

    report.chunks_asked_about += batch.len();
    let missing = client.missing_chunks(owner, batch.to_vec())?;
    let wanted: BTreeSet<ChunkId> = missing.iter().copied().collect();

    // What the peer did *not* ask for, it already has. That answer costs
    // nothing extra — it is the same round trip that decides what to send —
    // and it is what makes the placement ledger converge on every sync
    // rather than only recording chunks this node happened to upload. A
    // node restored from its recovery phrase learns where its data lives by
    // asking, instead of re-uploading everything to find out.
    let confirmed: Vec<ChunkId> = batch
        .iter()
        .filter(|address| !wanted.contains(address))
        .copied()
        .collect();

    // And what it *did* ask for, it does not have -- whatever this node's
    // ledger says. Free, exact, and immediate: the same round trip that
    // decides what to send also withdraws every record this peer has
    // outgrown, which matters now that a device with a storage budget lets
    // go of content on purpose. Waiting for the audit to notice would mean
    // sixteen chunks per round against an account of millions.
    store.forget_holders(&missing, &peer)?;

    // Kept apart from `confirmed`: a chunk the peer just accepted is a new
    // copy and ends any release of the old one, while a "have" for a copy
    // this node released is the host's word before it evicts, and must not
    // bring the record back (red team, HIGH 1).
    let mut stored = Vec::new();
    // In the order of `batch`, which puts a file's chunks together: the
    // peer's answer is in the order of their ids.
    let mut sending = batch
        .iter()
        .filter(|address| wanted.contains(address))
        .collect::<Vec<_>>()
        .into_iter();
    let mut offered = 0;
    let until = client.sends_until();
    let mut more = false;
    // The peer said it is full: every further offer is a chunk's bytes on the
    // wire to be refused, so none is begun.
    let pushed = if full.yes {
        Ok(())
    } else {
        client.store_chunks(
            owner,
            || {
                for address in sending.by_ref() {
                    if Instant::now() >= until {
                        more = true;
                        return Ok(None);
                    }
                    // Collected between listing and sending, or spoilt on this
                    // disk: no host could tell. Not an error.
                    if let Some(sealed) = store.sound_chunk(address)? {
                        offered += 1;
                        return Ok(Some((*address, sealed)));
                    }
                }
                Ok(None)
            },
            |address, len, offer| {
                if taken(store, &peer, report, full, len, offer)? {
                    stored.push(address);
                } else {
                    full.refused.insert(address);
                }
                Ok(!full.yes)
            },
        )
    };
    report.chunks_offered += offered;
    report.more |= more;

    report.holders_recorded += confirmed.len() + stored.len();
    let now = if full.placed {
        full.now
    } else {
        itsanas_store::now_unix()
    };
    store.record_holders_at(&confirmed, &peer, now)?;
    // Before the failure, if there was one: a line that drops in the middle
    // of a batch took what it took.
    store.record_stored_at(&stored, &peer, now)?;
    pushed
}

/// Count one offer's answer; whether the peer took the chunk. Sets
/// [`Full::yes`] when the next one would be refused the same way.
fn taken(
    store: &Store,
    peer: &DeviceId,
    report: &mut PushReport,
    full: &mut Full,
    len: u64,
    offer: Offer,
) -> Result<bool> {
    // A busy machine is passed over for an hour as a full one is.
    let pledge_full = matches!(offer, Offer::Refused(Refusal::PledgeFull | Refusal::Busy));
    // Placed: an account whose share is spent is as full as a host whose
    // pledge is, for this account. Offering on would send every byte to
    // be refused, and §E needs to know it happened.
    let account_full = full.placed && matches!(offer, Offer::Refused(Refusal::AccountFull));
    // A spent day refuses every further offer until tomorrow, placed or
    // not; it is no reason to evict (`share_spent` stays as it was).
    let day_spent = matches!(offer, Offer::Refused(Refusal::DailyShare));
    // A host that lends no more on promises, wants an update, has its
    // disk away or failing, or refuses for a reason this version cannot
    // name, refuses the next chunk the same way: about nine hundred
    // refused chunk bodies a round per peer before this.
    let lasting = matches!(offer, Offer::Refused(why) if why.is_lasting());
    // Not noted as a full pledge: that is what its credit here is judged on.
    if !full.yes && matches!(offer, Offer::Refused(why) if why.is_slow_to_change()) {
        store.note_refused(peer, full.now);
    }
    let took = report.record(offer);
    if took {
        report.chunks_accepted += 1;
        report.bytes_sent = report.bytes_sent.saturating_add(len);
    }
    if pledge_full || account_full {
        if !full.yes {
            store.note_peer_full(peer, full.now)?;
        }
        full.yes = true;
    }
    full.yes |= day_spent || lasting;
    full.share_spent |= account_full;
    Ok(took)
}

/// Re-stamp, without the wire, the records of every bucket the peer's summary
/// agrees with; return the buckets that turned out not to agree after all.
///
/// # Why each bucket is hashed again here
///
/// The verdict came from this device's summary, computed before this function
/// reads a single row. A chunk written in between lands in a bucket that
/// "agreed", and re-stamping it would record the peer as holding a chunk it
/// has never seen -- a copy believed for `LIVE_FOR`. Found by Rodin on the
/// plan. So each bucket's digest is recomputed from exactly the rows about to
/// be re-stamped and compared with the peer's; a bucket that no longer
/// matches is handed back to be listed instead. It costs nothing the walk
/// was not already paying: the rows are read either way.
///
/// What this believes, stated: the peer's digest. A host that replays an old
/// summary is believed past `REFRESH_AFTER` (decided, `docs/HANDOVER.md` §10
/// 8); the host's own disk check (`Vault::check_disk`) is what keeps an
/// honest host's summary true, and the storage audit is the only witness
/// against a dishonest one.
fn restamp_agreeing(
    store: &Store,
    peer: &DeviceId,
    theirs: &[summary::Digest],
    differing: &[u8],
    now: u64,
    report: &mut PushReport,
) -> Result<Vec<u8>> {
    let mut relist = Vec::new();
    if theirs.len() != summary::BUCKETS {
        // Not the same dialect: nothing agrees, so everything is listed.
        return Ok((0..=u8::MAX).collect());
    }
    for bucket in 0..=u8::MAX {
        if differing.contains(&bucket) {
            continue;
        }
        if !restamp_bucket(store, peer, theirs, bucket, now, report)? {
            relist.push(bucket);
        }
    }
    Ok(relist)
}

/// One bucket of [`restamp_agreeing`]; false, with nothing recorded, when the
/// two sides do not hold the same in it.
fn restamp_bucket(
    store: &Store,
    peer: &DeviceId,
    theirs: &[summary::Digest],
    bucket: u8,
    now: u64,
    report: &mut PushReport,
) -> Result<bool> {
    let at = store.bucket_moved(bucket);
    let chunks = bucket_chunks(store, bucket)?;
    if theirs.get(usize::from(bucket)) != Some(&summary::bucket_digest(bucket, &chunks)) {
        return Ok(false);
    }
    let since = now.saturating_sub(itsanas_store::holders::REFRESH_AFTER);
    let (stale, oldest) = store.record_ages(&chunks, peer, since)?;
    report.holders_restamped += stale.len();
    store.record_holders_at(&stale, peer, now)?;
    store.note_in_order(peer, bucket, at, false, oldest.min(now));
    Ok(true)
}

/// Record at once that the peer holds what came to this device by another way,
/// where the two sides agree and no walk is due.
///
/// What came from one machine is recorded on that one alone. Another that got
/// it by itself then says the same summary, and a round with nothing to send
/// recorded nothing: its copy went uncounted until the next due walk, days
/// later, and a phone warned of a whole account over five chunks (2026-12-30).
///
/// Nothing is asked on the wire. Read are the buckets a chunk came into since
/// they were last found in order; and, at the first session with this peer
/// since the program started, those of the chunks short of copies, which came
/// while another process ran.
fn restamp_new(
    store: &Store,
    peer: &DeviceId,
    theirs: &[summary::Digest],
    differing: &[u8],
    now: u64,
    report: &mut PushReport,
) -> Result<()> {
    let came =
        |bucket: &u8| store.bucket_moved(*bucket) > 0 && !store.in_order(peer, *bucket, false, now);
    let mut buckets: BTreeSet<u8> = (0..=u8::MAX).filter(came).collect();
    if store.first_look(peer) {
        let risks = store.most_at_risk(itsanas_store::REPLICATION_TARGET, now)?;
        // The worst alone would be a few buckets, the lowest, of a long list.
        let short = if risks.count > risks.worst.len() {
            store.under_replicated(itsanas_store::REPLICATION_TARGET, now)?
        } else {
            risks.worst
        };
        let short: Vec<ChunkId> = short.iter().map(|risk| risk.chunk).collect();
        let unheard = store.without_fresh_record(&short, peer)?;
        buckets.extend(unheard.iter().map(summary::bucket_of));
    }
    for bucket in buckets {
        if !differing.contains(&bucket) {
            restamp_bucket(store, peer, theirs, bucket, now, report)?;
        }
    }
    Ok(())
}

/// Pages read from as many of the differing buckets to tell a library still
/// on its way from a round with a few files to send.
const SAMPLED: usize = 4;

/// How long [`whole_files`] reads without asking the peer anything before it
/// leaves the rest to the walk by id, which starts where the two sides differ.
/// A host hangs up after thirty seconds of silence (`IO_TIMEOUT`).
const QUIET: Duration = Duration::from_secs(10);

/// Whether the peer lacks so much of what this device holds that the order
/// matters: more than one in a hundred of the chunks looked at. The round of
/// every day says no after a few pages, and never reads the files.
fn much_to_send(store: &Store, peer: &DeviceId, only: Option<&[u8]>) -> Result<bool> {
    let all: Vec<u8> = (0..=u8::MAX).collect();
    let differing = only.unwrap_or(&all);
    let step = (differing.len() / SAMPLED).max(1);
    let (mut seen, mut lacking) = (0, 0);
    for bucket in differing.iter().step_by(step).take(SAMPLED) {
        let (mut page, _) =
            store.live_chunks_page(bucket_floor(*bucket).as_ref(), MAX_HAVE_BATCH)?;
        page.retain(|chunk| summary::in_bucket(chunk, *bucket));
        seen += page.len();
        lacking += store.without_fresh_record(&page, peer)?.len();
    }
    Ok(lacking * 100 > seen)
}

/// Send whole files first, in the order of [`itsanas_store::sending`], when
/// the peer lacks much: the walks that follow go by the ids of the chunks,
/// which belong to no file in particular, so a library sent over weeks had
/// hardly a photo whole on the other side until its last day. Whether it did:
/// the walk then leaves out what was heard here.
///
/// `only` as for [`sweep`]: in the other buckets the two sides hold the same.
fn whole_files(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    only: Option<&[u8]>,
    full: &mut Full,
) -> Result<bool> {
    let peer = client.peer_device();
    if full.yes || !much_to_send(store, &peer, only)? {
        return Ok(false);
    }
    let mut named = [only.is_none(); summary::BUCKETS];
    for bucket in only.unwrap_or_default() {
        named[usize::from(*bucket)] = true;
    }
    let mut batch: Vec<ChunkId> = Vec::new();
    let mut asked = Instant::now();
    for path in store.paths_in_sending_order()? {
        // What is there already is read without a word to the peer, which
        // hangs up on a line that says nothing.
        if asked.elapsed() > QUIET || out_of_time(client, report) {
            return Ok(true);
        }
        // Gone since the list was read, or a row that does not read: the walk
        // by id sends what it can of it.
        let Ok(Some(entry)) = store.stat(&path) else {
            continue;
        };
        batch.extend(
            entry
                .chunks
                .iter()
                .filter(|chunk| named[usize::from(summary::bucket_of(chunk))]),
        );
        while batch.len() >= MAX_HAVE_BATCH {
            let rest = batch.split_off(MAX_HAVE_BATCH);
            if ask_new(store, client, report, &batch, full)? {
                asked = Instant::now();
            }
            batch = rest;
            if full.yes {
                return Ok(true);
            }
        }
    }
    ask_new(store, client, report, &batch, full)?;
    Ok(true)
}

/// [`ask`] about the chunks of `batch` with no fresh record for the peer, each
/// once. Whether there was one to ask about.
fn ask_new(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    batch: &[ChunkId],
    full: &mut Full,
) -> Result<bool> {
    let mut once = BTreeSet::new();
    let mut new = store.without_fresh_record(batch, &client.peer_device())?;
    new.retain(|chunk| once.insert(*chunk) && !full.refused.contains(chunk));
    if new.is_empty() {
        return Ok(false);
    }
    ask(store, client, report, &new, full)?;
    Ok(true)
}

/// Every live chunk of one bucket, in id order: one contiguous range of the
/// index. At a terabyte about sixty-five thousand ids, 2 MB, and never more
/// than one bucket at a time.
pub(crate) fn bucket_chunks(store: &Store, bucket: u8) -> Result<Vec<ChunkId>> {
    let mut out = Vec::new();
    let mut cursor = bucket_floor(bucket);
    loop {
        let (page, next) = store.live_chunks_page(cursor.as_ref(), MAX_HAVE_BATCH)?;
        let end = page
            .iter()
            .position(|chunk| !summary::in_bucket(chunk, bucket));
        match end {
            Some(end) => {
                out.extend_from_slice(&page[..end]);
                return Ok(out);
            }
            None => out.extend(page),
        }
        match next {
            Some(next) => cursor = Some(next),
            None => return Ok(out),
        }
    }
}

/// How long a peer that refused a chunk for a full pledge is treated as full.
///
/// While it is, a round asks it only about chunks it is recorded as holding and
/// offers it nothing. Without this a full peer was asked about every chunk it
/// lacked and sent each one's bytes, refused, every round: against a phone
/// holding a tenth of a terabyte that is fifteen million ids -- 480 MB -- and
/// the bytes behind them, every five minutes. Once this has passed, the next
/// round is ordinary and serves as the probe: it asks one page of what the peer
/// lacks and offers until the first refusal, so finding out whether the peer
/// has room again costs about 32 KB and one chunk, an hour. A peer whose owner
/// raised its pledge waits at most this long to be offered more.
pub const FULL_RETRY: u64 = 60 * 60;

/// What a summary exchange concluded.
enum Reconciled {
    /// The two sides hold the same set. Nothing to list. Carries the peer's
    /// digests, which a due walk checks bucket by bucket before re-stamping.
    Identical(Vec<summary::Digest>),
    /// They differ, in these buckets of the chunk id space; the peer's digests
    /// beside them.
    Buckets(Vec<u8>, Vec<summary::Digest>),
    /// The peer is too old to be asked, so nothing is known and everything is
    /// listed — which is what every round did before this existed.
    Unknown,
}

/// Compare what the two sides hold, in one hash.
///
/// The whole point of the exercise: the ordinary answer is "the same", and
/// saying so should not cost a two-thousandth of the account.
///
/// A failure to summarise is not a failure of the round. A peer that refuses
/// the question, or answers something unexpected, is treated exactly as one too
/// old to be asked: the sweep runs in full, correctly and expensively. This is
/// an optimisation, and an optimisation that can break a sync is not one.
fn reconcile(store: &Store, client: &mut PeerClient, owner: UserId) -> Result<Reconciled> {
    let ours = store.chunk_summary()?;
    // The root alone first: the ordinary answer is "the same", and 32 bytes
    // say it. Equal roots are equal digests, so this side's stand in for the
    // peer's when a due walk checks them bucket by bucket.
    if client.summary_root(owner).unwrap_or(None) == Some(summary::root(&ours)) {
        return Ok(Reconciled::Identical(ours));
    }
    let Some(theirs) = client.chunk_summary(owner).unwrap_or(None) else {
        return Ok(Reconciled::Unknown);
    };

    if summary::root(&ours) == summary::root(&theirs) {
        return Ok(Reconciled::Identical(theirs));
    }

    let differing = summary::differing(&ours, &theirs);
    Ok(Reconciled::Buckets(differing, theirs))
}

/// Ask this peer about chunks it is recorded as holding that this device no
/// longer holds itself, and correct the ledger from the answer.
///
/// # The hole this closes
///
/// The have/missing sweep above starts from `store.blobs().addresses()`. A
/// released chunk is not there, so it was never offered, never came back in a
/// "missing" answer, and was never withdrawn. The audit could not reach it
/// either: `session::audit` re-derives the expected ciphertext from this
/// device's own copy, and a device that let go of a chunk has no copy to derive
/// from, so those challenges come back `unverifiable`.
///
/// Both together meant that **once a device released a chunk, nothing could
/// ever again tell it that the holders had lost that chunk** — leaving only the
/// peer's voluntary drop notice, which is the honesty of the party the whole
/// mechanism exists not to have to trust. And the device where it mattered most
/// was the one that had released the most: the phone.
///
/// It also fixes the three-machine case with no new message. A releases and
/// tells B; C never hears it, and goes on counting A. Now C's own next round
/// asks A about the chunks it thinks A holds, A answers "missing", and C
/// corrects itself.
///
/// # What it costs, and what it does not
///
/// Nothing at all on a machine that holds its whole account: every recorded
/// chunk is one this device also has, and those are filtered out before a single
/// question is asked. On a device short of room it is 32 bytes per released
/// chunk per round, the same order as the sweep it complements — and it is
/// paged with a cursor rather than a fixed prefix, because a fixed prefix is a
/// fixed list and this project has already been caught by one.
///
/// The answer is a *claim*, not a proof. A peer that says "I still have it"
/// cannot be challenged on a chunk this device no longer holds; that limit is
/// real and is stated in `docs/DESIGN.md` §6.4. What this restores is the
/// ability to hear "no".
pub(crate) fn refresh_released(
    store: &Store,
    client: &mut PeerClient,
    peer: &DeviceId,
) -> Result<usize> {
    if store.all_recorded_are_here(peer) {
        return Ok(0);
    }
    let at = store.away_moved();
    let mut asked = false;
    let mut recorded = 0usize;
    let mut cursor: Option<Vec<u8>> = None;

    loop {
        let (page, next) = store.holdings_page(peer, cursor.as_deref(), MAX_HAVE_BATCH)?;
        if page.is_empty() {
            break;
        }

        let (away, held) = refresh_released_page(store, client, peer, page)?;
        asked |= away > 0;
        recorded += held;

        match next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    if !asked {
        store.note_all_recorded_here(peer, at);
    }

    Ok(recorded)
}

/// One page of [`refresh_released`]: ask about the chunks of `page` this
/// node no longer holds, and correct their records from the answer. How many
/// were asked about, and how many the peer still has.
pub(crate) fn refresh_released_page(
    store: &Store,
    client: &mut PeerClient,
    peer: &DeviceId,
    page: Vec<ChunkId>,
) -> Result<(usize, usize)> {
    let ask: Vec<ChunkId> = page
        .into_iter()
        .filter(|chunk| !store.has_chunk(chunk))
        .collect();
    if ask.is_empty() {
        return Ok((0, 0));
    }
    let away = ask.len();
    let missing = client.missing_chunks(store.owner(), ask.clone())?;
    let gone: BTreeSet<ChunkId> = missing.iter().copied().collect();
    store.forget_holders(&missing, peer)?;
    let still: Vec<ChunkId> = ask.into_iter().filter(|c| !gone.contains(c)).collect();
    store.record_holders(&still, peer)?;
    Ok((away, still.len()))
}

/// Everything the peer lacks: the `everyone` content push.
pub(super) fn sweep_everything(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
) -> Result<()> {
    let owner = store.owner();
    let peer = client.peer_device();
    // Ask before sending. Re-uploading a hundred thousand chunks every round
    // because we never asked is the difference between a usable system and one
    // that saturates the link forever.
    // Paged from the index, in chunk order, rather than from a directory walk.
    //
    // This loop used to begin `store.blobs().addresses()?`, whose own
    // documentation says it "walks the fan-out directories [...] never on a hot
    // path" -- and this is the hottest path there is, every round, per peer. At
    // a terabyte that is a recursive `readdir` over sixteen million files every
    // five minutes and a `Vec` of sixteen million ids, 537 MB resident in one
    // allocation, on machines whose measured peak is 17 MiB. The account size at
    // which this sweep becomes expensive on the wire is far past the size at
    // which it kills the process; the bandwidth was the second problem.
    //
    // And before any of that: ask whether there is anything to reconcile at
    // all. One hash, whatever the account weighs. If the two sides hold the
    // same set — which is the answer on almost every round of almost every day
    // — the sweep is skipped entirely and the round costs nothing. If they
    // differ, the summary says *where*, and only those buckets are listed.
    //
    // A differing hash is a question, not a verdict: what follows is the same
    // have/missing exchange as before, over a slice.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // Is the ledger due a full walk, whatever the summary says?
    //
    // This question has to come **before** the verdict, not inside the branch
    // where the two sides agree. A peer whose storage budget is smaller than
    // this account disagrees on every round, for ever, by design -- and the
    // first version only consulted this in the `Identical` arm, so against such
    // a peer the walk was never due, never performed, never stamped, and the
    // chunks in the agreeing buckets were re-stamped by nobody. Fourteen days
    // later `coverage` reports no copies and `release` refuses to free
    // anything, on an account where nothing has gone wrong and against a host
    // that is behaving perfectly. Silent, and it breaks the two things this is
    // for: knowing where your data is, and being able to make room.
    let due = store.ledger_walk_due(&peer, now)?;
    // A walk cut by the end of a session goes on where it was: what the peer
    // confirmed since it began is not asked again. From the start each time,
    // an account long enough never had a whole one.
    let began = store.ledger_walk_began(&peer, now)?;

    let reconciled = reconcile(store, client, owner)?;
    let mut full = Full::at(store, &peer, now, false)?;

    match reconciled {
        // Nothing to send and nothing owed to the ledger: the round is over,
        // and it cost one hash.
        Reconciled::Identical(theirs) if !due => {
            restamp_new(store, &peer, &theirs, &[], now, report)?;
            report.holders_recorded += refresh_released(store, client, &peer)?;
            return Ok(());
        }
        // A due walk against a peer that summarises (§8 4c). The buckets it
        // agrees about are re-stamped here without a word on the wire; only
        // the ones it differs about are listed, in full. Before 4c this listed
        // the whole account per peer every REFRESH_AFTER: 537 MB every three
        // and a half days at a terabyte, over the 100 MB/day budget by itself.
        Reconciled::Identical(theirs) if due => {
            let relist = restamp_agreeing(store, &peer, &theirs, &[], now, report)?;
            sweep(
                store,
                client,
                report,
                Some(&relist),
                (began < now).then_some(began),
                &mut full,
            )?;
            walked(store, &peer, (began, now), report)?;
        }
        Reconciled::Buckets(differing, theirs) if due => {
            let mut relist = restamp_agreeing(store, &peer, &theirs, &differing, now, report)?;
            relist.extend_from_slice(&differing);
            let heard = whole_files(store, client, report, Some(&relist), &mut full)?;
            let since = (heard || began < now).then_some(began);
            sweep(store, client, report, Some(&relist), since, &mut full)?;
            walked(store, &peer, (began, now), report)?;
        }
        // An unanswerable peer means nothing is known, so everything is listed;
        // that is also its due walk.
        Reconciled::Unknown | Reconciled::Identical(_) => {
            let heard = whole_files(store, client, report, None, &mut full)?;
            let since = (heard || began < now).then_some(began);
            sweep(store, client, report, None, since, &mut full)?;
            walked(store, &peer, (began, now), report)?;
        }
        // Not due: only the differing buckets, and within them only what the
        // peer has not confirmed lately (§8 4a).
        Reconciled::Buckets(differing, theirs) => {
            restamp_new(store, &peer, &theirs, &differing, now, report)?;
            ask_what_is_new(store, client, report, &differing, &mut full)?;
        }
    }

    if !report.more {
        report.holders_recorded += refresh_released(store, client, &peer)?;
    }
    Ok(())
}

/// Ask about what the peer has no fresh record for in the buckets the two sides
/// differ about, leaving out those the last walk found in order.
///
/// Two sides may differ for ever with nothing to say: a host keeps what was
/// deleted here, a full one holds a part. Every row of those buckets was walked
/// again each round for each of them. A new chunk, a record gone or one grown
/// old has its bucket walked at the next round ([`Store::in_order`]).
fn ask_what_is_new(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    differing: &[u8],
    full: &mut Full,
) -> Result<()> {
    let peer = client.peer_device();
    let now = full.now;
    let mut buckets = differing.to_vec();
    buckets.retain(|bucket| !store.in_order(&peer, *bucket, full.yes, now));
    if buckets.is_empty() {
        return Ok(());
    }
    whole_files(store, client, report, Some(&buckets), full)?;
    let since = now.saturating_sub(itsanas_store::holders::REFRESH_AFTER);
    for bucket in buckets {
        // It refused meanwhile: what is left to ask is what it is recorded as
        // holding, which the last walk may have found in order.
        if full.yes && store.in_order(&peer, bucket, true, now) {
            continue;
        }
        let at = store.bucket_moved(bucket);
        let (floor, since) = (bucket_floor(bucket), Some(since));
        let found = walk(store, client, report, Some(bucket), floor, since, full)?;
        if let Some(oldest) = found {
            store.note_in_order(&peer, bucket, at, full.yes, oldest);
        }
    }
    Ok(())
}

/// Note the full walk of `peer`'s ledger, unless it was cut: the rest of it
/// is still due, and goes on from what was heard since `began`.
fn walked(
    store: &Store,
    peer: &DeviceId,
    (began, now): (u64, u64),
    report: &PushReport,
) -> Result<()> {
    if report.more {
        store.note_ledger_walk_cut(peer, began)?;
    } else {
        store.note_ledger_walk(peer, now)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_team_a_chunk_written_after_the_summary_is_not_restamped() {
        // Found by Rodin on the 4c plan. The verdict "this bucket agrees" comes
        // from a summary taken before the re-stamp reads its rows; a chunk
        // written in between would be recorded as held by a peer that has
        // never seen it -- a copy believed for LIVE_FOR. Sabotage: re-stamp
        // without recomputing the bucket's digest.
        use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_for_testing(
            dir.path(),
            UserKeys::derive(&MasterSecret::from_bytes([0xB7; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([0xB8; 32])),
            itsanas_store::ChunkerConfig::default(),
        )
        .unwrap();
        store
            .write_file("before.bin", &itsanas_testkit::filler("before", 256 * 1024))
            .unwrap();
        // What an agreeing peer said, a moment before the write below.
        let theirs = store.chunk_summary().unwrap();
        let before: BTreeSet<ChunkId> = store
            .live_chunks_page(None, 10_000)
            .unwrap()
            .0
            .into_iter()
            .collect();

        store
            .write_file("after.bin", &itsanas_testkit::filler("after", 256 * 1024))
            .unwrap();
        let late: Vec<ChunkId> = store
            .live_chunks_page(None, 10_000)
            .unwrap()
            .0
            .into_iter()
            .filter(|chunk| !before.contains(chunk))
            .collect();
        assert!(!late.is_empty(), "fixture: the second write added nothing");

        let peer = DeviceId::from_bytes([0x77; 32]);
        let mut report = PushReport::default();
        let relist = restamp_agreeing(&store, &peer, &theirs, &[], 1_000, &mut report).unwrap();

        for chunk in &late {
            assert!(
                store.with_record(&[*chunk], &peer).unwrap().is_empty(),
                "a chunk written after the summary was recorded as held by a peer that has \
                 never seen it"
            );
            assert!(
                relist.contains(&summary::bucket_of(chunk)),
                "the bucket the late chunk landed in was not handed back to be listed"
            );
        }
        assert_eq!(
            report.holders_restamped,
            before
                .iter()
                .filter(|chunk| !relist.contains(&summary::bucket_of(chunk)))
                .count(),
            "the buckets that still agree must be re-stamped, or the step saves nothing"
        );
    }
}
