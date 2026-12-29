//! The operation log: how a device's changes reach peers that were asleep.
//!
//! Direct device-to-device sync cannot work here, because the common case is
//! that the writing device is offline when the reading device wakes up. Instead
//! each device appends its changes to its own log, batches them into sealed
//! segments, and replicates those segments to whichever hosts happen to be
//! online — hosts which cannot read them.
//!
//! # What a host can and cannot do
//!
//! A segment's *body* is sealed, so a host learns nothing about which files
//! changed. Its *envelope* is plaintext, because a blind host still has to be
//! able to order segments and serve the right ones. The envelope is signed, so
//! a host cannot forge or alter one.
//!
//! That leaves withholding. A host asked for "everything after segment N" can
//! simply answer with less than it has. Two mechanisms narrow this:
//!
//! * **Chaining.** Each segment names its predecessor. A peer replaying a chain
//!   detects a hole immediately, so a host cannot drop a segment from the
//!   middle — only truncate the tail.
//! * **Sequence numbers.** Monotonic per device, so a peer that has seen
//!   sequence 40 will never silently accept a chain that stops at 30.
//!
//! Tail truncation by a host that serves an internally consistent prefix is
//! not caught here, from the chain alone: it is caught by the device's own
//! word on how long its chain is. Every presence a device signs carries its
//! chain's length (`Presence::head`), read from the coordinator and relayed by
//! siblings; a machine that holds less of a chain than its device signed reads
//! its listing as short and names the device (`Store::behind`). What a peer
//! holds is "authentic and gap-free", and "as long as its device last said",
//! which is at most an hour behind it (a presence is published hourly).
//!
//! [`M3`]: https://github.com/SigSegGit/itsanas/blob/main/docs/ROADMAP.md

use itsanas_crypto::{
    ChunkId, DeviceId, DeviceKeys, ObjectId, SealContext, Signature, SymmetricKey, UserId,
    open_random, seal_random, verify,
};
use serde::{Deserialize, Serialize};

use crate::{
    error::{Result, StoreError},
    version::VersionVector,
};

/// Signature domain for segment envelopes.
pub const SEGMENT_SIGNING_DOMAIN: &str = "itsanas v1 oplog segment envelope";

/// Seal purpose for segment bodies.
pub const SEGMENT_SEAL_PURPOSE: &str = "oplog-segment";

/// What one file looks like at one point in time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Plaintext length in bytes.
    pub size: u64,
    /// Modification time, seconds since the Unix epoch.
    pub modified_unix: u64,
    /// BLAKE3 of the whole plaintext, so a materialised file can be verified
    /// end to end and not merely chunk by chunk.
    pub content_hash: [u8; 32],
    /// Chunk addresses in order. Concatenating their plaintexts reproduces the
    /// file exactly.
    pub chunks: Vec<ChunkId>,
    /// What the writing device knew when it produced this version.
    ///
    /// This, and never a timestamp, is what decides whether one version
    /// supersedes another or the two conflict.
    pub version: VersionVector,
    /// Which device wrote this version.
    ///
    /// Needed for conflict resolution, and not recoverable from the version
    /// vector alone: an entry adopted from a peer carries that peer's vector,
    /// so "whose entry is this" is genuinely separate information from "what
    /// did its author know". Without it, a device breaking a tie would compare
    /// the incoming version against *its own* identity rather than against the
    /// identity of whoever actually wrote the copy it holds — and two devices
    /// would reach different verdicts and never converge.
    pub author: DeviceId,
}

impl FileEntry {
    /// The `(device, sequence)` pair identifying this version for tie-breaking.
    #[must_use]
    pub fn authorship(&self) -> (DeviceId, u64) {
        (self.author, self.version.get(&self.author))
    }
}

/// The record left behind by a delete.
///
/// Deletes cannot simply drop the index entry. A device that was offline when
/// the file was deleted still holds it, and on reconnecting would re-announce
/// it as a perfectly valid write — resurrecting a file the user deliberately
/// removed. The tombstone is what lets the returning device be told "no, this
/// was deleted, and here is the version that deleted it".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tombstone {
    /// What the deleting device knew.
    pub version: VersionVector,
    /// When the delete was recorded. Advisory; used only to decide when a
    /// tombstone is old enough to forget.
    pub removed_unix: u64,
    /// Which device recorded the delete.
    pub author: DeviceId,
}

