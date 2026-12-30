//! Which devices are known to hold each chunk.
//!
//! # Why the owner records this instead of deriving it
//!
//! The original design had a coordinator publish a signed **node-set epoch** so
//! that every peer computed the same rendezvous placement "without an agreement
//! protocol". That phrasing hid the problem: requiring every peer to hold the
//! same membership list *is* an agreement protocol, run by decree.
//!
//! It is also unnecessary here, and noticing why is the point. A global content
//! store — IPFS, a DHT — has to answer "who holds this block?" for an arbitrary
//! asker, and that needs agreement about the keyspace. **ITSaNAS never asks that
//! question.** Every chunk belongs to exactly one user, who already keeps an
//! operation log of their own chunks. An owner who knows what they stored can
//! simply write down where they put it.
//!
//! So this table is the replacement for the node-set epoch, and it is strictly
//! smaller: no consensus, no signed membership, no epoch to pin, and nothing
//! that stops working when the coordinator does. [`docs/DESIGN.md`] §8 carries
//! the full argument.
//!
//! # The ledger is other people; this device is counted separately
//!
//! The table holds **remote** acknowledgements only. This device's own copy is
//! not in it, because it is not an acknowledgement — it is a file on this disk,
//! and the authority on whether it is there is the disk.
//!
//! That leaves one place where the two have to be added up, and it is named so
//! that nobody has to remember: [`Index::under_replicated`] takes a target that
//! **counts this device**, so a target of three asks for two remote holders. A
//! separate [`Index::remote_holders`] returns the ledger as it is.
//!
//! The alternative — an implicit `+1` scattered across call sites — is exactly
//! the unwritten rule that produces a repair loop quietly targeting one replica
//! too few, and being wrong in a direction nothing reports.
//!
//! # What a record means, and what it does not
//!
//! A record means: this device sent the chunk to that device, and that device
//! said it accepted it. It is evidence, not proof. A host that accepted a chunk
//! and then deleted it still has a record here until a storage challenge fails
//! and [`Index::forget_holder`] is called.
//!
//! That is the honest position and it is why challenges exist. A ledger of
//! acknowledgements is worth having anyway: without one there is nothing to
//! challenge, because nothing knows who to ask.
//!
//! [`docs/DESIGN.md`]: https://github.com/SigSegGit/itsanas/blob/main/docs/DESIGN.md

use itsanas_crypto::{ChunkId, DeviceId, ID_LEN, SymmetricKey, UserId};

#[allow(unused_imports)] // Referenced only from documentation links.
use crate::index::Index;

/// Bytes in a holder key: the chunk, then the device.
pub const HOLDER_KEY_LEN: usize = ID_LEN * 2;

/// The composite key for one (chunk, device) pair.
///
/// Chunk first so that every holder of one chunk is a contiguous range, which
/// is what makes "who holds this?" a range scan rather than a full table walk.
#[must_use]
pub fn key(chunk: &ChunkId, device: &DeviceId) -> [u8; HOLDER_KEY_LEN] {
    let mut out = [0u8; HOLDER_KEY_LEN];
    out[..ID_LEN].copy_from_slice(chunk.as_bytes());
    out[ID_LEN..].copy_from_slice(device.as_bytes());
    out
}

/// The device half of a holder key.
///
/// `None` when the slice is not a holder key at all, which a caller reading a
/// range it built itself should never see -- and which is still worth
/// answering rather than panicking on, because a corrupt row is a thing that
/// happens to databases and is not worth taking a node down for.
#[must_use]
pub fn device_from_key(key: &[u8]) -> Option<DeviceId> {
    if key.len() != HOLDER_KEY_LEN {
        return None;
    }
    let mut bytes = [0u8; ID_LEN];
    bytes.copy_from_slice(&key[ID_LEN..]);
    Some(DeviceId::from_bytes(bytes))
}

