//! Segments: each device's signed log chain, stored only when it continues
//! the chain held, and served in order from a resume point.

use itsanas_crypto::{DeviceId, ObjectId, UserId};
use redb::ReadableTable;

use super::{
    CAME, CHAIN_BYTES, CHAIN_KEY_LEN, CHAIN_LENGTHS, HEADS, SEGMENTS, Vault, chain_key, segment_key,
};
use crate::{
    error::{Result, StoreError},
    oplog::SegmentEnvelope,
};

/// Put `envelope`, come at `now`, at the end of its chain; false when it is
/// that end already.
fn put_in(txn: &redb::WriteTransaction, envelope: &SegmentEnvelope, now: u64) -> Result<bool> {
    let encoded = envelope.encode()?;
    let key = chain_key(envelope.owner, envelope.device);
    let mut segments = txn.open_table(SEGMENTS)?;
    let mut lengths = txn.open_table(CHAIN_LENGTHS)?;
    let mut chain_bytes = txn.open_table(CHAIN_BYTES)?;
    let mut heads = txn.open_table(HEADS)?;

    let length = lengths.get(key.as_slice())?.map_or(0, |v| v.value());
    let head = match heads.get(key.as_slice())? {
        Some(value) => Some(ObjectId::from_slice(value.value())?),
        None => None,
    };
    if head == Some(envelope.segment_id) {
        // Already the tip. Re-offering is normal, not an error.
        return Ok(false);
    }
    if envelope.previous != head {
        return Err(StoreError::SegmentChainBroken {
            segment: envelope.segment_id.short(),
            expected: head.map_or_else(|| "none".to_owned(), |id| id.short()),
            found: envelope
                .previous
                .map_or_else(|| "none".to_owned(), |id| id.short()),
        });
    }
    let at = segment_key(envelope.owner, envelope.device, length);
    segments.insert(at.as_slice(), encoded.as_slice())?;
    note_came(txn, envelope, &at, now)?;
    lengths.insert(key.as_slice(), length + 1)?;
    let so_far = chain_bytes.get(key.as_slice())?.map_or(0, |v| v.value());
    chain_bytes.insert(key.as_slice(), so_far.saturating_add(encoded.len() as u64))?;
    heads.insert(key.as_slice(), envelope.segment_id.as_bytes().as_slice())?;
    Ok(true)
}

/// Note that `envelope`, at the key `at`, came at `now`, unless the one before
/// it did too.
fn note_came(
    txn: &redb::WriteTransaction,
    envelope: &SegmentEnvelope,
    at: &[u8],
    now: u64,
) -> Result<()> {
    let mut came = txn.open_table(CAME)?;
    let first = segment_key(envelope.owner, envelope.device, 0);
    let before = came
        .range(first.as_slice()..at)?
        .next_back()
        .transpose()?
        .map(|(_, when)| when.value());
    if before != Some(now) {
        came.insert(at, now)?;
    }
    Ok(())
}

/// The segments of `rows`, one chain oldest first: past the one named `after`
/// when there is one, at most `limit`, and stopped before their encoding would
/// pass `max_bytes`, but never empty while one is left. Nothing when `after` is
/// not in it.
pub(crate) fn page<'a, K: redb::Key + 'static>(
    rows: impl Iterator<
        Item = std::result::Result<
            (
                redb::AccessGuard<'a, K>,
                redb::AccessGuard<'a, &'static [u8]>,
            ),
            redb::StorageError,
        >,
    >,
    after: Option<ObjectId>,
    limit: usize,
    max_bytes: usize,
) -> Result<Vec<SegmentEnvelope>> {
    let mut out = Vec::new();
    let mut bytes = 0usize;
    let mut skipping = after.is_some();
    for row in rows {
        let (_, value) = row?;
        if skipping {
            // Resume *after* the named segment, so the caller does not receive
            // one it already has on every round. Only the id is read, the
            // envelope's first field: decoding each one whole just to pass it
            // cost a copy of every body up to `after`.
            let (id, _) = postcard::take_from_bytes::<ObjectId>(value.value())?;
            if Some(id) == after {
                skipping = false;
            }
            continue;
        }
        let size = value.value().len();
        if !out.is_empty() && bytes.saturating_add(size) > max_bytes {
            break;
        }
        bytes = bytes.saturating_add(size);
        out.push(SegmentEnvelope::decode(value.value())?);
        if out.len() >= limit {
            break;
        }
    }
    // `after` not found leaves nothing: the caller is ahead of this machine, or
    // speaks of another chain. Everything would re-send history it already has;
    // nothing is the honest answer.
    Ok(out)
}

