//! The content half of a push to a host, under placement.
//!
//! [`crate::session::push_placed`] hands a peer here once it is known not to
//! be one of this account's own devices and not paused. What follows is the
//! order the steps run in and why each one is bounded.
//!
//! What this module refuses to do:
//!
//! - **Offer what the placement did not ask for.** A host gets a chunk it is
//!   wanted for, one that has no proven copy anywhere, or one that has gone
//!   without durability for
//!   [`SAFETY_GRACE`](crate::placement::SAFETY_GRACE) ([`Placement::offers`]).
//!   Never "everything it lacks", which is what turned five hosts into five
//!   full copies.
//! - **List the account on a due walk.** Only the chunks recorded for this
//!   host are hashed and, where they disagree, asked about.
//! - **Release on a guess.** §E needs this device's own copy, the strict
//!   evidence of [`Placement::release_choice`], a clock that has not gone
//!   back, and no release of the same copy within [`CONFIRMED_FOR`].
//! - **Speak `MayEvict` to a peer below protocol 10.** The client keeps the
//!   verb back; this module then keeps every record.

use itsanas_crypto::{ChunkId, DeviceId};
use itsanas_store::{
    Store,
    holders::{self, CONFIRMED_FOR},
    summary,
};

use crate::{
    error::{NetError, Result},
    placement::Placement,
    protocol::MAX_HAVE_BATCH,
    session::{Full, PushReport, ask, bucket_chunks, refresh_released_page},
    transport::PeerClient,
};

/// The short queue read per session: one have/missing batch.
const SHORT_PAGE: usize = MAX_HAVE_BATCH;

/// Push content to `client`'s peer by `placement`.
pub(crate) fn push(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    placement: &Placement,
) -> Result<()> {
    let peer = client.peer_device();
    let now = placement.now();
    let placed = placement.is_placed(&peer);

    if placed {
        due_walk(store, client, report, &peer, now)?;
        let_go_of_private(store, client, &peer)?;
    }

    let mut full = Full::at(store, &peer, now, true)?;
    let wanting = short_round(store, client, report, placement, &mut full)?;

    if placed {
        // One page from a random start, not every record: a host holding a
        // million of this account's chunks would otherwise be asked about
        // all of them on every session (red team, MEDIUM 7).
        let page = holdings_from_random(store, &peer, MAX_HAVE_BATCH)?;
        report.holders_recorded += refresh_released_page(store, client, &peer, page)?.1;
        if full.share_spent && wanting > 0 {
            release(store, client, report, placement, wanting)?;
        }
    }
    Ok(())
}

/// Have the host free what it holds of files that went into a private folder:
/// the account's key alone opens it.
pub(crate) fn let_go_of_private(
    store: &Store,
    client: &mut PeerClient,
    peer: &DeviceId,
) -> Result<()> {
    let apart = store.apart_with(peer, MAX_HAVE_BATCH)?;
    if apart.is_empty() {
        return Ok(());
    }
    if let Ok(Some(_)) = client.may_evict(store.owner(), apart.clone()) {
        // Marked, or not there at all, it is missing now. The others, on a day
        // whose share is spent, are asked for again.
        let gone = client.missing_chunks(store.owner(), apart)?;
        store.forget_holders(&gone, peer)?;
    }
    Ok(())
}

/// The ledger walk for a placed host, when due: per bucket, the chunks
/// recorded for it against its own summary.
///
/// The everyone walk hashes this device's whole bucket, which a host that
/// holds a share of the account never matches, so every due walk listed
/// every bucket. Hashing only what is *recorded* for the host makes the
/// ordinary answer "agree" again; a bucket that disagrees asks about those
/// records and nothing else (Rodin, MUST-FIX 3). No offers here: what the
/// host should take is the short queue's business.
fn due_walk(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    peer: &DeviceId,
    now: u64,
) -> Result<()> {
    if !store.ledger_walk_due(peer, now)? {
        return Ok(());
    }
    // A peer that cannot summarise is asked about every record instead,
    // which is still only this host's records.
    let theirs = client
        .chunk_summary(store.owner())
        .unwrap_or(None)
        .filter(|digests| digests.len() == summary::BUCKETS);
    for bucket in 0..=u8::MAX {
        let recorded = store.with_record(&bucket_chunks(store, bucket)?, peer)?;
        if recorded.is_empty() {
            continue;
        }
        let agrees = theirs.as_ref().is_some_and(|digests| {
            summary::bucket_digest(bucket, &recorded) == digests[usize::from(bucket)]
        });
        if agrees {
            report.holders_restamped += recorded.len();
            store.record_holders_at(&recorded, peer, now)?;
            continue;
        }
        for batch in recorded.chunks(MAX_HAVE_BATCH) {
            ask_only(store, client, report, batch, peer, now)?;
        }
    }
    store.note_ledger_walk(peer, now)?;
    Ok(())
}