/// A single change to the file tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    /// Create or replace a file.
    Upsert { path: String, entry: FileEntry },
    /// Delete a file. Kept as a tombstone rather than dropped, so a device that
    /// was offline during the delete does not resurrect the file when it
    /// returns.
    Remove {
        path: String,
        /// What the deleting device knew. A delete only wins against a version
        /// it demonstrably saw; a delete concurrent with an edit loses, because
        /// resurrecting a file is recoverable and losing an edit is not.
        version: VersionVector,
    },
}

impl Operation {
    /// The version vector this operation stamps onto its path.
    #[must_use]
    pub fn version(&self) -> &VersionVector {
        match self {
            Self::Upsert { entry, .. } => &entry.version,
            Self::Remove { version, .. } => version,
        }
    }
}

impl Operation {
    /// The path this operation affects.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Upsert { path, .. } | Self::Remove { path, .. } => path,
        }
    }

    /// Give a path no machine takes the name it has now
    /// ([`crate::conflict::fitted`]); false when it has none. One such entry,
    /// which stays in the log for ever, had every round of every other machine
    /// fail on it, with all the files of the account behind.
    pub(crate) fn fit(&mut self) -> bool {
        let (Self::Upsert { path, .. } | Self::Remove { path, .. }) = self;
        if crate::path::validate(path).is_ok() {
            return true;
        }
        let fits = crate::conflict::fitted(path);
        fits.map(|fits| *path = fits).is_some()
    }
}

/// One entry in a device's log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Monotonic per device, starting at 1. Gaps mean data was lost.
    pub sequence: u64,
    /// When the writing device recorded this, seconds since the Unix epoch.
    /// Advisory only — clocks lie, so ordering never depends on it.
    pub recorded_unix: u64,
    pub operation: Operation,
}

/// The sealed body of a segment: the entries themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentBody {
    pub entries: Vec<LogEntry>,
}

/// The plaintext, signed wrapper a host sees and can order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentEnvelope {
    /// This segment's address.
    pub segment_id: ObjectId,
    /// Whose log this belongs to.
    pub owner: UserId,
    /// Which of the owner's devices wrote it.
    pub device: DeviceId,
    /// Sequence number of the first entry in the body.
    pub first_sequence: u64,
    /// Sequence number of the last entry in the body.
    pub last_sequence: u64,
    /// The previous segment written by this device, or `None` for the first.
    /// This is what makes a hole in the middle of a chain detectable.
    pub previous: Option<ObjectId>,
    /// Sealed [`SegmentBody`].
    pub sealed_body: Vec<u8>,
    /// Device signature over everything above.
    pub signature: Signature,
}

impl SegmentEnvelope {
    /// Canonical bytes covered by [`Self::signature`].
    ///
    /// Every variable-length field is length-prefixed, so no two distinct
    /// envelopes can produce the same payload and share a signature.
    fn signing_payload(
        segment_id: ObjectId,
        owner: UserId,
        device: DeviceId,
        first_sequence: u64,
        last_sequence: u64,
        previous: Option<ObjectId>,
        sealed_body: &[u8],
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 * 4 + 8 * 2 + 1 + 4 + sealed_body.len());
        out.extend_from_slice(segment_id.as_bytes());
        out.extend_from_slice(owner.as_bytes());
        out.extend_from_slice(device.as_bytes());
        out.extend_from_slice(&first_sequence.to_le_bytes());
        out.extend_from_slice(&last_sequence.to_le_bytes());
        match previous {
            Some(id) => {
                out.push(1);
                out.extend_from_slice(id.as_bytes());
            }
            None => out.push(0),
        }
        let len = u32::try_from(sealed_body.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(sealed_body);
        out
    }