/// The lowest key that can belong to `chunk`.
#[must_use]
pub fn range_start(chunk: &ChunkId) -> [u8; HOLDER_KEY_LEN] {
    key(chunk, &DeviceId::from_bytes([0x00; ID_LEN]))
}

/// The highest key that can belong to `chunk`.
#[must_use]
pub fn range_end(chunk: &ChunkId) -> [u8; HOLDER_KEY_LEN] {
    key(chunk, &DeviceId::from_bytes([0xff; ID_LEN]))
}

/// Bytes of keyed hash that decide a peer's audit order.
///
/// Eight. The ordering has to be unguessable, not unique: the chunk id follows
/// it in the key, so two chunks landing on the same eight bytes are two
/// adjacent rows rather than one lost record. Eight bytes keeps the key exactly
/// the length it was before this existed, which at fourteen million rows is
/// four hundred megabytes not spent on a Raspberry Pi.
pub const AUDIT_TAG_LEN: usize = 8;

/// Bytes in a device-first key: the device, its audit tag, then the chunk.
pub const HOLDING_KEY_LEN: usize = ID_LEN + AUDIT_TAG_LEN + ID_LEN;

/// Where a chunk sits in one owner's audit order.
///
/// # Why the order is keyed and not just the chunk id
///
/// An audit draws a random cursor and asks about the record at or after it. A
/// chunk is therefore chosen with probability proportional to the **gap**
/// before it, not uniformly, and the gaps between random 256-bit ids are very
/// uneven: exponentially distributed.
///
/// If the order is the chunk id, the host knows every gap. It received the
/// chunks. So it keeps the ones sitting after the widest gaps and deletes the
/// rest, and the arithmetic is not close: a host keeping the best 90% of the
/// data passes 92% of audit rounds, where keeping 90% at random passes 18%.
/// Silently losing a tenth of somebody's files becomes invisible, which is the
/// failure the audit exists to catch.
///
/// Ordering under a keyed hash leaves the gaps exactly as uneven and makes them
/// unknowable. The host's best remaining strategy is to discard at random, and
/// the honest `f` to the `n` returns.
#[must_use]
pub fn audit_tag(key: &SymmetricKey, chunk: &ChunkId) -> [u8; AUDIT_TAG_LEN] {
    let full = blake3::keyed_hash(key.expose(), chunk.as_bytes());
    let mut out = [0u8; AUDIT_TAG_LEN];
    out.copy_from_slice(&full.as_bytes()[..AUDIT_TAG_LEN]);
    out
}

/// The same pair, keyed device first and ordered by the audit tag.
///
/// Two orderings of one fact, written in the same transaction, because the two
/// questions asked of it have opposite shapes. "Who holds this chunk?" is a
/// range scan under the chunk; "what should I ask this peer about?" is a seek
/// under the device. With one ordering the other question is a full table scan
/// — which at a terabyte is fourteen million rows walked every audit round,
/// on a Raspberry Pi.
///
/// Denormalised state usually drifts, and that is the objection this project
/// answers by deriving instead. It cannot drift here: both keys are written and
/// removed inside the same redb transaction, so there is no window in which one
/// exists without the other.
#[must_use]
pub fn by_device(
    device: &DeviceId,
    tag: &[u8; AUDIT_TAG_LEN],
    chunk: &ChunkId,
) -> [u8; HOLDING_KEY_LEN] {
    let mut out = [0u8; HOLDING_KEY_LEN];
    out[..ID_LEN].copy_from_slice(device.as_bytes());
    out[ID_LEN..ID_LEN + AUDIT_TAG_LEN].copy_from_slice(tag);
    out[ID_LEN + AUDIT_TAG_LEN..].copy_from_slice(chunk.as_bytes());
    out
}

/// The lowest device-first key that can belong to `device`.
#[must_use]
pub fn device_range_start(device: &DeviceId) -> [u8; HOLDING_KEY_LEN] {
    by_device(
        device,
        &[0x00; AUDIT_TAG_LEN],
        &ChunkId::from_bytes([0x00; ID_LEN]),
    )
}

