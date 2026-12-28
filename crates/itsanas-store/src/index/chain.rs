//! This device's operation log: pending entries, the segment chain, and the
//! heads of other devices' chains applied or known.

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceId, ObjectId};
use redb::ReadableTable;

use super::{
    APPLIED, Index, KNOWN_HEADS, META, META_APPLIED_WITHOUT, META_CHAIN_LENGTH, META_HEAD_SEGMENT,
    META_NEXT_SEQUENCE, META_READING, META_SEALED_AGAIN, PENDING, SEGMENTS,
};
/// When segments of long logs last came, and how long each log is.
pub(crate) type Reading = (u64, Vec<(DeviceId, u64)>);

use crate::{
    error::{Result, StoreError},
    oplog::{LogEntry, SegmentEnvelope},
};

impl Index {
    // ------------------------------------------------------------- segments

    /// Record a log entry that has not yet been sealed into a segment.
    ///
    /// Also advances the next-sequence counter, in the same transaction, so two
    /// entries can never be handed the same sequence number even across a crash.
    pub fn push_pending(&self, entry: &LogEntry) -> Result<()> {
        let txn = self.db.begin_write()?;
        Self::push_pending_in(&txn, entry)?;
        txn.commit()?;
        Ok(())
    }

    /// [`Self::push_pending`], in the transaction that changes the file it
    /// speaks of.
    pub(super) fn push_pending_in(txn: &redb::WriteTransaction, entry: &LogEntry) -> Result<()> {
        let encoded = postcard::to_stdvec(entry)?;
        let mut pending = txn.open_table(PENDING)?;
        let mut meta = txn.open_table(META)?;
        pending.insert(entry.sequence, encoded.as_slice())?;
        meta.insert(
            META_NEXT_SEQUENCE,
            (entry.sequence + 1).to_le_bytes().as_slice(),
        )?;
        Ok(())
    }

    /// Have every entry of the log refused from now on, as a full disk does.
    #[cfg(test)]
    pub(crate) fn break_the_log_for_testing(&self) {
        let other: redb::TableDefinition<'_, &str, &str> = redb::TableDefinition::new("pending");
        let txn = self.db.begin_write().expect("write");
        txn.delete_table(PENDING).expect("delete");
        txn.open_table(other).expect("another table");
        txn.commit().expect("commit");
    }

    /// Entries waiting to be sealed, in sequence order.
    pub fn pending_entries(&self) -> Result<Vec<LogEntry>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(PENDING)?;

