//! Pulling a peer's log into this device: chain by chain, so one forged
//! chain costs that chain and never the call, and draining the vault.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use itsanas_crypto::{ChunkId, DeviceId, ObjectId, UserId};
use itsanas_store::{SegmentEnvelope, Store, Unapplied, Vault};
use itsanas_sync::{Checked, ChunkSource, Replay, SyncReport};

use crate::{
    error::{NetError, Result},
    protocol::{Head, MAX_SEGMENTS_PER_REQUEST},
    transport::PeerClient,
};

use super::fetching::kept;
use super::{RemoteChunks, Scope};

/// Fetch what the peer has from this user's *other* devices, and merge it.
///
/// # Errors
///
/// If the peer fails, or the store cannot be written.
pub fn pull(store: &Store, vault: &Vault, client: &mut PeerClient) -> Result<SyncReport> {
    pull_scoped(store, vault, client, Scope::Everything)
}

/// Fetch what the peer has from this user's *other* devices, and merge it, at
/// `scope`.
///
/// At [`Scope::Metadata`] the segments are still fetched, verified and kept, so
/// this node can relay them onwards and the next content round resumes instead
/// of starting over. Every operation whose chunks would have to be downloaded
/// comes back as `deferred`. Nothing is half-written: an operation is either
/// applied with its content or left for later, which is the same guarantee a
/// sleeping peer already gets.
///
/// Bring this node's vault up to date with what the peer knows, without
/// applying anything.
///
/// Kilobytes: signed log segments, not content. What it buys is the ability to
/// *decide* — `itsanas_store::catalogue` reads the vault, so after this a device
/// knows every file the account has, with its size and date, and can choose
/// which ones are worth its remaining room before spending a byte of it on
/// content.
///
/// Returns the segments newly fetched in this call; none of a history longer
/// than a page, which is read from the vault instead of held in memory.
///
/// # Errors
///
/// If the peer fails, or the vault cannot be written.
pub fn refresh(
    store: &Store,
    vault: &Vault,
    client: &mut PeerClient,
) -> Result<Vec<SegmentEnvelope>> {
    refresh_chains(store, vault, client, Tolerate::Nothing).map(|came| came.fetched)
}

/// [`refresh`], leaving out a device chain the peer served forged instead of
/// failing the call. The report has how much of the logs came and is still to
/// come, and nothing else; the devices left out are named beside it.
///
/// For a round that goes on to fetch what it chose: one forged chain must not
/// stop it learning the others.
///
/// # Errors
///
/// If the peer fails, or the vault cannot be written.
pub fn refresh_tolerant(
    store: &Store,
    vault: &Vault,
    client: &mut PeerClient,
) -> Result<(SyncReport, BTreeSet<DeviceId>)> {
    let came = refresh_chains(store, vault, client, Tolerate::RefusedChains)?;
    let report = SyncReport {
        segments_read: came.read,
        segments_unread: unread(store, vault)?,
        ..SyncReport::default()
    };
    Ok((report, came.refused))
}

/// How many segments of long logs are still to come before anything of the
/// logs is applied ([`Store::still_reading`]).
fn unread(store: &Store, vault: &Vault) -> Result<u64> {
    let rest = store.still_reading(vault, itsanas_store::now_unix())?;
    Ok(rest.iter().map(|(_, have, said)| said - have).sum())
}

/// Whether a segment that fails its checks ends the call or only its chain.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tolerate {
    /// Any refusal is an error, as [`refresh`] has always answered.
    Nothing,
    /// A refused segment drops the rest of that device's chain for this call;
    /// the other devices' chains are still taken. See [`pull_scoped`].
    RefusedChains,
}

/// How long one session reads logs. The rest comes in the next one, and leaves
/// this one time for contents ([`PEER_SESSION_BUDGET`](crate::PEER_SESSION_BUDGET)).
const READING_FOR: Duration = Duration::from_secs(120);

/// How much of the logs one session takes, in bytes: twenty thousand photos
/// are 40 MB. The device that wrote a chain can make it endless.
const READING_BYTES: usize = 256 << 20;

/// The chains kept of devices this account never claimed: a sibling's comes
/// before its claim now and then, and any number of keys can sign one.
const STRANGE_CHAINS: usize = 32;

/// How much of each is kept until its claim comes.
const STRANGE_BYTES: usize = 1 << 20;