/// The highest device-first key that can belong to `device`.
#[must_use]
pub fn device_range_end(device: &DeviceId) -> [u8; HOLDING_KEY_LEN] {
    by_device(
        device,
        &[0xff; AUDIT_TAG_LEN],
        &ChunkId::from_bytes([0xff; ID_LEN]),
    )
}

/// A random point in one peer's audit order, drawn fresh for each question.
///
/// Named rather than a bare array so a call site cannot pass a chunk id by
/// mistake: the whole property depends on this being unpredictable, and a chunk
/// id is the one value the host already knows.
pub type AuditCursor = [u8; AUDIT_TAG_LEN];

/// Where in `device`'s audit order a drawn cursor lands.
#[must_use]
pub fn device_cursor(device: &DeviceId, cursor: &AuditCursor) -> [u8; HOLDING_KEY_LEN] {
    by_device(device, cursor, &ChunkId::from_bytes([0x00; ID_LEN]))
}

/// Split a device-first key back into the device and the chunk.
#[must_use]
pub fn split_by_device(bytes: &[u8]) -> Option<(DeviceId, ChunkId)> {
    if bytes.len() != HOLDING_KEY_LEN {
        return None;
    }
    let mut device = [0u8; ID_LEN];
    device.copy_from_slice(&bytes[..ID_LEN]);
    let mut chunk = [0u8; ID_LEN];
    chunk.copy_from_slice(&bytes[ID_LEN + AUDIT_TAG_LEN..]);
    Some((DeviceId::from_bytes(device), ChunkId::from_bytes(chunk)))
}

/// Split a stored key back into its two halves.
///
/// Returns `None` for a key of the wrong length, which can only mean the table
/// was written by something other than this module.
#[must_use]
pub fn split(bytes: &[u8]) -> Option<(ChunkId, DeviceId)> {
    if bytes.len() != HOLDER_KEY_LEN {
        return None;
    }
    let mut chunk = [0u8; ID_LEN];
    chunk.copy_from_slice(&bytes[..ID_LEN]);
    let mut device = [0u8; ID_LEN];
    device.copy_from_slice(&bytes[ID_LEN..]);
    Some((ChunkId::from_bytes(chunk), DeviceId::from_bytes(device)))
}

/// One machine's share of this account, as [`crate::Index::held_by_each`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldBy {
    /// The machine.
    pub device: DeviceId,
    /// How many of this account's chunks it is recorded as holding.
    pub chunks: u64,
    /// Whether its copies count, by the rule [`Coverage`] counts them by.
    pub counted: bool,
    /// When it last confirmed anything, if it ever did.
    pub last_seen: Option<u64>,
}

/// One device known to hold a chunk, and when that was last confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Holder {
    /// The device that acknowledged holding it.
    pub device: DeviceId,
    /// This node's clock when the acknowledgement arrived.
    ///
    /// Our own clock, not the peer's: a host's opinion of the time is not
    /// evidence, and this is used to decide which acknowledgements are stale
    /// enough to be worth re-checking.
    pub confirmed_unix: u64,
}