/// One have/missing exchange that corrects the ledger and offers nothing.
fn ask_only(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    batch: &[ChunkId],
    peer: &DeviceId,
    now: u64,
) -> Result<()> {
    report.chunks_asked_about += batch.len();
    let missing = client.missing_chunks(store.owner(), batch.to_vec())?;
    store.forget_holders(&missing, peer)?;
    let lacking: std::collections::BTreeSet<&ChunkId> = missing.iter().collect();
    let held: Vec<ChunkId> = batch
        .iter()
        .filter(|chunk| !lacking.contains(chunk))
        .copied()
        .collect();
    report.holders_recorded += held.len();
    store.record_holders_at(&held, peer, now)?;
    Ok(())
}

/// One page of the short queue, from a random start: offer the peer its
/// share, then settle what that satisfied. Returns how many chunks wanted
/// this peer and are still not recorded on it.
fn short_round(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    placement: &Placement,
    full: &mut Full,
) -> Result<usize> {
    if full.yes {
        // Refused within FULL_RETRY: offering is bytes to be refused. The
        // round after the retry is the probe, as for everyone.
        return Ok(0);
    }
    let peer = client.peer_device();

    // Each chunk evaluated once here, and again only if this session gave
    // the peer a copy of it: re-evaluating every offer whatever happened
    // doubled the CPU of a session that moved nothing (red team, MEDIUM 6).
    let mut offer = Vec::new();
    let mut wanted = Vec::new();
    for (chunk, since) in short_page(store)? {
        if !store.has_chunk(&chunk) {
            continue; // released here: nothing to send
        }
        let evaluation = placement.evaluate(store, &chunk)?;
        if placement.offers(&peer, &evaluation, since) {
            offer.push(chunk);
        }
        if evaluation.want.hosts.contains(&peer) && evaluation.holders.binary_search(&peer).is_err()
        {
            wanted.push(chunk);
        }
    }
    if offer.is_empty() {
        return Ok(0);
    }

    let before = store.with_record(&offer, &peer)?;
    for batch in offer.chunks(MAX_HAVE_BATCH) {
        ask(store, client, report, batch, full)?;
    }

    let gained: Vec<ChunkId> = store
        .with_record(&offer, &peer)?
        .into_iter()
        .filter(|chunk| !before.contains(chunk))
        .collect();
    let mut settled = Vec::new();
    for chunk in &gained {
        if placement.evaluate(store, chunk)?.settled() {
            settled.push(*chunk);
        }
    }
    store.settle_short(&settled)?;

    let recorded = store.with_record(&wanted, &peer)?;
    Ok(wanted.len() - recorded.len())
}

/// Up to `limit` of the chunks recorded on `peer`, from a random point in
/// its audit order, wrapping, never one twice: a fixed start would read the
/// same head of a large host's records on every session and never reach
/// the rest.
fn holdings_from_random(store: &Store, peer: &DeviceId, limit: usize) -> Result<Vec<ChunkId>> {
    let mut cursor = [0u8; holders::AUDIT_TAG_LEN];
    getrandom::fill(&mut cursor)
        .map_err(|error| NetError::Refused(format!("no entropy for a records start: {error}")))?;
    let start = holders::device_cursor(peer, &cursor);
    let (mut page, next) = store.holdings_page(peer, Some(start.as_slice()), limit)?;
    if next.is_none() && page.len() < limit {
        let seen: std::collections::BTreeSet<ChunkId> = page.iter().copied().collect();
        let (wrapped, _) = store.holdings_page(peer, None, limit - page.len())?;
        page.extend(wrapped.into_iter().filter(|chunk| !seen.contains(chunk)));
    }
    Ok(page)
}

/// Files read, in sending order, for the queued chunks of the first ones.
const FILES_LOOKED_AT: usize = 4096;

/// Chunks of those files looked up in the queue at most per page: a head of
/// films already sent would otherwise cost millions of lookups for nothing.
const CHUNKS_LOOKED_AT: usize = 16_384;

/// How long the sending order is kept: read for each session and each pull,
/// it was the whole file table scanned and sorted every time (red team,
/// 2026-12-18). New files wait that long at most for their turn at the head.
const ORDER_KEPT_FOR: std::time::Duration = std::time::Duration::from_secs(600);