/// What is left of a session's reading.
struct Allowance {
    until: Instant,
    bytes: usize,
}

impl Allowance {
    fn is_over(&self) -> bool {
        self.bytes == 0 || Instant::now() >= self.until
    }
}

/// What [`refresh_chains`] brought.
#[derive(Default)]
struct Came {
    /// The segments, unless there were more than a page of them.
    fetched: Vec<SegmentEnvelope>,
    /// How many there were.
    read: usize,
    /// The devices whose chain was refused part-way.
    refused: BTreeSet<DeviceId>,
}

/// [`refresh`], also returning the devices whose chain was refused part-way.
fn refresh_chains(
    store: &Store,
    vault: &Vault,
    client: &mut PeerClient,
    tolerate: Tolerate,
) -> Result<Came> {
    let owner = store.owner();
    let mut allowance = Allowance {
        until: Instant::now() + READING_FOR,
        bytes: READING_BYTES,
    };
    let heads = client.heads(owner)?;
    say_up_to_date(vault, client, owner, &heads)?;
    read_heads(
        store,
        vault,
        &heads,
        tolerate,
        &mut allowance,
        |device, after| client.segments(owner, device, after, MAX_SEGMENTS_PER_REQUEST),
    )
}

/// Tell the peer that all of its own log is here, when it is: by asking for what
/// comes after its end, which is nothing. A machine that reaches nobody itself
/// seals what it writes once its log was compared, and learns it from who asks.
fn say_up_to_date(
    vault: &Vault,
    client: &mut PeerClient,
    owner: UserId,
    heads: &[Head],
) -> Result<()> {
    let peer = client.peer_device();
    let Some(its) = heads.iter().find(|head| head.device == peer) else {
        return Ok(());
    };
    let mut held = vault.heads_for(owner)?.into_iter();
    if held.any(|(device, head, _)| device == peer && head == its.head) {
        client.segments(owner, peer, Some(its.head), 1)?;
    }
    Ok(())
}

/// Bring the vault to `heads`, a peer's word, asking `ask` for a page of one
/// device's chain past a segment.
///
/// As many pages as it takes: at one a session, a machine restored from nothing
/// read a log of 20,000 segments in eighty rounds, and showed the files deleted
/// in it as they came. The peer's word is only a word: each page must bring the
/// next segments of the chain, signed by its device, or it is the last.
fn read_heads(
    store: &Store,
    vault: &Vault,
    heads: &[Head],
    tolerate: Tolerate,
    allowance: &mut Allowance,
    mut ask: impl FnMut(DeviceId, Option<ObjectId>) -> Result<Vec<SegmentEnvelope>>,
) -> Result<Came> {
    let mut held: BTreeMap<DeviceId, (ObjectId, u64)> = vault
        .heads_for(store.owner())?
        .into_iter()
        .map(|(device, head, length)| (device, (head, length)))
        .collect();
    let mut came = Came::default();
    // What was awaited before this session, and what this peer says there is.
    let mut awaited: BTreeMap<DeviceId, u64> = store
        .still_reading(vault, itsanas_store::now_unix())?
        .into_iter()
        .map(|(device, _, said)| (device, said))
        .collect();
    let before = awaited.clone();
    let mut missing = 0_u64;
    let mut chains = Vec::new();
    let mut strange = 0;
    for device in held.keys() {
        strange += usize::from(store.reads_until(device)?.is_none());
    }
    for head in heads {
        let had = held.get(&head.device);
        if head.device == store.device_id() || had.is_some_and(|(at, _)| *at == head.head) {
            // This device's own, or already current. Nothing to ask for.
            continue;
        }
        // A page, and no more, of a chain that is applied to nothing: any
        // device key can sign one, as long as it likes.
        let until = store.reads_until(&head.device)?;
        // A withdrawn device's log, up to where it was withdrawn.
        let length = head.length.min(until.unwrap_or(u64::MAX));
        let here = had.map_or(0, |(_, length)| *length);
        if until.is_some_and(|until| until < u64::MAX && here >= length) {
            continue;
        }
        let ours = until.is_some();
        if !ours {
            // One begun is not gone on with: what is here says enough of a
            // chain that is applied to nothing.
            if had.is_some() || strange >= STRANGE_CHAINS {
                continue;
            }
            strange += 1;
        }
        let more = length.saturating_sub(here);
        if ours && more > 0 {
            missing = missing.saturating_add(more);
            let said = awaited.entry(head.device).or_default();
            *said = length.max(*said);
        }
        chains.push((Head { length, ..*head }, until));
    }
    let long = missing > u64::from(MAX_SEGMENTS_PER_REQUEST);
    let note = |awaited: &BTreeMap<DeviceId, u64>| {
        let rows: Vec<_> = awaited.iter().map(|(at, said)| (*at, *said)).collect();
        store.note_reading(&rows, itsanas_store::now_unix())
    };

    let mut stopped = BTreeSet::new();
    for (head, until) in chains {
        let ours = until.is_some();
        loop {
            if long && ours && allowance.is_over() {
                stopped.insert(head.device);
                break;
            }
            let after = held.get(&head.device).map(|(at, _)| *at);
            let mut page = ask(head.device, after)?;
            // What was not asked for is not taken.
            let asked =
                |one: &SegmentEnvelope| one.device == head.device && one.owner == store.owner();
            page.truncate(page.iter().take_while(|one| asked(one)).count());
            let here = held.get(&head.device).map_or(0, |(_, length)| *length);
            cut(&mut page, until.map(|until| until.saturating_sub(here)));
            let size: usize = page.iter().map(|one| one.sealed_body.len()).sum();
            allowance.bytes = allowance.bytes.saturating_sub(size);
            let (kept, new, was_refused) = keep_chain(vault, page, tolerate)?;
            if was_refused {
                came.refused.insert(head.device);
            }
            let Some(last) = kept.last().filter(|_| new > 0) else {
                break;
            };
            let length = here + new as u64;
            held.insert(head.device, (last.segment_id, length));
            came.read += new;
            if until.is_some_and(|until| until < u64::MAX) {
                store.note_log_read(vault, &head.device)?;
            }
            if long {
                // The next page may never come: said before it is asked for.
                note(&awaited)?;
            } else {
                came.fetched.extend(kept);
            }
            if was_refused || !ours || length >= head.length {
                break;
            }
        }
    }
    if long && came.read > 0 {
        // A chain this peer has no more of is not awaited on its word alone.
        awaited.retain(|device, _| before.contains_key(device) || stopped.contains(device));
        note(&awaited)?;
    }
    Ok(came)
}