/// Whether this account's data could be put back together without this machine.
///
/// # Why a minimum and not an average
///
/// The promise a storage system makes is not "most of your data is safe". A
/// file is reconstituted from every one of its chunks, so a set of copies is
/// complete only if *each* chunk is in it. Ninety-nine per cent of chunks on
/// three machines and one per cent on none is not 2.97 copies. It is **zero**
/// copies: nothing can be rebuilt.
///
/// So [`Coverage::complete_elsewhere`] is the minimum holder count across every
/// live chunk, and it is the number to put in front of somebody. An average
/// hides exactly the failure that matters, and it hides it in the direction of
/// reassurance.
///
/// # Why "elsewhere"
///
/// The copy on this disk is not a copy for this purpose. The question this
/// answers is what survives the loss of this machine, and counting the machine
/// you are asking about is how a backup report comes to say two when the answer
/// is one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coverage {
    /// Complete copies that could be reassembled with this machine gone,
    /// counting only holders confirmed recently.
    ///
    /// **This is the number to show somebody.** A holder record is a memory,
    /// not an observation: it says a device once said it had this chunk. It
    /// says nothing about whether that device still exists. A laptop that was
    /// reinstalled, sold or thrown away keeps its entries for ever, and every
    /// one of them inflates the count of copies somebody is relying on.
    ///
    /// That is not hypothetical. On 2026-09-06 this project's own fleet had a
    /// destroyed device still listed as a holder, and it was removed by hand
    /// after somebody noticed the log.
    ///
    /// Zero means the network holds no complete copy, however many chunks are
    /// well replicated.
    pub complete_elsewhere: usize,
    /// The same count including holders nobody has heard from lately.
    ///
    /// The optimistic figure -- an upper bound. Kept beside the honest one
    /// because the gap between them is itself the interesting number: it is how
    /// much of your safety is memory rather than observation.
    pub claimed_elsewhere: usize,
    /// Holder records not confirmed inside the freshness horizon.
    pub stale_records: usize,
    /// How many live chunks were counted. Zero data is not zero copies; it is
    /// no question.
    pub live_chunks: usize,
    /// Chunks no other machine holds at all — the ones that make the number
    /// above what it is.
    pub only_here: usize,
    /// The most chunks any single other machine holds.
    ///
    /// The privacy half of the picture, and it points the other way from
    /// [`Self::complete_elsewhere`]. A peer holding *all* of them has a
    /// complete copy of the account: sealed, and one broken cipher away from
    /// being readable. Past a certain size the goal is that nobody but the
    /// owner ever holds a whole set.
    ///
    /// It is also what decides whether this scales. If the unit of hosting is
    /// "a complete copy", then somebody offering four terabytes needs peers who
    /// can each take four terabytes, and the largest contributor becomes the
    /// hardest to serve. Chunks spread over many partial holders have neither
    /// problem.
    pub largest_share: usize,
    /// How many distinct other machines hold anything of this account.
    ///
    /// The candidate count that decides whether spreading chunks around is
    /// possible at all: below a threshold there are not enough holders to give
    /// each a small share *and* keep enough copies, and the copies win.
    pub distinct_holders: usize,
}

impl Coverage {
    /// Whether the account is at or above a target number of complete copies.
    ///
    /// Measured on confirmed holders, not on claims. A promise checked against
    /// memory is not checked.
    #[must_use]
    pub const fn meets(&self, target: usize) -> bool {
        self.live_chunks == 0 || self.complete_elsewhere >= target
    }

    /// Whether some of the apparent safety is memory rather than observation.
    #[must_use]
    pub const fn resting_on_memory(&self) -> bool {
        self.claimed_elsewhere > self.complete_elsewhere
    }

    /// Whether some single other machine holds every chunk of this account.
    ///
    /// Not a failure on a small network -- with two peers there is no way to
    /// have two copies and no complete holder at the same time, and the copies
    /// matter more. It becomes a failure as the network grows, and the point of
    /// reporting it is that nobody notices a property they are not shown.
    #[must_use]
    pub const fn someone_holds_everything(&self) -> bool {
        self.live_chunks > 0 && self.largest_share >= self.live_chunks
    }
}

/// A chunk that fewer devices hold than it should.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtRisk {
    /// The chunk.
    pub chunk: ChunkId,
    /// How many devices hold it, **this one included**.
    ///
    /// One means it exists nowhere else, which is the condition worth an alert
    /// rather than a background repair.
    pub held_by: usize,
    /// How many should hold it, on the same counting.
    pub target: usize,
}