        let mut out = Vec::new();
        for row in table.iter()? {
            let (_, value) = row?;
            out.push(postcard::from_bytes(value.value())?);
        }
        Ok(out)
    }

    /// Append a segment to this device's chain and drop the pending entries it
    /// covers, atomically.
    ///
    /// Doing both in one transaction is the point. Committing the segment first
    /// and clearing pending afterwards would re-emit those entries in the next
    /// segment after a crash; clearing first would lose them outright.
    ///
    /// Rejects a segment whose `previous` does not match the current head, so
    /// the on-disk chain cannot develop a hole through a local bug.
    pub fn append_segment(&self, envelope: &SegmentEnvelope) -> Result<u64> {
        let encoded = envelope.encode()?;
        let txn = self.db.begin_write()?;
        let position;

        {
            let mut segments = txn.open_table(SEGMENTS)?;
            let mut pending = txn.open_table(PENDING)?;
            let mut meta = txn.open_table(META)?;

            let head = Self::read_object_id(&meta, META_HEAD_SEGMENT)?;
            if envelope.previous != head {
                return Err(StoreError::SegmentChainBroken {
                    segment: envelope.segment_id.short(),
                    expected: head.map_or_else(|| "none".to_owned(), |id| id.short()),
                    found: envelope
                        .previous
                        .map_or_else(|| "none".to_owned(), |id| id.short()),
                });
            }

            // Already sealed: a second segment holding them restarts the
            // sequence, and every peer refuses the chain from there on.
            if pending.remove(envelope.first_sequence)?.is_none() {
                return Err(StoreError::Corrupt(format!(
                    "segment {} seals entry {}, which is not pending",
                    envelope.segment_id.short(),
                    envelope.first_sequence
                )));
            }
            for sequence in envelope.first_sequence + 1..=envelope.last_sequence {
                pending.remove(sequence)?;
            }

            position = Self::read_u64(&meta, META_CHAIN_LENGTH)?;
            segments.insert(position, encoded.as_slice())?;

            meta.insert(META_CHAIN_LENGTH, (position + 1).to_le_bytes().as_slice())?;
            meta.insert(META_HEAD_SEGMENT, envelope.segment_id.as_bytes().as_slice())?;
            // Never let the counter go backwards: entries may already be
            // pending beyond this segment's range, and reusing a sequence
            // number would fork the log.
            let next = Self::read_u64(&meta, META_NEXT_SEQUENCE)?
                .max(envelope.last_sequence.saturating_add(1));
            meta.insert(META_NEXT_SEQUENCE, next.to_le_bytes().as_slice())?;
        }

        txn.commit()?;
        Ok(position)
    }

    /// Put `new` in place of `old`, the end of the chain from `position` on.
    /// Refused when the chain grew or changed since `old` was read. The ids of
    /// `old` are kept ([`Self::sealed_again`]).
    pub fn replace_segments(
        &self,
        position: u64,
        old: &[SegmentEnvelope],
        new: &[SegmentEnvelope],
    ) -> Result<()> {
        let txn = self.db.begin_write()?;
        {
            let mut segments = txn.open_table(SEGMENTS)?;
            let mut meta = txn.open_table(META)?;
            let head = Self::read_object_id(&meta, META_HEAD_SEGMENT)?;
            let length = Self::read_u64(&meta, META_CHAIN_LENGTH)?;
            let (Some(tip), Some(new_tip)) = (old.last(), new.last()) else {
                return Ok(());
            };
            if head != Some(tip.segment_id) || length != position + old.len() as u64 {
                return Err(StoreError::SegmentChainBroken {
                    segment: new_tip.segment_id.short(),
                    expected: tip.segment_id.short(),
                    found: head.map_or_else(|| "none".to_owned(), |id| id.short()),
                });
            }
            for at in position..length {
                segments.remove(at)?;
            }
            for (at, envelope) in (position..).zip(new) {
                segments.insert(at, envelope.encode()?.as_slice())?;
            }
            let mut again = meta
                .get(META_SEALED_AGAIN)?
                .map_or_else(Vec::new, |ids| ids.value().to_vec());
            for envelope in old {
                again.extend_from_slice(envelope.segment_id.as_bytes());
            }
            meta.insert(META_SEALED_AGAIN, again.as_slice())?;
            let length = position + new.len() as u64;
            meta.insert(META_CHAIN_LENGTH, length.to_le_bytes().as_slice())?;
            meta.insert(META_HEAD_SEGMENT, new_tip.segment_id.as_bytes().as_slice())?;
        }
        txn.commit()?;
        Ok(())
    }

    /// Whether `segment` was in this chain and was replaced.
    pub fn sealed_again(&self, segment: &ObjectId) -> Result<bool> {
        let id = segment.as_bytes();
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(META)?;
        Ok(meta
            .get(META_SEALED_AGAIN)?
            .is_some_and(|ids| ids.value().chunks_exact(id.len()).any(|known| known == id)))
    }

    /// The whole chain, oldest first, one segment in memory at a time.
    pub fn each_segment(&self, mut visit: impl FnMut(SegmentEnvelope) -> Result<()>) -> Result<()> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(SEGMENTS)?;
        for row in table.iter()? {
            visit(SegmentEnvelope::decode(row?.1.value())?)?;
        }
        Ok(())
    }

    /// A page of the chain ([`crate::vault::Vault::segments_page`]).
    pub fn segments_page(
        &self,
        after: Option<ObjectId>,
        limit: usize,
        max_bytes: usize,
    ) -> Result<Vec<SegmentEnvelope>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(SEGMENTS)?;
        crate::vault::segments_page(table.iter()?, after, limit, max_bytes)
    }

    /// The last segment of the chain.
    pub fn last_segment(&self) -> Result<Option<SegmentEnvelope>> {
        let txn = self.db.begin_read()?;
        txn.open_table(SEGMENTS)?
            .last()?
            .map(|(_, bytes)| SegmentEnvelope::decode(bytes.value()))
            .transpose()
    }

    /// The first segment of the chain.
    pub fn first_segment(&self) -> Result<Option<SegmentEnvelope>> {
        let txn = self.db.begin_read()?;
        txn.open_table(SEGMENTS)?
            .first()?
            .map(|(_, bytes)| SegmentEnvelope::decode(bytes.value()))
            .transpose()
    }

    /// The whole chain, oldest first.
    pub fn segments(&self) -> Result<Vec<SegmentEnvelope>> {
        let mut out = Vec::new();
        self.each_segment(|envelope| {
            out.push(envelope);
            Ok(())
        })?;
        Ok(out)
    }

    /// The most recent segment this device wrote.
    pub fn head_segment(&self) -> Result<Option<ObjectId>> {
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(META)?;
        Self::read_object_id(&meta, META_HEAD_SEGMENT)
    }

    /// The sequence number the next log entry should use.
    pub fn next_sequence(&self) -> Result<u64> {
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(META)?;
        Ok(Self::read_u64(&meta, META_NEXT_SEQUENCE)?.max(1))
    }

    /// How many segments the chain holds.
    pub fn chain_length(&self) -> Result<u64> {
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(META)?;
        Self::read_u64(&meta, META_CHAIN_LENGTH)
    }

    pub(super) fn read_u64(
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<u64> {
        match meta.get(key)? {
            Some(value) => {
                let bytes: [u8; 8] = value.value().try_into().map_err(|_| {
                    StoreError::Corrupt(format!("metadata key {key} is not 8 bytes"))
                })?;
                Ok(u64::from_le_bytes(bytes))
            }
            None => Ok(0),
        }
    }

    pub(super) fn read_object_id(
        meta: &impl ReadableTable<&'static str, &'static [u8]>,
        key: &str,
    ) -> Result<Option<ObjectId>> {
        match meta.get(key)? {
            Some(value) => Ok(Some(ObjectId::from_slice(value.value())?)),
            None => Ok(None),
        }
    }

    // ------------------------------------------------------- applied heads

    /// Record that each chain was applied up to that segment, by one replay of
    /// them all that left out the files `left` names, and no other chain was.
    pub fn set_applied_heads(
        &self,
        heads: &BTreeMap<DeviceId, ObjectId>,
        left: &[u8; 32],
    ) -> Result<()> {
        if heads.is_empty() {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        {
            let mut applied = txn.open_table(APPLIED)?;
            // A marker left from a replay that left out other files would say
            // that this one applied its chain.
            applied.retain(|_, _| false)?;
            txn.open_table(META)?
                .insert(META_APPLIED_WITHOUT, left.as_slice())?;
            for (device, head) in heads {
                applied.insert(device.as_bytes().as_slice(), head.as_bytes().as_slice())?;
            }
        }
        txn.commit()?;
        Ok(())
    }

    /// Record that `device` signed a chain at least `length` segments long.
    /// A shorter word than one already held changes nothing, and writes
    /// nothing (an older presence read again every round).
    pub fn note_known_head(&self, device: &DeviceId, length: u64) -> Result<()> {
        let key = device.as_bytes().as_slice();
        let held = self
            .db
            .begin_read()?
            .open_table(KNOWN_HEADS)?
            .get(key)?
            .map_or(0, |row| row.value());
        if length <= held {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        {
            txn.open_table(KNOWN_HEADS)?.insert(key, length)?;
        }
        txn.commit()?;
        Ok(())
    }

    /// Every device's chain length known from its own signed word.
    pub fn known_heads(&self) -> Result<Vec<(DeviceId, u64)>> {
        let txn = self.db.begin_read()?;
        let mut out = Vec::new();
        for row in txn.open_table(KNOWN_HEADS)?.iter()? {
            let (key, value) = row?;
            out.push((DeviceId::from_slice(key.value())?, value.value()));
        }
        Ok(out)
    }

    pub(crate) fn set_reading(&self, reading: &Reading) -> Result<()> {
        let encoded = postcard::to_stdvec(reading)?;
        let txn = self.db.begin_write()?;
        txn.open_table(META)?
            .insert(META_READING, encoded.as_slice())?;
        txn.commit()?;
        Ok(())
    }

    /// Unreadable, it is no note: nothing waits on it.
    pub(crate) fn reading(&self) -> Result<Option<Reading>> {
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(META)?;
        Ok(meta
            .get(META_READING)?
            .and_then(|row| postcard::from_bytes(row.value()).ok()))
    }

    /// What names the files the last replay marked as applied left out.
    pub fn applied_without(&self) -> Result<Option<[u8; 32]>> {
        let txn = self.db.begin_read()?;
        let meta = txn.open_table(META)?;
        Ok(meta
            .get(META_APPLIED_WITHOUT)?
            .and_then(|left| left.value().try_into().ok()))
    }

    /// The head this device last applied cleanly for `device`, if any.
    pub fn applied_head(&self, device: &DeviceId) -> Result<Option<ObjectId>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(APPLIED)?;
        match table.get(device.as_bytes().as_slice())? {
            Some(value) => Ok(Some(ObjectId::from_slice(value.value())?)),
            None => Ok(None),
        }
    }
}