/// Cut `page` to the `most` segments wanted of an account's log, or, `None`, to
/// the bytes kept of one that is applied to nothing.
fn cut(page: &mut Vec<SegmentEnvelope>, most: Option<u64>) {
    if let Some(most) = most {
        page.truncate(usize::try_from(most).unwrap_or(usize::MAX));
        return;
    }
    let mut room = STRANGE_BYTES;
    let fits = |one: &&SegmentEnvelope| {
        let left = room.checked_sub(one.sealed_body.len());
        room = left.unwrap_or(0);
        left.is_some()
    };
    page.truncate(page.iter().take_while(fits).count());
}

/// Put one device's segments into the vault, oldest first, and answer those it
/// holds, how many are new, and whether one was refused.
///
/// Retained so this node can relay them onwards, and so the next pull has a
/// resume point. `put_segments` verifies each signature and refuses a chain
/// with a hole. Under [`Tolerate::RefusedChains`] that refusal keeps the prefix
/// already taken, drops the rest of this chain, and says so; anything else
/// (the vault's own disk failing) is still an error.
fn keep_chain(
    vault: &Vault,
    mut segments: Vec<SegmentEnvelope>,
    tolerate: Tolerate,
) -> Result<(Vec<SegmentEnvelope>, usize, bool)> {
    let (new, refusal) = vault.put_segments(&segments)?;
    let Some((at, error)) = refusal else {
        return Ok((segments, new, false));
    };
    if tolerate == Tolerate::Nothing {
        return Err(error.into());
    }
    segments.truncate(at);
    Ok((segments, new, true))
}

/// This machine's own chain, as a peer holds it.
pub(super) enum OwnChain {
    /// Nothing to learn: it holds no more than is here, or what it serves is
    /// not signed by this key (a peer that lies proves nothing).
    Known,
    /// It holds this segment where another is here, both signed by this key: a
    /// fork, so another disk with the same identity.
    Forked(Box<SegmentEnvelope>),
    /// It holds all that is here and these after it: this disk was put back to
    /// an older copy, which is behind, not forked.
    Longer(Vec<SegmentEnvelope>),
}