impl AtRisk {
    /// How many more copies are needed.
    #[must_use]
    pub const fn shortfall(&self) -> usize {
        self.target.saturating_sub(self.held_by)
    }

    /// Whether this chunk exists nowhere but here.
    ///
    /// The condition worth waking somebody for: one disk failure from gone.
    #[must_use]
    pub const fn only_copy(&self) -> bool {
        self.held_by <= 1
    }
}

/// How long a holder's acknowledgement counts for.
///
/// Fourteen days. A holder is re-confirmed whenever the owner pushes to it or
/// audits it, and the audit walks a slice of the account every round, so a
/// device that is present and answering refreshes itself well inside this. One
/// that has gone quiet for a fortnight is not evidence of anything, and
/// counting it as a copy is how a backup report stays green after the machine
/// it describes has been thrown away.
///
/// Long enough that a laptop taken on holiday does not raise an alarm; short
/// enough that a machine which never comes back stops counting inside a month.
/// What a node can say about who else holds one chunk.
///
/// See [`Index::holder_evidence`](crate::Index::holder_evidence) for why these
/// are two numbers rather than one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HolderEvidence {
    /// Holders whose machine has been heard from within [`CONFIRMED_FOR`].
    pub live: usize,
    /// Holders whose record *for this chunk* was refreshed within the window.
    pub fresh: usize,
    /// Those of [`Self::proved`] that are no machine of this account, by
    /// [`Proofs`]: none of them lets go of what it holds without the account's
    /// word.
    pub apart: usize,
    /// Holders that have ever answered a storage challenge correctly.
    ///
    /// # Why a third number, and why releasing counts this one
    ///
    /// A holder record is a **claim**. `Request::Hosted` writes one for any
    /// device that authenticates, and authenticating costs an Ed25519 keypair
    /// somebody generates in a millisecond. The comment beside it said the
    /// claim is "recorded and then checked -- the owner's storage challenges
    /// are what turn it into evidence", and that was true of every peer this
    /// node *dials*. `session::audit` runs from `sync_once`, and `sync_once`
    /// only ever runs against configured, coordinator-listed or LAN-announced
    /// peers. **A device that only ever dials in is in none of those lists and
    /// is never challenged once.**
    ///
    /// So: two throwaway keys, `WantHosted` to learn which chunks are short of
    /// copies, `Hosted` to claim them, and the owner believed two live fresh
    /// holders existed for content nobody held. A node over its keep budget
    /// then released the only real copy. Free, remote, and permanent.
    ///
    /// `live` and `fresh` answer "is that machine about, and did it say so
    /// recently" -- both of which a liar satisfies by talking. This one asks
    /// whether it has ever *proved* it stores anything, which costs holding the
    /// bytes, and was heard from and confirmed the chunk within [`LIVE_FOR`]. It
    /// is what [`SAFE_TO_RELEASE`] now counts.
    pub proved: usize,
}

/// Who proved to hold something: each machine of this account, and each other
/// account once. Two machines of one stranger that throw it away together were
/// one copy. Machines whose account nobody said are one when they are all there
/// is, and nothing beside a known one, which may be the same person's.
#[derive(Clone, Debug, Default)]
pub struct Proofs {
    own: usize,
    accounts: std::collections::BTreeSet<UserId>,
    unknown: bool,
}

impl Proofs {
    /// One more machine of this account.
    pub const fn met_own(&mut self) {
        self.own += 1;
    }

    /// One more machine of another, of `account` if a claim said which.
    pub fn met(&mut self, account: Option<UserId>) {
        match account {
            Some(account) => {
                self.accounts.insert(account);
            }
            None => self.unknown = true,
        }
    }

    /// How many others.
    #[must_use]
    pub fn apart(&self) -> usize {
        self.accounts.len().max(usize::from(self.unknown))
    }

    /// How many in all.
    #[must_use]
    pub fn count(&self) -> usize {
        self.own + self.apart()
    }
}