impl Vault {
    // -------------------------------------------------------------- segments

    /// Accept a segment for storage, after verifying its signature.
    ///
    /// Returns whether it was newly stored. Rejects a segment that does not
    /// continue the chain this vault already holds for that device, so a host
    /// cannot be induced to store a chain with a hole in it and then serve that
    /// hole to a peer as though it were complete.
    pub fn put_segment(&self, envelope: &SegmentEnvelope) -> Result<bool> {
        let (stored, refused) = self.put_segments(std::slice::from_ref(envelope))?;
        refused.map_or(Ok(stored > 0), |(_, error)| Err(error))
    }

    /// [`Self::put_segment`] for a run of them, in one commit: a page of 256 was
    /// as many writes to the disk, and a whole history thousands. Stops at the
    /// first one refused, keeping those before it; answers how many are new,
    /// and which was refused and why.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read or written.
    pub fn put_segments(
        &self,
        envelopes: &[SegmentEnvelope],
    ) -> Result<(usize, Option<(usize, StoreError)>)> {
        let now = crate::now_unix();
        let txn = self.db.begin_write()?;
        let mut stored = 0;
        let mut refused = None;
        for (at, envelope) in envelopes.iter().enumerate() {
            // Before anything is written. A host that stored unverified
            // envelopes would be a convenient way to attribute garbage to
            // someone's device.
            let put = envelope
                .verify_signature()
                .and_then(|()| put_in(&txn, envelope, now));
            match put {
                Ok(new) => stored += usize::from(new),
                Err(
                    error @ (StoreError::SegmentSignature { .. }
                    | StoreError::SegmentChainBroken { .. }),
                ) => {
                    refused = Some((at, error));
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        if stored > 0 {
            txn.commit()?;
        }
        Ok((stored, refused))
    }

    /// Segments held for one device's chain, oldest first.
    ///
    /// `after` resumes from just past a segment the caller already has; `limit`
    /// caps the response so one request cannot ask for an unbounded assembly.
    pub fn segments_for(
        &self,
        owner: UserId,
        device: DeviceId,
        after: Option<ObjectId>,
        limit: usize,
    ) -> Result<Vec<SegmentEnvelope>> {
        self.segments_page(owner, device, after, limit, usize::MAX)
    }

    /// [`Self::segments_for`], stopped before the encoded envelopes would pass
    /// `max_bytes`, but never empty while one is left: a page that must fit
    /// one frame. A count alone let 256 segments of 8 MiB each be decoded
    /// for one small request, into an answer too large to send.
    pub fn segments_page(
        &self,
        owner: UserId,
        device: DeviceId,
        after: Option<ObjectId>,
        limit: usize,
        max_bytes: usize,
    ) -> Result<Vec<SegmentEnvelope>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(SEGMENTS)?;
        let start = segment_key(owner, device, 0);
        let end = segment_key(owner, device, u64::MAX);
        page(
            table.range(start.as_slice()..=end.as_slice())?,
            after,
            limit,
            max_bytes,
        )
    }

    /// Every segment held for one device's chain, oldest first, one in memory at
    /// a time, until `visit` answers false.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read.
    pub fn each_segment(
        &self,
        owner: UserId,
        device: DeviceId,
        visit: impl FnMut(SegmentEnvelope) -> bool,
    ) -> Result<()> {
        self.each_segment_from(owner, device, 0, visit)
    }

    /// [`Self::each_segment`] from the one at `first`, counted from 0.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read.
    pub fn each_segment_from(
        &self,
        owner: UserId,
        device: DeviceId,
        first: u64,
        mut visit: impl FnMut(SegmentEnvelope) -> bool,
    ) -> Result<()> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(SEGMENTS)?;
        let start = segment_key(owner, device, first);
        let end = segment_key(owner, device, u64::MAX);
        for row in table.range(start.as_slice()..=end.as_slice())? {
            if !visit(SegmentEnvelope::decode(row?.1.value())?) {
                break;
            }
        }
        Ok(())
    }

    /// The segment at `position`, counted from 0, of one device's chain.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read.
    pub fn segment_at(
        &self,
        owner: UserId,
        device: DeviceId,
        position: u64,
    ) -> Result<Option<ObjectId>> {
        let txn = self.db.begin_read()?;
        let key = segment_key(owner, device, position);
        let Some(row) = txn.open_table(SEGMENTS)?.get(key.as_slice())? else {
            return Ok(None);
        };
        // The envelope's first field, as in `page`.
        Ok(Some(postcard::take_from_bytes(row.value())?.0))
    }

    /// How many segments of one device's chain, from its start, had come by
    /// `then`; all of them when nothing says one came later.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read.
    pub fn length_as_of(&self, owner: UserId, device: DeviceId, then: u64) -> Result<u64> {
        let txn = self.db.begin_read()?;
        let (first, last) = (
            segment_key(owner, device, 0),
            segment_key(owner, device, u64::MAX),
        );
        for row in txn
            .open_table(CAME)?
            .range(first.as_slice()..=last.as_slice())?
        {
            let (at, came) = row?;
            if came.value() > then {
                let position = at.value().get(CHAIN_KEY_LEN..);
                let position = position.and_then(|tail| tail.try_into().ok());
                return Ok(position.map_or(0, u64::from_be_bytes));
            }
        }
        let lengths = txn.open_table(CHAIN_LENGTHS)?;
        let length = lengths.get(chain_key(owner, device).as_slice())?;
        Ok(length.map_or(0, |length| length.value()))
    }

    /// When the segment at `position` of one device's chain came; 0 when nothing
    /// says it.
    ///
    /// # Errors
    ///
    /// If the vault cannot be read.
    pub fn came_at(&self, owner: UserId, device: DeviceId, position: u64) -> Result<u64> {
        let txn = self.db.begin_read()?;
        let key = segment_key(owner, device, position);
        let came = txn.open_table(CAME)?.get(key.as_slice())?;
        Ok(came.map_or(0, |came| came.value()))
    }

    /// Chain tips held for one owner, across all their devices.
    pub fn heads_for(&self, owner: UserId) -> Result<Vec<(DeviceId, ObjectId, u64)>> {
        let txn = self.db.begin_read()?;
        let heads = txn.open_table(HEADS)?;
        let lengths = txn.open_table(CHAIN_LENGTHS)?;

        let mut out = Vec::new();
        for row in heads.iter()? {
            let (key, value) = row?;
            let key = key.value();

            if key.len() != CHAIN_KEY_LEN || !key.starts_with(owner.as_bytes()) {
                continue;
            }

            let device = DeviceId::from_slice(&key[32..])?;
            let head = ObjectId::from_slice(value.value())?;
            let length = lengths.get(key)?.map_or(0, |v| v.value());

            out.push((device, head, length));
        }

        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;

    /// What came after a date is told from what had come by then, one device's
    /// chain at a time. Sabotage: count the whole chain whatever the date.
    #[test]
    fn a_vault_says_how_much_of_a_log_had_come_by_a_date() {
        let (_dir, vault) = vault();
        let (user, first, other) = (keys(1), device(1), device(2));
        let owner = user.user_id();
        let mut previous = None;
        for (at, now) in [(1, 100), (2, 100), (3, 200)] {
            let one = segment(&user, &first, previous, at);
            previous = Some(one.segment_id);
            let txn = vault.db.begin_write().unwrap();
            assert!(put_in(&txn, &one, now).unwrap());
            txn.commit().unwrap();
        }
        let of = |device: &itsanas_crypto::DeviceKeys, then| {
            let length = vault.length_as_of(owner, device.device_id(), then);
            length.unwrap()
        };
        assert_eq!(
            [99, 100, 199, 200].map(|then| of(&first, then)),
            [0, 2, 2, 3]
        );
        assert_eq!(of(&other, 200), 0);
        vault.forget_owner(owner).unwrap();
        vault.put_segment(&segment(&user, &first, None, 1)).unwrap();
        assert_eq!(of(&first, 200), 0, "the dates of a forgotten log are kept");
    }

    #[test]
    fn a_segment_with_a_bad_signature_is_refused_before_it_is_stored() {
        // A host that stored unverified envelopes becomes a way to flood a
        // user's peers with garbage attributed to one of their devices.
        let (_dir, vault) = vault();
        let user = keys(3);
        let dev = device(3);

        let mut forged = segment(&user, &dev, None, 1);
        forged.sealed_body[0] ^= 0xFF;

        assert!(
            vault.put_segment(&forged).is_err(),
            "a segment with a broken signature was accepted for storage"
        );
        assert_eq!(
            vault.heads_for(user.user_id()).unwrap(),
            [] as [(itsanas_crypto::DeviceId, itsanas_crypto::ObjectId, u64); 0]
        );
    }

    #[test]
    fn a_chain_is_stored_and_served_in_order() {
        let (_dir, vault) = vault();
        let user = keys(4);
        let dev = device(4);

        let first = segment(&user, &dev, None, 1);
        let second = segment(&user, &dev, Some(first.segment_id), 2);
        let third = segment(&user, &dev, Some(second.segment_id), 3);

        for envelope in [&first, &second, &third] {
            assert!(vault.put_segment(envelope).unwrap());
        }

        let served = vault
            .segments_for(user.user_id(), dev.device_id(), None, 10)
            .unwrap();

        assert_eq!(served.len(), 3);
        assert_eq!(served[0].segment_id, first.segment_id);
        assert_eq!(served[1].segment_id, second.segment_id);
        assert_eq!(served[2].segment_id, third.segment_id);
        crate::oplog::validate_chain(&served).expect("the served chain must validate");
    }

    #[test]
    fn a_segment_that_does_not_continue_the_chain_is_refused() {
        // Otherwise a host can be induced to store a chain with a hole and then
        // serve that hole to a peer as though it were complete.
        let (_dir, vault) = vault();
        let user = keys(5);
        let dev = device(5);

        let first = segment(&user, &dev, None, 1);
        let second = segment(&user, &dev, Some(first.segment_id), 2);
        let third = segment(&user, &dev, Some(second.segment_id), 3);

        vault.put_segment(&first).unwrap();

        assert!(
            vault.put_segment(&third).is_err(),
            "a segment was stored on top of a chain it does not continue"
        );
        assert_eq!(
            vault
                .segments_for(user.user_id(), dev.device_id(), None, 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn re_offering_the_current_tip_is_accepted_as_a_no_op() {
        // Peers re-offer freely; there is no acknowledgement telling them to
        // stop. This must not be an error, and must not duplicate the segment.
        let (_dir, vault) = vault();
        let user = keys(6);
        let dev = device(6);
        let first = segment(&user, &dev, None, 1);

        assert!(vault.put_segment(&first).unwrap());
        assert!(!vault.put_segment(&first).unwrap());

        assert_eq!(
            vault
                .segments_for(user.user_id(), dev.device_id(), None, 10)
                .unwrap()
                .len(),
            1,
            "re-offering the tip duplicated it"
        );
    }

    #[test]
    fn resuming_after_a_segment_skips_what_the_caller_already_has() {
        let (_dir, vault) = vault();
        let user = keys(7);
        let dev = device(7);

        let first = segment(&user, &dev, None, 1);
        let second = segment(&user, &dev, Some(first.segment_id), 2);
        let third = segment(&user, &dev, Some(second.segment_id), 3);
        for envelope in [&first, &second, &third] {
            vault.put_segment(envelope).unwrap();
        }

        let served = vault
            .segments_for(user.user_id(), dev.device_id(), Some(first.segment_id), 10)
            .unwrap();

        assert_eq!(served.len(), 2);
        assert_eq!(served[0].segment_id, second.segment_id);

        // Resuming after the tip yields nothing.
        assert_eq!(
            vault
                .segments_for(user.user_id(), dev.device_id(), Some(third.segment_id), 10)
                .unwrap(),
            [] as [crate::oplog::SegmentEnvelope; 0]
        );
    }

    #[test]
    fn the_limit_caps_the_response() {
        let (_dir, vault) = vault();
        let user = keys(8);
        let dev = device(8);

        let mut previous = None;
        for sequence in 1..=5 {
            let envelope = segment(&user, &dev, previous, sequence);
            vault.put_segment(&envelope).unwrap();
            previous = Some(envelope.segment_id);
        }

        assert_eq!(
            vault
                .segments_for(user.user_id(), dev.device_id(), None, 2)
                .unwrap()
                .len(),
            2,
            "the limit was ignored, so one request can ask for unbounded work"
        );
    }

    #[test]
    fn resuming_after_an_unknown_segment_returns_nothing_rather_than_everything() {
        let (_dir, vault) = vault();
        let user = keys(9);
        let dev = device(9);
        vault.put_segment(&segment(&user, &dev, None, 1)).unwrap();

        let served = vault
            .segments_for(
                user.user_id(),
                dev.device_id(),
                Some(ObjectId::from_bytes([0xEE; 32])),
                10,
            )
            .unwrap();

        assert!(
            served.is_empty(),
            "an unknown resume point caused the whole chain to be re-sent"
        );
    }

    #[test]
    fn heads_are_reported_per_device_and_scoped_to_one_owner() {
        let (_dir, vault) = vault();
        let alice = keys(10);
        let bob = keys(11);
        let alice_laptop = device(10);
        let alice_pi = device(11);
        let bob_vm = device(12);

        let a1 = segment(&alice, &alice_laptop, None, 1);
        let a2 = segment(&alice, &alice_laptop, Some(a1.segment_id), 2);
        let p1 = segment(&alice, &alice_pi, None, 1);
        let b1 = segment(&bob, &bob_vm, None, 1);

        for envelope in [&a1, &a2, &p1, &b1] {
            vault.put_segment(envelope).unwrap();
        }

        let mut heads = vault.heads_for(alice.user_id()).unwrap();
        heads.sort_by_key(|(device, _, _)| device.to_bytes());

        assert_eq!(heads.len(), 2, "expected one head per Alice device");
        assert!(
            heads
                .iter()
                .all(|(device, _, _)| *device == alice_laptop.device_id()
                    || *device == alice_pi.device_id()),
            "Bob's device appeared in Alice's heads"
        );

        let laptop = heads
            .iter()
            .find(|(device, _, _)| *device == alice_laptop.device_id())
            .unwrap();
        assert_eq!(laptop.1, a2.segment_id);
        assert_eq!(laptop.2, 2);
    }

    #[test]
    fn one_owners_segments_are_never_served_under_another_owners_name() {
        let (_dir, vault) = vault();
        let alice = keys(12);
        let bob = keys(13);
        let dev = device(13);

        vault.put_segment(&segment(&alice, &dev, None, 1)).unwrap();

        assert!(
            vault
                .segments_for(bob.user_id(), dev.device_id(), None, 10)
                .unwrap()
                .is_empty(),
            "Alice's segments were served as Bob's"
        );
        assert_eq!(
            vault.heads_for(bob.user_id()).unwrap(),
            [] as [(itsanas_crypto::DeviceId, itsanas_crypto::ObjectId, u64); 0]
        );
    }
}