/// Compare `chain`, this machine's own, with what `client` holds of it.
pub(super) fn own_chain_at(
    client: &mut PeerClient,
    owner: UserId,
    mine: DeviceId,
    chain: &[SegmentEnvelope],
) -> Result<OwnChain> {
    let mut after = None;
    let mut index = 0usize;
    let mut rest = Vec::new();
    let mut room = READING_BYTES;
    // Bounded: a chain of a million segments is walked no further.
    for _ in 0..4096 {
        let page = client.segments(owner, mine, after, MAX_SEGMENTS_PER_REQUEST)?;
        // A short page is not the end: a host stops a page at a frame's worth
        // of bytes. Only an empty one is.
        let Some(last) = page.last().map(|envelope| envelope.segment_id) else {
            break;
        };
        for envelope in page {
            if envelope.device != mine || envelope.verify_signature().is_err() {
                return Ok(OwnChain::Known);
            }
            match chain.get(index) {
                Some(own) if own.segment_id == envelope.segment_id => {}
                Some(_) => return Ok(OwnChain::Forked(Box::new(envelope))),
                None => {
                    // What is left comes at the next session.
                    let Some(left) = room.checked_sub(envelope.sealed_body.len()) else {
                        return Ok(OwnChain::Longer(rest));
                    };
                    room = left;
                    rest.push(envelope);
                }
            }
            index += 1;
        }
        after = Some(last);
    }
    Ok(if rest.is_empty() {
        OwnChain::Known
    } else {
        OwnChain::Longer(rest)
    })
}

/// Apply `segments` one device chain at a time, leaving out a chain that does
/// not verify instead of failing the whole call.
///
/// # Why per chain
///
/// `apply_segments` answers the first chain that fails with an error for the
/// whole call. A host -- or any stranger with a free device key, since
/// `put_segment` checks a signature and not membership of the account -- could
/// then serve one segment that fails, and stop every honest chain it also serves
/// from being applied, round after round, because the segment is kept in the
/// vault and replayed. So each chain is read here on its own ([`Checked`]), and
/// one that fails is counted in `refused_chains` and skipped, whole.
///
/// One segment is in memory at a time, checked and opened once: a restore read
/// every log twice, and held them all sealed beside what was in them.
///
/// Errors while *applying* a chain that verified -- a disk, a chunk source --
/// still end the call, as before: those are not a host's word to refuse.
///
/// # Not this device's own chain
///
/// Only another device's chain is refused and skipped. This device's own
/// chain is signed by its own key, so no stranger can put one in its place:
/// when it fails to open, this disk or this key has gone wrong, and
/// `catalogue` answers that with an error for the same reason. Refusing it
/// quietly would name this device as a stranger and tell its owner to wait
/// for an honest copy of their own work. Under `Replay::OthersOnly` the engine
/// skips it unread, so it is left out here before being checked.
pub(super) fn apply_per_chain(
    store: &Store,
    chains: Chains<'_>,
    source: &dyn ChunkSource,
    refused: &mut BTreeSet<DeviceId>,
    replay: itsanas_sync::Replay,
) -> itsanas_sync::Result<SyncReport> {
    let mine = store.device_id();
    let mut unrostered = 0;
    // In one call, every chain that verified: an edit made on one machine
    // supersedes an older version written on another, and the engine applies
    // the older one last, without fetching it (`superseded_upserts`).
    let mut checked = Checked::default();
    for (device, chain) in chains.by_device() {
        if device == mine && replay == itsanas_sync::Replay::OthersOnly {
            continue;
        }
        let refusal = match chain {
            Chain::InVault(vault, length) => {
                // Asked again: the device may have been withdrawn since these
                // were counted, while the logs before it were read.
                let mut left = store.admitted(vault, &device)?.min(length);
                if left == 0 {
                    unrostered += 1;
                    continue;
                }
                checked.take(store, device, |visit| {
                    vault.each_segment(store.owner(), device, |envelope| {
                        left -= 1;
                        visit(envelope) && left > 0
                    })
                })?
            }
            Chain::Came(mut chain) => {
                // A withdrawn device's stops where it was withdrawn.
                if !store.cut_at_its_end(&device, &mut chain)? {
                    unrostered += 1;
                    continue;
                }
                checked.take_all(store, device, chain)?
            }
        };
        match refusal {
            // Strict: the fault is this machine's, and its owner's to see.
            Some(error) if device == mine => return Err(error.into()),
            Some(_) => {
                refused.insert(device);
            }
            None => {}
        }
    }
    let (mut report, _) = itsanas_sync::apply_checked(store, checked, source, replay)?;
    report.unrostered_chains += unrostered;
    Ok(report)
}