/// Whether what is written down of a chunk lets its copy here go.
#[must_use]
pub const fn enough(evidence: &HolderEvidence) -> bool {
    evidence.proved >= SAFE_TO_RELEASE && evidence.fresh > 0
}

/// How many *other* live machines must hold a chunk before this one may let it
/// go.
///
/// # Why two and not one
///
/// Releasing is the one operation that reduces the number of copies on purpose.
/// One remaining copy is not a floor, it is the last one: the machine holding it
/// dies and the file is gone, and nobody notices the first failure until they
/// need the second copy. Two is the number this project promises — "at least two
/// complete, reconstitutable copies at all times" — so it is the number that
/// must survive the release.
///
/// # Why not [`crate::REPLICATION_TARGET`]
///
/// Three counts *this* machine, and this machine is the one stepping out. Asking
/// for three elsewhere would mean a household of three machines could never let
/// anything go on any of them, which is the size at which the setting is most
/// needed. Two elsewhere leaves the chunk one short of target, visible to
/// `under_replicated`, and repair puts it back — a state the system already
/// knows how to leave.
///
/// The consequence, stated rather than buried: on an account with only one other
/// machine, nothing is ever released. A device short of room stays over its
/// limit and says so, because the alternative is a limit that eats the second
/// copy to make room.
/// How stale a holder record may get before a round bothers to re-stamp it.
///
/// # Why this is not "every time"
///
/// A round confirms every chunk a peer holds and used to write the timestamp
/// back for all of them, every five minutes, whether or not anything had
/// changed. Measured on a real node with a nine-hundred-kilobyte account and
/// two peers: **962 KB written per round with peers against 61 KB without** —
/// sixteen times the cost, and close to the size of the whole account, to say
/// that nothing had happened. Over a day that is three hundred megabytes; over
/// a year, a hundred gigabytes to store nothing new. Unremarkable on an SSD,
/// and not on the SD card this project has already destroyed one of.
///
/// The write is copy-on-write inside the storage engine, so re-stamping thirty
/// scattered keys rewrites a good deal more than thirty timestamps.
///
/// # Why a quarter of the window
///
/// A record is worthless once it is older than [`CONFIRMED_FOR`], and
/// `Store::release` destroys local data on the strength of it. Refreshing at a
/// quarter of the window leaves three further chances to refresh before it goes
/// stale, so a peer reachable one round in three still keeps its records alive
/// — and a peer reachable less often than that has a liveness problem the
/// ledger is *supposed* to notice.
/// A record exactly this old is still fresh; one second more is due. The
/// boundary is stated because a rule about ageing has one and somebody will
/// eventually write a test against it.
pub const REFRESH_AFTER: u64 = CONFIRMED_FOR / 4;

pub const SAFE_TO_RELEASE: usize = 2;

pub const CONFIRMED_FOR: u64 = 14 * 24 * 60 * 60;

/// How long a holder record is allowed to stand in for a live copy when
/// deciding whether to **make another one**.
///
/// Deliberately shorter than [`CONFIRMED_FOR`], and the arithmetic is the
/// point. A record is refreshed every [`REFRESH_AFTER`] -- a quarter of
/// `CONFIRMED_FOR`, so three and a half days -- whenever that peer answers an
/// audit or says it still holds the chunk during a push. A record older than
/// twice that has missed **two consecutive opportunities** to be confirmed.
///
/// Why not `CONFIRMED_FOR` itself, which is what everything else uses: the two
/// questions are not the same. "Is this record still worth anything" can afford
/// to be generous, because being wrong costs a wasted question. "Do enough
/// copies exist, or must I make another" cannot, because being wrong costs the
/// copies themselves -- a machine that died six months ago counted as a live
/// copy until a failed audit withdrew its records, and an audit needs that
/// machine to answer. It never would.
///
/// Why not shorter: this network is built out of machines that are usually off.
/// A laptop up a quarter of the day still answers several times a week, and a
/// window that re-replicated on every quiet weekend would spend a fleet's
/// bandwidth proving nothing.
pub const LIVE_FOR: u64 = REFRESH_AFTER * 2;