    /// Seal, sign and wrap a batch of entries.
    ///
    /// `oplog_root` is the owner's log sealing root; `device` signs. The two are
    /// separate on purpose: the body is readable only by the owner, but the
    /// envelope must be verifiable by anyone holding the device's public id.
    pub fn create(
        oplog_root: &SymmetricKey,
        owner: UserId,
        device: &DeviceKeys,
        previous: Option<ObjectId>,
        entries: Vec<LogEntry>,
    ) -> Result<Self> {
        if entries.is_empty() {
            return Err(StoreError::Corrupt(
                "refusing to create an empty log segment".to_owned(),
            ));
        }

        let first_sequence = entries.first().expect("non-empty").sequence;
        let last_sequence = entries.last().expect("non-empty").sequence;

        if last_sequence < first_sequence {
            return Err(StoreError::Corrupt(
                "segment entries are not in ascending sequence order".to_owned(),
            ));
        }

        let segment_id = random_object_id()?;
        let body = SegmentBody { entries };
        let encoded = postcard::to_stdvec(&body)?;

        let sealed_body = seal_random(
            oplog_root,
            &SealContext {
                purpose: SEGMENT_SEAL_PURPOSE,
                owner,
                address: segment_id.as_bytes(),
            },
            &encoded,
        )?;

        let device_id = device.device_id();
        let payload = Self::signing_payload(
            segment_id,
            owner,
            device_id,
            first_sequence,
            last_sequence,
            previous,
            &sealed_body,
        );
        let signature = device.sign(SEGMENT_SIGNING_DOMAIN, &payload);

        Ok(Self {
            segment_id,
            owner,
            device: device_id,
            first_sequence,
            last_sequence,
            previous,
            sealed_body,
            signature,
        })
    }

    /// Check the envelope signature against the device it claims to come from.
    ///
    /// This is what a *host* can do: it proves the envelope is authentic without
    /// revealing anything about the body.
    pub fn verify_signature(&self) -> Result<()> {
        // Signed by any free device key, so checked here: nothing downstream
        // has to cope with a range that ends before it starts.
        if self.last_sequence < self.first_sequence {
            return Err(StoreError::Corrupt(format!(
                "segment {} ends at sequence {} before it starts at {}",
                self.segment_id.short(),
                self.last_sequence,
                self.first_sequence
            )));
        }
        let payload = Self::signing_payload(
            self.segment_id,
            self.owner,
            self.device,
            self.first_sequence,
            self.last_sequence,
            self.previous,
            &self.sealed_body,
        );

        verify(
            self.device.as_bytes(),
            SEGMENT_SIGNING_DOMAIN,
            &payload,
            self.signature,
        )
        .map_err(|_| StoreError::SegmentSignature {
            segment: self.segment_id.short(),
        })
    }

    /// Verify, then open the body. Only the owner can do this.
    ///
    /// The signature is checked *before* decryption so a forged envelope is
    /// rejected without ever handing attacker-chosen bytes to the AEAD.
    pub fn open(&self, oplog_root: &SymmetricKey) -> Result<SegmentBody> {
        self.verify_signature()?;

        let plaintext = open_random(
            oplog_root,
            &SealContext {
                purpose: SEGMENT_SEAL_PURPOSE,
                owner: self.owner,
                address: self.segment_id.as_bytes(),
            },
            &self.sealed_body,
        )?;

        let body: SegmentBody = postcard::from_bytes(&plaintext)?;

        // The envelope is public and the body is not, so a peer must not trust
        // the envelope's claims about the body without checking them.
        let first = body.entries.first().map(|e| e.sequence);
        let last = body.entries.last().map(|e| e.sequence);

        if first != Some(self.first_sequence) || last != Some(self.last_sequence) {
            return Err(StoreError::Corrupt(format!(
                "segment {} envelope claims sequences {}..={} but its body holds {:?}..={:?}",
                self.segment_id.short(),
                self.first_sequence,
                self.last_sequence,
                first,
                last
            )));
        }

        Ok(body)
    }

    /// Serialise for storage or the wire.
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(postcard::to_stdvec(self)?)
    }

    /// Parse an envelope. Does **not** verify it; call [`Self::verify_signature`].
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        Ok(postcard::from_bytes(bytes)?)
    }
}