/// The sending order last read, per store, and when.
type Order = (
    std::path::PathBuf,
    std::time::Instant,
    std::sync::Arc<Vec<String>>,
);
static ORDER: std::sync::Mutex<Vec<Order>> = std::sync::Mutex::new(Vec::new());

fn sending_order(store: &Store) -> Result<std::sync::Arc<Vec<String>>> {
    let root = store.root();
    let mut kept = ORDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    kept.retain(|(_, at, _)| at.elapsed() < ORDER_KEPT_FOR);
    if let Some((_, _, order)) = kept.iter().find(|(at, _, _)| at == root) {
        return Ok(std::sync::Arc::clone(order));
    }
    let mut order = store.paths_in_sending_order()?;
    order.truncate(FILES_LOOKED_AT);
    let order = std::sync::Arc::new(order);
    kept.push((
        root.to_path_buf(),
        std::time::Instant::now(),
        std::sync::Arc::clone(&order),
    ));
    Ok(order)
}

/// Up to [`SHORT_PAGE`] queued chunks: [`queue_page`].
pub(crate) fn short_page(store: &Store) -> Result<Vec<(ChunkId, u64)>> {
    queue_page(store, SHORT_PAGE)
}

/// Up to `limit` queued chunks, never one twice. When the queue is longer
/// than that, half come from the files first in [`itsanas_store::sending`]'s
/// order (whole files, the newest first): the queue is in chunk order, which
/// belongs to no file, so a computer placing by measure had hardly a photo
/// whole on any host until its last chunk went. The other half, or all of a
/// short queue, from a random point, wrapping: a fixed start would starve the
/// tail whenever the queue is longer than a page.
fn queue_page(store: &Store, limit: usize) -> Result<Vec<(ChunkId, u64)>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let mut page = if store.short_count()? > limit as u64 {
        files_first(store, limit / 2)?
    } else {
        Vec::new()
    };
    let taken: std::collections::BTreeSet<ChunkId> = page.iter().map(|(chunk, _)| *chunk).collect();
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| NetError::Refused(format!("no entropy for a queue start: {error}")))?;
    let start = ChunkId::from_bytes(bytes);
    let rest = limit - page.len();
    let (mut random, next) = store.short_page(Some(&start), rest)?;
    if next.is_none() && random.len() < rest {
        let (wrapped, _) = store.short_page(None, rest - random.len())?;
        random.extend(wrapped.into_iter().take_while(|(chunk, _)| *chunk <= start));
    }
    page.extend(
        random
            .into_iter()
            .filter(|(chunk, _)| !taken.contains(chunk)),
    );
    Ok(page)
}