/// What a replay reads: chains of the vault, and segments in memory.
pub(super) struct Chains<'a> {
    pub(super) vault: &'a Vault,
    /// Each device, and how many of its segments, from the first.
    pub(super) here: Vec<(DeviceId, u64)>,
    pub(super) came: Vec<SegmentEnvelope>,
}

enum Chain<'a> {
    InVault(&'a Vault, u64),
    Came(Vec<SegmentEnvelope>),
}

impl<'a> Chains<'a> {
    pub(super) const fn is_empty(&self) -> bool {
        self.here.is_empty() && self.came.is_empty()
    }

    /// In the order of the devices' ids, so that two machines given the same
    /// apply it in the same order.
    fn by_device(self) -> BTreeMap<DeviceId, Chain<'a>> {
        let mut came: BTreeMap<DeviceId, Vec<SegmentEnvelope>> = BTreeMap::new();
        for envelope in self.came {
            came.entry(envelope.device).or_default().push(envelope);
        }
        let came = came
            .into_iter()
            .map(|(device, chain)| (device, Chain::Came(chain)));
        let here = self.here.into_iter();
        here.map(|(device, length)| (device, Chain::InVault(self.vault, length)))
            .chain(came)
            .collect()
    }
}

/// Fetch and merge everything the peer has, at `scope`.
///
/// A deferred operation writes no index entry, so `Store::list` does not report
/// it. [`catalogue`](mod@itsanas_store::catalogue) is what shows it anyway: it derives the
/// account's whole file list from the vault's segments, marking what this device
/// has not downloaded, and [`fetch_only`](super::fetch_only) brings one down on demand.
///
/// A device that cannot hold its whole account does not call this: it decides
/// what belongs on it and calls [`fetch_only`](super::fetch_only). The two used to be one function
/// with a byte budget, which stopped downloading when the allowance ran out and
/// so kept whatever the log happened to replay first -- a limit on the quantity
/// with no say over the choice.
///
/// # Errors
///
/// If the peer fails, or the store cannot be written.
pub fn pull_scoped(
    store: &Store,
    vault: &Vault,
    client: &mut PeerClient,
    scope: Scope,
) -> Result<SyncReport> {
    // A refused chain is left out, not fatal: see `apply_per_chain`. The set
    // spans both stages so one device is counted once.
    let Came {
        fetched,
        read,
        mut refused,
    } = refresh_chains(store, vault, client, Tolerate::RefusedChains)?;
    let segments_unread = unread(store, vault)?;
    if segments_unread > 0 {
        let mut report = SyncReport {
            segments_read: read,
            segments_unread,
            ..SyncReport::default()
        };
        report.note_refused(&refused);
        return Ok(report);
    }

    // A round that can move content applies from the **vault**, not from what
    // this round happened to fetch.
    //
    // The vault holds every segment fetched above, in order, and also what an
    // earlier round deferred: the "device holding the chunks was asleep" case.
    // Those segments were kept, so the next pull sees the head as current and
    // asks for nothing; applied from what it fetched, a file that could not be
    // downloaded the first time never was.
    //
    // Only when something is outstanding, or every round costs the whole
    // history times the number of peers: see `Store::unapplied`. A refused
    // chain is never marked, so it is looked at, and reported, on every
    // content round; so is one off the roster, applied once admitted.
    //
    // Metadata rounds never replay. They could not complete anything anyway,
    // and walking a whole chain to defer it again is work for nothing.
    let freed = itsanas_store::freed::list(store.root());
    let mut replay = Replay::OthersOnly;
    let mut own = 0;
    let mut chains = Chains {
        vault,
        here: Vec::new(),
        came: Vec::new(),
    };
    let outstanding = if scope.moves_content() {
        drop(fetched);
        let mut found = store.unapplied(vault, &freed)?;
        chains.here = std::mem::take(&mut found.chains);
        if store.own_log_unread()? {
            // This device's own word, from before its disk was put back to an
            // older image: beside all the others', since which version has a
            // path is told from every log at once.
            replay = Replay::IncludingOwn;
            if chains.here.is_empty() {
                chains.here = super::fetching::others_logs(store, vault)?.0;
            }
            (chains.came, own) = store.log_to_read()?;
        }
        found
    } else {
        chains.came = fetched;
        Unapplied::default()
    };

    if chains.is_empty() {
        let mut report = SyncReport {
            segments_read: read,
            unrostered_chains: outstanding.unrostered,
            ..SyncReport::default()
        };
        report.note_refused(&refused);
        return Ok(report);
    }

    let (outcome, served) = if scope.moves_content() {
        let source = RemoteChunks {
            client: RefCell::new(client),
            served: RefCell::new(Vec::new()),
            freed,
        };
        let outcome = apply_per_chain(store, chains, &source, &mut refused, replay);
        let served = kept(store, source.served.into_inner());
        (outcome, served)
    } else {
        (
            apply_per_chain(
                store,
                chains,
                &itsanas_sync::EmptySource,
                &mut refused,
                Replay::OthersOnly,
            ),
            Vec::new(),
        )
    };

    // Before the `?`. A peer that served the bytes held them, whether or not
    // the merge that asked for them then went wrong, and throwing that away
    // because of an unrelated failure would leave the ledger understating
    // replication — which is the direction that hides a real shortage.
    super::fetching::note_served(store, client, &served)?;

    let mut report = outcome.map_err(|error| NetError::Refused(error.to_string()))?;
    report.segments_read = read;
    report.unrostered_chains += outstanding.unrostered;
    report.note_refused(&refused);

    if scope.moves_content() {
        note_finished((store, vault), &outstanding, &report, &refused)?;
        if replay == Replay::IncludingOwn && report.deferred == 0 {
            store.note_own_log_read(own)?;
        }
    }

    Ok(report)
}