/// Walk a device's segment chain and confirm it has no holes.
///
/// `chain` must be ordered oldest first. Returns an error naming the break, so
/// an operator sees *which* host served an inconsistent chain rather than a
/// generic sync failure.
pub fn validate_chain(chain: &[SegmentEnvelope]) -> Result<()> {
    let mut read = ChainRead::default();
    chain.iter().try_for_each(|segment| read.next(segment))
}

/// [`validate_chain`] of a chain read one segment at a time: what the next one
/// must follow.
#[derive(Debug, Default)]
pub struct ChainRead {
    previous: Option<ObjectId>,
    sequence: Option<u64>,
}

impl ChainRead {
    /// Check that `segment` is signed, and follows the one before it.
    ///
    /// # Errors
    ///
    /// Naming the break, when it does not.
    pub fn next(&mut self, segment: &SegmentEnvelope) -> Result<()> {
        segment.verify_signature()?;

        if let Some(expected) = self.previous
            && segment.previous != Some(expected)
        {
            return Err(StoreError::SegmentChainBroken {
                segment: segment.segment_id.short(),
                expected: expected.short(),
                found: segment
                    .previous
                    .map_or_else(|| "none".to_owned(), |id| id.short()),
            });
        }

        if let Some(next) = self.sequence
            && segment.first_sequence != next
        {
            return Err(StoreError::Corrupt(format!(
                "segment {} starts at sequence {} but {} was expected; \
                 {} entries are missing",
                segment.segment_id.short(),
                segment.first_sequence,
                next,
                segment.first_sequence.saturating_sub(next)
            )));
        }

        self.previous = Some(segment.segment_id);
        // A stranger can sign a segment ending at the last sequence there is:
        // refused, rather than an overflow in the round that fetched it.
        self.sequence = Some(segment.last_sequence.checked_add(1).ok_or_else(|| {
            StoreError::Corrupt(format!(
                "segment {} ends at the last possible sequence",
                segment.segment_id.short()
            ))
        })?);
        Ok(())
    }
}