/// Longest a device may be excluded for saying it is draining: two hours.
///
/// A drain is a person waiting at a screen; `itsanas leave` asks for at most
/// this. The cap is the owner's, not the asker's word, so a device cannot
/// talk an owner into ignoring it -- and over-replicating around it -- for a
/// week.
pub const MAX_DRAIN: u64 = 2 * 60 * 60;

/// How many rows a rolling disk check examines each round so that a whole pass
/// over `rows` takes at most [`REFRESH_AFTER`] when a round comes every
/// `interval_secs`.
///
/// Derived, not fixed: the first plan said 16 384 a round, which is right for
/// a terabyte at five minutes and wrong for a policy that rounds every hour
/// on battery, where the same slice takes forty-two days a pass. Rounded up,
/// so a pass never runs late by a remainder; at least one row while there are
/// any. Integer arithmetic, like everything else that counts copies.
#[must_use]
pub fn rows_per_round(rows: u64, interval_secs: u64) -> usize {
    if rows == 0 {
        return 0;
    }
    let needed = (u128::from(rows) * u128::from(interval_secs.max(1)))
        .div_ceil(u128::from(REFRESH_AFTER))
        .clamp(1, u128::from(rows));
    usize::try_from(needed).unwrap_or(usize::MAX)
}

// Checked by the compiler rather than by a test, because it is a relation
// between two constants and nothing about it can be true at runtime and false
// at compile time. A test would run later, in one configuration, and could be
// filtered out; this cannot be built around.
const _: () = assert!(
    LIVE_FOR < CONFIRMED_FOR,
    "a holder record may outlive its standing as a live copy, never the reverse:      widening the repair window past the record lifetime would count records      that have already expired"
);
const _: () = assert!(
    LIVE_FOR == REFRESH_AFTER * 2,
    "the window is two missed refresh opportunities, and that derivation is the      only reason this number is defensible"
);