/// Mark `replayed` as applied when the replay finished everything. One deferral
/// and the markers stay where they are, so the next content round replays. A
/// file this device left out is no deferral: which ones they are is recorded
/// with the markers, and a round that leaves out others replays.
fn note_finished(
    (store, vault): (&Store, &Vault),
    replayed: &Unapplied,
    report: &SyncReport,
    refused: &BTreeSet<DeviceId>,
) -> Result<()> {
    // Before anything more goes to a host the account no longer allows.
    itsanas_store::countries::hold(store, vault)?;
    if report.deferred == 0 {
        store.note_applied(replayed, refused)?;
    }
    Ok(())
}

/// Apply this user's own segments that peers have pushed into the vault.
///
/// A push puts segments and chunks into the *receiving* node's vault, where
/// they sit ready to be relayed. Nothing else picks them up: only [`pull`]
/// applies segments to the local store, and a node that never dials anybody
/// never pulls. Without this, a node that only ever accepts connections stays
/// permanently ignorant of the very data it is holding.
///
/// That is not a corner case. Any device behind NAT can push and cannot be
/// dialled, so for its peers this is the *only* way its work arrives.
///
/// Chunks come from the vault, not the network: a peer that pushed a segment
/// pushed the chunks with it, so nothing here needs anyone to be online.
///
/// Files freed here stay freed. A device with a limit calls
/// [`drain_vault_without`] instead.
///
/// # Errors
///
/// If the vault cannot be read, or the store cannot be written.
pub fn drain_vault(store: &Store, vault: &Vault) -> Result<SyncReport> {
    drain_vault_without(store, vault, &itsanas_store::freed::list(store.root()))
}

/// [`drain_vault`], leaving the files of `left` that are not here where they
/// are.
///
/// A file this device let go of is still in its vault when a peer pushed it
/// there. Drained without this, it came back before the next round, which let
/// it go again: the same files in and out of the folder for ever.
///
/// # Errors
///
/// If the vault cannot be read, or the store cannot be written.
pub fn drain_vault_without(
    store: &Store,
    vault: &Vault,
    left: &BTreeSet<String>,
) -> Result<SyncReport> {
    let owner = store.owner();
    let segments_unread = unread(store, vault)?;
    if segments_unread > 0 {
        return Ok(SyncReport {
            segments_unread,
            ..SyncReport::default()
        });
    }
    let mut outstanding = store.unapplied(vault, left)?;
    let chains = Chains {
        vault,
        here: std::mem::take(&mut outstanding.chains),
        came: Vec::new(),
    };
    if chains.is_empty() {
        return Ok(SyncReport {
            unrostered_chains: outstanding.unrostered,
            ..SyncReport::default()
        });
    }

    // Per chain, as `pull_scoped`: anyone with a device key can push a forged
    // segment here, and as one batch it failed every drain for good.
    let source = VaultChunks { vault, owner, left };
    let mut refused = BTreeSet::new();
    let mut report = apply_per_chain(store, chains, &source, &mut refused, Replay::OthersOnly)
        .map_err(|error| NetError::Refused(error.to_string()))?;
    report.unrostered_chains += outstanding.unrostered;
    report.note_refused(&refused);

    note_finished((store, vault), &outstanding, &report, &refused)?;
    if report.changed_anything() {
        keep_once(store, vault)?;
    }
    Ok(report)
}