fn random_object_id() -> Result<ObjectId> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| StoreError::Corrupt(format!("no entropy for a segment id: {error}")))?;
    Ok(ObjectId::from_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{MasterSecret, UserKeys};

    fn user(byte: u8) -> UserKeys {
        UserKeys::derive(&MasterSecret::from_bytes([byte; 32]))
    }

    fn device(seed: u8) -> DeviceKeys {
        DeviceKeys::from_seed(&itsanas_crypto::SecretBytes::new([seed; 32]))
    }

    fn entry(sequence: u64, path: &str) -> LogEntry {
        LogEntry {
            sequence,
            recorded_unix: 1_700_000_000 + sequence,
            operation: Operation::Upsert {
                path: path.to_owned(),
                entry: FileEntry {
                    size: 3,
                    modified_unix: 1_700_000_000,
                    content_hash: *blake3::hash(b"abc").as_bytes(),
                    chunks: vec![ChunkId::from_bytes(
                        [u8::try_from(sequence & 0xff).expect("masked to one byte"); 32],
                    )],
                    version: VersionVector::new().advanced(DeviceId::from_bytes([1; 32]), sequence),
                    author: DeviceId::from_bytes([1; 32]),
                },
            },
        }
    }

    fn segment(
        keys: &UserKeys,
        dev: &DeviceKeys,
        previous: Option<ObjectId>,
        sequences: std::ops::RangeInclusive<u64>,
    ) -> SegmentEnvelope {
        let entries = sequences.map(|s| entry(s, "notes.txt")).collect();
        SegmentEnvelope::create(keys.oplog_root(), keys.user_id(), dev, previous, entries)
            .expect("segment creation")
    }

    #[test]
    fn a_segment_round_trips_for_its_owner() {
        let keys = user(1);
        let dev = device(1);
        let envelope = segment(&keys, &dev, None, 1..=3);

        let body = envelope.open(keys.oplog_root()).unwrap();
        assert_eq!(body.entries.len(), 3);
        assert_eq!(body.entries[0].sequence, 1);
        assert_eq!(body.entries[2].sequence, 3);
        assert_eq!(envelope.first_sequence, 1);
        assert_eq!(envelope.last_sequence, 3);
    }

    #[test]
    fn a_host_can_verify_a_segment_without_being_able_to_read_it() {
        // This is the entire bargain: hosts police authenticity, owners read.
        let keys = user(2);
        let dev = device(2);
        let envelope = segment(&keys, &dev, None, 1..=2);

        envelope
            .verify_signature()
            .expect("a host must be able to check authenticity");

        let stranger = user(99);
        assert!(
            envelope.open(stranger.oplog_root()).is_err(),
            "a host opened a log segment it was merely storing"
        );
    }

    #[test]
    fn the_sealed_body_does_not_leak_the_path_in_plaintext() {
        let keys = user(3);
        let dev = device(3);
        let entries = vec![entry(1, "tax-return-2025.pdf")];
        let envelope =
            SegmentEnvelope::create(keys.oplog_root(), keys.user_id(), &dev, None, entries)
                .unwrap();

        let on_the_wire = envelope.encode().unwrap();
        let needle = b"tax-return-2025.pdf";

        assert!(
            !on_the_wire
                .windows(needle.len())
                .any(|window| window == needle),
            "a filename appeared in plaintext in the encoded segment; hosts \
             would learn what their peers are storing"
        );
    }

    #[test]
    fn tampering_with_any_envelope_field_invalidates_the_signature() {
        let keys = user(4);
        let dev = device(4);
        let original = segment(&keys, &dev, None, 5..=9);

        let mut sequence_changed = original.clone();
        sequence_changed.last_sequence = 10;
        assert!(sequence_changed.verify_signature().is_err());

        let mut owner_changed = original.clone();
        owner_changed.owner = user(5).user_id();
        assert!(owner_changed.verify_signature().is_err());

        let mut previous_changed = original.clone();
        previous_changed.previous = Some(ObjectId::from_bytes([7; 32]));
        assert!(previous_changed.verify_signature().is_err());

        let mut body_changed = original.clone();
        body_changed.sealed_body[10] ^= 0x01;
        assert!(body_changed.verify_signature().is_err());

        let mut id_changed = original.clone();
        id_changed.segment_id = ObjectId::from_bytes([3; 32]);
        assert!(id_changed.verify_signature().is_err());
    }

    #[test]
    fn a_segment_signed_by_another_device_is_rejected() {
        let keys = user(6);
        let honest = device(6);
        let attacker = device(7);

        let mut envelope = segment(&keys, &honest, None, 1..=1);
        // Claim to be the honest device while having been signed by the attacker.
        let payload = SegmentEnvelope::signing_payload(
            envelope.segment_id,
            envelope.owner,
            envelope.device,
            envelope.first_sequence,
            envelope.last_sequence,
            envelope.previous,
            &envelope.sealed_body,
        );
        envelope.signature = attacker.sign(SEGMENT_SIGNING_DOMAIN, &payload);

        assert!(
            envelope.verify_signature().is_err(),
            "one device forged a segment attributed to another"
        );
    }

    #[test]
    fn an_envelope_that_lies_about_its_body_is_caught_on_open() {
        // A host cannot read the body, but it can still try to make a peer
        // believe a segment covers sequences it does not. The envelope is
        // signed, so this requires a compromised device rather than a host —
        // but a compromised device must not be able to desynchronise a peer's
        // sequence tracking either.
        let keys = user(8);
        let dev = device(8);
        let entries = vec![entry(1, "a"), entry(2, "b")];

        let mut envelope =
            SegmentEnvelope::create(keys.oplog_root(), keys.user_id(), &dev, None, entries)
                .unwrap();

        envelope.last_sequence = 50;
        let payload = SegmentEnvelope::signing_payload(
            envelope.segment_id,
            envelope.owner,
            envelope.device,
            envelope.first_sequence,
            envelope.last_sequence,
            envelope.previous,
            &envelope.sealed_body,
        );
        envelope.signature = dev.sign(SEGMENT_SIGNING_DOMAIN, &payload);

        // The signature is now valid, so only the body cross-check can catch it.
        envelope.verify_signature().expect("re-signed correctly");
        let error = envelope.open(keys.oplog_root()).unwrap_err();
        assert!(
            matches!(error, StoreError::Corrupt(message) if message.contains("envelope claims")),
            "an envelope lying about its sequence range was accepted"
        );
    }

    #[test]
    fn red_team_a_body_moved_under_a_new_segment_id_does_not_open() {
        // The signature binds the segment id, but whoever signs can sign
        // anything: a device key taken from a machine re-signs a genuine
        // sealed body under a fresh id, to replay one edit as a second one.
        // Only the seal itself can refuse that, because it was made for the
        // original id and no other.
        let keys = user(10);
        let dev = device(10);
        let mut envelope = SegmentEnvelope::create(
            keys.oplog_root(),
            keys.user_id(),
            &dev,
            None,
            vec![entry(1, "a")],
        )
        .unwrap();

        envelope.segment_id = random_object_id().unwrap();
        let payload = SegmentEnvelope::signing_payload(
            envelope.segment_id,
            envelope.owner,
            envelope.device,
            envelope.first_sequence,
            envelope.last_sequence,
            envelope.previous,
            &envelope.sealed_body,
        );
        envelope.signature = dev.sign(SEGMENT_SIGNING_DOMAIN, &payload);
        envelope.verify_signature().expect("re-signed correctly");

        assert!(
            envelope.open(keys.oplog_root()).is_err(),
            "a sealed body moved under another segment id opened: one edit \
             can be replayed as many, each under an id of the replayer's choosing"
        );
    }

    #[test]
    fn an_empty_segment_is_refused() {
        let keys = user(9);
        let dev = device(9);
        assert!(
            SegmentEnvelope::create(keys.oplog_root(), keys.user_id(), &dev, None, Vec::new())
                .is_err(),
            "an empty segment wastes a sequence number and an object id"
        );
    }

    #[test]
    fn two_segments_with_identical_entries_are_still_distinct_objects() {
        // Randomised sealing plus a random object id: otherwise two identical
        // batches would collide in the blob store and one would be lost.
        let keys = user(10);
        let dev = device(10);

        let first = segment(&keys, &dev, None, 1..=2);
        let second = segment(&keys, &dev, None, 1..=2);

        assert_ne!(first.segment_id, second.segment_id);
        assert_ne!(first.sealed_body, second.sealed_body);
    }

    #[test]
    fn encoding_round_trips_through_the_wire_format() {
        let keys = user(11);
        let dev = device(11);
        let envelope = segment(&keys, &dev, None, 1..=4);

        let decoded = SegmentEnvelope::decode(&envelope.encode().unwrap()).unwrap();
        assert_eq!(decoded, envelope);
        decoded.verify_signature().unwrap();
        assert_eq!(decoded.open(keys.oplog_root()).unwrap().entries.len(), 4);
    }

    #[test]
    fn a_valid_chain_validates() {
        let keys = user(12);
        let dev = device(12);

        let first = segment(&keys, &dev, None, 1..=2);
        let second = segment(&keys, &dev, Some(first.segment_id), 3..=4);
        let third = segment(&keys, &dev, Some(second.segment_id), 5..=5);

        validate_chain(&[first, second, third]).expect("an honest chain must validate");
    }

    #[test]
    fn a_host_dropping_a_segment_from_the_middle_is_detected() {
        // The concrete attack: a host holds segments 1, 2 and 3 and serves only
        // 1 and 3, hiding whatever change segment 2 carried.
        let keys = user(13);
        let dev = device(13);

        let first = segment(&keys, &dev, None, 1..=2);
        let second = segment(&keys, &dev, Some(first.segment_id), 3..=4);
        let third = segment(&keys, &dev, Some(second.segment_id), 5..=6);

        let error = validate_chain(&[first, third]).unwrap_err();
        assert!(
            matches!(error, StoreError::SegmentChainBroken { .. }),
            "a host silently dropped a log segment and the peer accepted it: {error}"
        );
    }

    #[test]
    fn a_sequence_gap_is_detected_even_when_the_chain_links_up() {
        // A compromised device could chain correctly while skipping sequence
        // numbers, which would leave a peer believing it had a complete history.
        let keys = user(14);
        let dev = device(14);

        let first = segment(&keys, &dev, None, 1..=2);
        let second = segment(&keys, &dev, Some(first.segment_id), 7..=8);

        let error = validate_chain(&[first, second]).unwrap_err();
        assert!(
            matches!(&error, StoreError::Corrupt(message) if message.contains("missing")),
            "a sequence gap went undetected: {error}"
        );
    }

    #[test]
    fn a_chain_whose_first_segment_claims_a_predecessor_is_still_walked() {
        // Starting mid-chain is legitimate (a peer catching up), so validation
        // must not demand that the first segment have no predecessor.
        let keys = user(15);
        let dev = device(15);

        let first = segment(&keys, &dev, None, 1..=1);
        let second = segment(&keys, &dev, Some(first.segment_id), 2..=2);
        let third = segment(&keys, &dev, Some(second.segment_id), 3..=3);

        validate_chain(&[second, third]).expect("a partial chain must validate on its own");
    }

    /// `envelope` with the sequence range a stranger chose, signed again by
    /// `dev`: what any free device key can put on a host.
    fn signed_with_range(
        dev: &DeviceKeys,
        mut envelope: SegmentEnvelope,
        first: u64,
        last: u64,
    ) -> SegmentEnvelope {
        envelope.first_sequence = first;
        envelope.last_sequence = last;
        let payload = SegmentEnvelope::signing_payload(
            envelope.segment_id,
            envelope.owner,
            envelope.device,
            first,
            last,
            envelope.previous,
            &envelope.sealed_body,
        );
        envelope.signature = dev.sign(SEGMENT_SIGNING_DOMAIN, &payload);
        envelope
    }

    /// A stranger's segment ending at the last sequence there is is refused
    /// by the chain check, not a panic in the round that fetched it.
    #[test]
    fn red_team_a_chain_ending_at_the_last_sequence_is_refused_not_panicking() {
        let keys = user(12);
        let dev = device(12);
        let forged = signed_with_range(&dev, segment(&keys, &dev, None, 1..=1), u64::MAX, u64::MAX);
        forged.verify_signature().expect("signed by its own device");

        let checked = std::panic::catch_unwind(|| validate_chain(&[forged]));
        assert!(
            matches!(checked, Ok(Err(_))),
            "a segment ending at u64::MAX was accepted or panicked the chain check"
        );
    }

    /// A signed segment that ends before it starts is refused by the signature
    /// check a host runs before storing it.
    #[test]
    fn red_team_a_signed_segment_ending_before_it_starts_is_refused() {
        let keys = user(13);
        let dev = device(13);
        let forged = signed_with_range(&dev, segment(&keys, &dev, None, 1..=1), 9, 3);
        assert!(
            forged.verify_signature().is_err(),
            "a host would store a segment whose last sequence comes before its first"
        );
    }

    #[test]
    fn an_empty_chain_is_vacuously_valid() {
        validate_chain(&[]).expect("nothing to check");
    }

    #[test]
    fn malformed_bytes_do_not_panic_the_decoder() {
        // A host controls these bytes entirely.
        assert!(SegmentEnvelope::decode(&[]).is_err());
        assert!(SegmentEnvelope::decode(&[0xff; 8]).is_err());

        let keys = user(16);
        let dev = device(16);
        let valid = segment(&keys, &dev, None, 1..=2).encode().unwrap();

        for cut in 0..valid.len() {
            // Must return an error, never panic.
            let _ = SegmentEnvelope::decode(&valid[..cut]);
        }
        for index in 0..valid.len().min(200) {
            let mut corrupted = valid.clone();
            corrupted[index] ^= 0xff;
            let _ = SegmentEnvelope::decode(&corrupted);
        }
    }
}