/// Up to `limit` queued chunks of the files first in sending order, looking
/// at [`FILES_LOOKED_AT`] files at most.
fn files_first(store: &Store, limit: usize) -> Result<Vec<(ChunkId, u64)>> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut looked = 0;
    for path in sending_order(store)?.iter() {
        if looked >= CHUNKS_LOOKED_AT || limit == 0 {
            break;
        }
        // Gone since the list was read: the random half covers it.
        let Ok(Some(entry)) = store.stat(path) else {
            continue;
        };
        looked += entry.chunks.len();
        let since = store.short_since_of(&entry.chunks)?;
        for (chunk, since) in entry.chunks.iter().zip(since) {
            if let Some(since) = since
                && seen.insert(*chunk)
            {
                out.push((*chunk, since));
                if out.len() == limit {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

/// §E: tell a host whose account share is full which of this account's
/// copies on it may go, so the chunks that want it can come in.
///
/// One page of its records, at most `wanting` (and one batch) released: room
/// for what is waiting, not a clear-out. The owner stops counting the copy at
/// once and queues the chunk, so a host that evicts, and one that does not,
/// both leave the ledger conservative.
fn release(
    store: &Store,
    client: &mut PeerClient,
    report: &mut PushReport,
    placement: &Placement,
    wanting: usize,
) -> Result<()> {
    let peer = client.peer_device();
    let now = placement.now();
    // A clock behind what the rings were written at reads every host as
    // recently seen, which is the evidence release trusts.
    if now / 3600 < store.latest_hour_written()? {
        return Ok(());
    }
    let limit = wanting.min(MAX_HAVE_BATCH);
    // From a random start, as every read of a host's records: the head of
    // its audit order would otherwise be the only part ever released.
    let page = holdings_from_random(store, &peer, MAX_HAVE_BATCH)?;
    let mut batch = Vec::new();
    for chunk in page {
        if batch.len() >= limit {
            break;
        }
        // Without a copy here, the remaining copies are all there is, and
        // this device could not put one back.
        if !store.has_chunk(&chunk) {
            continue;
        }
        if store
            .released_at(&chunk, &peer)?
            .is_some_and(|at| now.saturating_sub(at) < CONFIRMED_FOR)
        {
            continue;
        }
        if placement.release_choice(store, &chunk)? == Some(peer) {
            batch.push(chunk);
        }
    }
    if batch.is_empty() {
        return Ok(());
    }
    // `None` is a peer below protocol 10, never asked; a refusal is a host
    // that does not count this device as speaking for the account. Either
    // way nothing was marked and every record stands.
    let Ok(Some(_)) = client.may_evict(store.owner(), batch.clone()) else {
        return Ok(());
    };
    // The host answers how many it marked, not which: a day's quota spent
    // part-way leaves some unmarked, and this node cannot tell them apart.
    // Every record is still forgotten (the conservative direction), and every
    // chunk is noted released, so an unmarked one waits CONFIRMED_FOR before
    // it is asked again, rather than this node guessing which to retry; the
    // short queue re-places it meanwhile. Saying which needs a protocol
    // change (red team, HIGH 3, left as is).
    store.forget_holders(&batch, &peer)?;
    store.note_released(&batch, &peer, now)?;
    store.enqueue_short(&batch, now)?;
    report.released += batch.len();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
    use itsanas_store::ChunkerConfig;

    #[test]
    fn red_team_a_hosts_records_are_read_from_a_random_start_and_all_reached() {
        // Release and the released-chunk refresh read one page of a host's
        // records per session. From a fixed start, a host holding more than
        // a page would have only its first page ever released or refreshed.
        // Sabotage: start `holdings_from_random` at `None`.
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([3; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([4; 32])),
            ChunkerConfig::default(),
        )
        .expect("store");
        let host = DeviceId::from_bytes([9; 32]);
        let chunks: Vec<ChunkId> = (0..1024u16)
            .map(|index| {
                let mut bytes = [7u8; 32];
                bytes[..2].copy_from_slice(&index.to_be_bytes());
                ChunkId::from_bytes(bytes)
            })
            .collect();
        store.record_holders(&chunks, &host).expect("record");
        let page = 64;
        let mut reached = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let got = holdings_from_random(&store, &host, page).expect("page");
            assert_eq!(got.len(), page);
            assert_eq!(
                got.iter().collect::<std::collections::BTreeSet<_>>().len(),
                page,
                "a chunk twice in one page"
            );
            reached.extend(got);
        }
        assert!(
            reached.len() > chunks.len() / 2,
            "only {} of {} records ever read",
            reached.len(),
            chunks.len()
        );

        // Fewer records than a page: every one, once.
        let few = DeviceId::from_bytes([8; 32]);
        store.record_holders(&chunks[..5], &few).expect("record");
        let got = holdings_from_random(&store, &few, page).expect("page");
        assert_eq!(got.len(), 5);
    }

    /// A computer placing by measure sent from a random point of its queue:
    /// a library sent over weeks had hardly a file whole on any host. The
    /// file first in sending order is in the first page, whole. Sabotage:
    /// `files_first` returns nothing.
    #[test]
    fn red_team_a_long_queue_sends_the_newest_file_whole_first() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([3; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([4; 32])),
            ChunkerConfig::new(1024, 2048, 4096).expect("chunker"),
        )
        .expect("store");
        store.set_placement_measured(true).expect("arm");
        let noise = |seed: u64, len: usize| -> Vec<u8> {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            (0..len)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state.to_le_bytes()[0]
                })
                .collect()
        };
        for index in 0..8 {
            store
                .write_file(&format!("old/{index}.bin"), &noise(index, 64 << 10))
                .expect("write");
        }
        let newest = store
            .write_file("a/newest.jpg", &noise(99, 12 << 10))
            .expect("write")
            .chunks;
        assert!(
            newest.len() >= 3,
            "the file needs a few chunks: {}",
            newest.len()
        );
        let (live, _) = store.live_chunks_page(None, 10_000).expect("live");
        store.enqueue_short(&live, 1).expect("queue");
        let limit = 16;
        assert!(store.short_count().unwrap() > 8 * limit as u64);
        for _ in 0..5 {
            let page = queue_page(&store, limit).expect("page");
            assert!(page.len() <= limit);
            let ids: std::collections::BTreeSet<ChunkId> =
                page.iter().map(|(chunk, _)| *chunk).collect();
            assert_eq!(ids.len(), page.len(), "a chunk twice in one page");
            let missing = newest.iter().filter(|chunk| !ids.contains(chunk)).count();
            assert_eq!(
                missing, 0,
                "{missing} chunks of the newest file left for later"
            );
        }
    }
}