/// Let the vault go of what the store has too, of this account: what a sibling
/// pushed is here in the files it made, and served from there. Kept in both, a
/// phone's library took twice its size on the computer it went to.
fn keep_once(store: &Store, vault: &Vault) -> Result<()> {
    let owner = store.owner();
    for some in vault.chunks_for(owner)?.chunks(64) {
        store.with_those_kept(some, |kept| vault.remove_chunks(owner, kept).map(drop))?;
    }
    Ok(())
}

/// Serves chunks out of the local vault.
struct VaultChunks<'a> {
    vault: &'a Vault,
    owner: UserId,
    left: &'a BTreeSet<String>,
}

impl ChunkSource for VaultChunks<'_> {
    fn leaves_out(&self, path: &str) -> bool {
        self.left.contains(path)
    }

    fn fetch(&self, owner: UserId, address: &ChunkId) -> itsanas_sync::Result<Option<Vec<u8>>> {
        if owner != self.owner {
            return Ok(None);
        }
        self.vault
            .get_chunk(owner, address)
            .map_err(|error| itsanas_sync::SyncError::Source(error.to_string()))
    }
}

#[cfg(test)]
mod reading_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Three genuine segments on one chain, signed by `seed`'s device.
    fn a_chain(seed: u8) -> Vec<SegmentEnvelope> {
        use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
        use itsanas_store::{LogEntry, Operation, VersionVector};

        let user = UserKeys::derive(&MasterSecret::from_bytes([0xC2; 32]));
        let device = DeviceKeys::from_seed(&SecretBytes::new([seed; 32]));
        let mut previous = None;
        (1..=3)
            .map(|sequence| {
                let entry = LogEntry {
                    sequence,
                    recorded_unix: 0,
                    operation: Operation::Remove {
                        path: format!("gone-{sequence}"),
                        version: VersionVector::default(),
                    },
                };
                let envelope = SegmentEnvelope::create(
                    user.oplog_root(),
                    user.user_id(),
                    &device,
                    previous,
                    vec![entry],
                )
                .expect("segment");
                previous = Some(envelope.segment_id);
                envelope
            })
            .collect()
    }

    #[test]
    fn red_team_a_host_serving_a_forged_segment_loses_that_chain_not_the_call() {
        // THE ATTACK, at the first door a pull opens: a host whose code serves
        // a tampered segment in the middle of one device's chain. `put_segment`
        // refuses it, and that refusal used to end `refresh` with an error, so
        // the chains of every other device the host also served were never
        // taken. A modified host is not something the honest test server can
        // play, so this checks the per-chain step directly.
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = Vault::open(dir.path().join("vault")).expect("vault");

        let mut chain = a_chain(0x31);
        chain[1].sealed_body[0] ^= 0xFF;

        let (kept, _, refused) =
            keep_chain(&vault, chain.clone(), Tolerate::RefusedChains).expect(concat!(
                "one forged segment ended the whole refresh: every other device's ",
                "chain on this host is stalled behind it"
            ));
        assert!(refused, "the forged chain was taken silently, not reported");
        assert_eq!(
            kept,
            vec![chain[0].clone()],
            "the genuine prefix before the forgery should be kept, nothing after it"
        );

        // And the strict door `refresh` keeps for its other callers still says no.
        let other = tempfile::tempdir().expect("temp dir");
        let strict = Vault::open(other.path().join("vault")).expect("vault");
        assert!(keep_chain(&strict, chain, Tolerate::Nothing).is_err());
    }

    /// This device's own chain failing to open is an error, never a refusal.
    ///
    /// Signed by this device's own key, so no stranger put it there: it is
    /// this disk or this key gone wrong. Refused like a stranger's, `itsanas
    /// get` "succeeded", named this device as the refused one and told its
    /// owner to wait for an honest copy of their own work. Sabotage: drop the
    /// strict block for `device == mine` in `apply_per_chain` -- the replay
    /// then answers `Ok` with this device in `refused`; drop only its
    /// `OthersOnly` skip -- a pull that never replays this chain fails on it.
    #[test]
    fn this_devices_own_chain_failing_to_open_is_an_error_not_a_refusal() {
        use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
        use itsanas_store::{LogEntry, Operation, VersionVector};

        let dir = tempfile::tempdir().expect("temp dir");
        let user = UserKeys::derive(&MasterSecret::from_bytes([0xB9; 32]));
        let owner = user.user_id();
        let store = Store::open_for_testing(
            dir.path(),
            user,
            DeviceKeys::from_seed(&SecretBytes::new([0xBA; 32])),
            itsanas_store::ChunkerConfig::default(),
        )
        .expect("store");
        // This device's key, a body sealed under a root that is not the
        // account's: what a damaged own segment looks like to `open_segment`.
        let wrong_root = UserKeys::derive(&MasterSecret::from_bytes([0xBB; 32]));
        let unopenable = SegmentEnvelope::create(
            wrong_root.oplog_root(),
            owner,
            &DeviceKeys::from_seed(&SecretBytes::new([0xBA; 32])),
            None,
            vec![LogEntry {
                sequence: 1,
                recorded_unix: 0,
                operation: Operation::Remove {
                    path: "mine.txt".to_owned(),
                    version: VersionVector::default(),
                },
            }],
        )
        .expect("segment");
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        let own = || Chains {
            vault: &vault,
            here: Vec::new(),
            came: vec![unopenable.clone()],
        };

        let mut refused = BTreeSet::new();
        let replayed = apply_per_chain(
            &store,
            own(),
            &itsanas_sync::EmptySource,
            &mut refused,
            itsanas_sync::Replay::IncludingOwn,
        );
        assert!(
            replayed.is_err(),
            "this device's own chain failed to open and the fetch still succeeded: the \
             owner is told to wait for an honest copy of their own work, not that their \
             disk or key is failing"
        );
        assert!(
            refused.is_empty(),
            "this device named itself as a refused stranger: {refused:?}"
        );

        let pulled = apply_per_chain(
            &store,
            own(),
            &itsanas_sync::EmptySource,
            &mut refused,
            itsanas_sync::Replay::OthersOnly,
        );
        assert!(
            pulled.is_ok() && refused.is_empty(),
            "a round that never replays this device's own chain failed or refused on it \
             ({pulled:?}, {refused:?}): every pull would stop on a chain it does not read"
        );
    }

    /// THE ATTACK: a stolen machine is withdrawn while a replay reads the logs
    /// before its own, counted already. Sabotage: read as many as were counted.
    #[test]
    fn red_team_a_device_withdrawn_while_a_replay_reads_is_not_applied() {
        use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

        let dir = tempfile::tempdir().expect("temp dir");
        let open = |name: &str, seed: u8| {
            Store::open_for_testing(
                dir.path().join(name),
                UserKeys::derive(&MasterSecret::from_bytes([0xBC; 32])),
                DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
                itsanas_store::ChunkerConfig::default(),
            )
            .expect("store")
        };
        let (here, stolen) = (open("here", 0xBD), open("stolen", 0xBE));
        let thief = stolen.device_id();
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        here.admit_member(&here.device_id(), false).expect("roster");
        here.admit_member(&thief, false).expect("roster");
        let seal = |name: &str| {
            stolen.write_file(name, b"").expect("write");
            let segment = stolen.flush_segment().expect("flush").expect("one");
            vault.put_segment(&segment).expect("put");
        };
        seal("before.txt");
        here.withdraw(Some(&vault), &thief, &[], 1, true)
            .expect("withdraw");
        seal("after.txt");
        let counted = Chains {
            vault: &vault,
            here: vec![(thief, 2)],
            came: Vec::new(),
        };
        let mut refused = BTreeSet::new();
        let source = itsanas_sync::EmptySource;
        apply_per_chain(&here, counted, &source, &mut refused, Replay::OthersOnly).expect("replay");
        assert_eq!(here.list().expect("list"), ["before.txt"]);
    }
}