// Placement's per-host window and this ledger's two windows are one design.
// The window's floor is the record lifetime, so a host that has gone quiet is
// treated as lost by placement exactly when its records stop counting here;
// and the window's ceiling stays inside `CONFIRMED_FOR`, so placement never
// counts on a host the ledger has already stopped confirming.
const _: () = assert!(
    LIVE_FOR == itsanas_placement::LOST_AFTER_FLOOR,
    "placement's shortest lost-after window must be the ledger's record lifetime"
);
const _: () = assert!(
    itsanas_placement::LOST_AFTER_CEILING < CONFIRMED_FOR,
    "placement may never wait for a host longer than the ledger confirms it"
);

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(byte: u8) -> ChunkId {
        ChunkId::from_bytes([byte; ID_LEN])
    }

    fn device(byte: u8) -> DeviceId {
        DeviceId::from_bytes([byte; ID_LEN])
    }

    #[test]
    fn a_key_round_trips_through_its_two_halves() {
        let (c, d) = split(&key(&chunk(3), &device(9))).unwrap();
        assert_eq!(c, chunk(3));
        assert_eq!(d, device(9));
    }

    #[test]
    fn every_holder_of_one_chunk_sorts_together() {
        // The whole reason the chunk comes first. If the device sorted first,
        // answering "who holds this chunk?" would walk the entire table, which
        // on a Raspberry Pi with a million chunks is the difference between a
        // repair pass that finishes and one that does not.
        let start = range_start(&chunk(5));
        let end = range_end(&chunk(5));

        for byte in 0..=255u8 {
            let k = key(&chunk(5), &device(byte));
            assert!(
                k >= start && k <= end,
                "device {byte} fell outside the range"
            );
        }

        assert!(key(&chunk(4), &device(255)) < start);
        assert!(key(&chunk(6), &device(0)) > end);
    }

    #[test]
    fn everything_one_device_holds_sorts_together_in_the_other_ordering() {
        // The reason the second ordering exists. Without it, "what does this
        // peer hold?" walks every row for every peer on every audit round —
        // fourteen million of them at a terabyte, on a Raspberry Pi.
        let audit = itsanas_crypto::SecretBytes::new([7u8; 32]);
        let start = device_range_start(&device(5));
        let end = device_range_end(&device(5));

        for byte in 0..=255u8 {
            let tag = audit_tag(&audit, &chunk(byte));
            let k = by_device(&device(5), &tag, &chunk(byte));
            assert!(
                k >= start && k <= end,
                "chunk {byte} fell outside the range"
            );
        }

        let any = audit_tag(&audit, &chunk(1));
        assert!(by_device(&device(4), &any, &chunk(255)) < start);
        assert!(by_device(&device(6), &any, &chunk(0)) > end);
    }

    #[test]
    fn the_two_orderings_describe_the_same_pair() {
        let audit = itsanas_crypto::SecretBytes::new([7u8; 32]);
        let tag = audit_tag(&audit, &chunk(3));
        let (c, d) = split(&key(&chunk(3), &device(9))).unwrap();
        let (d2, c2) = split_by_device(&by_device(&device(9), &tag, &chunk(3))).unwrap();
        assert_eq!((c, d), (c2, d2));
    }

    #[test]
    fn a_key_of_the_wrong_length_is_refused_rather_than_guessed_at() {
        assert!(split(&[]).is_none());
        assert!(split(&[0u8; HOLDER_KEY_LEN - 1]).is_none());
        assert!(split(&[0u8; HOLDER_KEY_LEN + 1]).is_none());
    }

    #[test]
    fn a_chunk_held_only_here_is_flagged_as_the_only_copy() {
        // This is the alert condition: everything else is a shortfall to work
        // through in the background, and this one is a disk failure away from
        // data loss.
        let alone = AtRisk {
            chunk: chunk(1),
            held_by: 1,
            target: 3,
        };
        assert!(alone.only_copy());
        assert_eq!(alone.shortfall(), 2);

        let paired = AtRisk {
            chunk: chunk(1),
            held_by: 2,
            target: 3,
        };
        assert!(!paired.only_copy());
        assert_eq!(paired.shortfall(), 1);
    }

    #[test]
    fn a_chunk_held_more_widely_than_its_target_has_no_shortfall() {
        // Saturating rather than wrapping: extra copies are a good thing, and
        // an underflow here would ask the repair loop for four billion pushes.
        let plenty = AtRisk {
            chunk: chunk(1),
            held_by: 5,
            target: 3,
        };
        assert_eq!(plenty.shortfall(), 0);
    }

    #[test]
    fn a_disk_check_pass_fits_in_the_refresh_window_at_any_interval() {
        // A terabyte is about sixteen million chunks. At five minutes a round
        // that is 15 874 rows; at an hour, twelve times that -- a fixed slice
        // would take forty-two days a pass on a battery policy.
        assert_eq!(rows_per_round(16_000_000, 300), 15_874);
        assert_eq!(rows_per_round(16_000_000, 3_600), 190_477);
        for (rows, every) in [
            (16_000_000u64, 300u64),
            (16_000_000, 3_600),
            (7, 300),
            (1, 1),
        ] {
            let slice = rows_per_round(rows, every) as u64;
            let rounds = rows.div_ceil(slice);
            assert!(
                rounds * every <= REFRESH_AFTER + every,
                "{rows} rows every {every} s take {rounds} rounds"
            );
        }
        assert_eq!(rows_per_round(0, 300), 0);
        assert_eq!(
            rows_per_round(3, 1_000_000_000),
            3,
            "never more than there is"
        );
    }
}
