//! This device's own log, longer elsewhere than here
//! ([`crate::Store::take_own_log`]).

use std::collections::BTreeSet;

use itsanas_crypto::DeviceId;
use redb::ReadableTable;

use super::{
    FILES, HOLDER_COUNTS, Index, KNOWN_HEADS, META, META_ALONE, META_CHAIN_LENGTH, META_COUNTED,
    META_DOUBTED, META_HEAD_SEGMENT, META_NEXT_SEQUENCE, META_OWN_UNREAD, META_PUT_BACK, PENDING,
    SEGMENTS, TOMBSTONES,
};
use crate::{
    error::Result,
    oplog::{FileEntry, LogEntry, SegmentEnvelope, Tombstone},
    version::VersionVector,
};

/// What waited to be sealed, numbered again after a log taken back.
#[derive(Debug, Default)]
pub(crate) struct Renumbered {
    /// All of it, in order.
    pub(crate) pending: Vec<LogEntry>,
    /// Each version this device wrote so, by its path: what it was, and is.
    pub(crate) moved: Vec<(String, VersionVector, VersionVector)>,
}

impl Index {
    /// Append `rest`, segments of this device's chain written before its disk
    /// was put back to an older image, checked by the caller, with `renumbered`
    /// in place of what waits, and note when, and that they are to be applied:
    /// all in one go. False, and nothing done, when the chain moved.
    ///
    /// The caller holds the store's turn, so nothing is added to what waits.
    pub(crate) fn take_own_segments(
        &self,
        rest: &[SegmentEnvelope],
        renumbered: &Renumbered,
        now: u64,
    ) -> Result<bool> {
        let (Some(first), Some(last)) = (rest.first(), rest.last()) else {
            return Ok(false);
        };
        let txn = self.db.begin_write()?;
        {
            let mut segments = txn.open_table(SEGMENTS)?;
            let mut meta = txn.open_table(META)?;
            if Self::read_object_id(&meta, META_HEAD_SEGMENT)? != first.previous {
                return Ok(false);
            }
            let position = Self::read_u64(&meta, META_CHAIN_LENGTH)?;
            for (at, envelope) in (position..).zip(rest) {
                segments.insert(at, envelope.encode()?.as_slice())?;
            }
            let mut pending = txn.open_table(PENDING)?;
            pending.retain(|_, _| false)?;
            for entry in &renumbered.pending {
                pending.insert(entry.sequence, postcard::to_stdvec(entry)?.as_slice())?;
            }
            // What is written next is numbered after what was.
            let end = renumbered.pending.last();
            let end = end.map_or(last.last_sequence, |entry| entry.sequence);
            let next = Self::read_u64(&meta, META_NEXT_SEQUENCE)?.max(end.saturating_add(1));
            let length = position + rest.len() as u64;
            for (key, value) in [(META_CHAIN_LENGTH, length), (META_NEXT_SEQUENCE, next)] {
                meta.insert(key, value.to_le_bytes().as_slice())?;
            }
            meta.insert(META_HEAD_SEGMENT, last.segment_id.as_bytes().as_slice())?;
            meta.insert(META_PUT_BACK, now.to_le_bytes().as_slice())?;
            if meta.get(META_OWN_UNREAD)?.is_none() {
                meta.insert(META_OWN_UNREAD, position.to_le_bytes().as_slice())?;
            }
        }
        Self::move_versions(&txn, &renumbered.moved)?;
        txn.commit()?;
        Ok(true)
    }

    fn move_versions(
        txn: &redb::WriteTransaction,
        moved: &[(String, VersionVector, VersionVector)],
    ) -> Result<()> {
        let mut files = txn.open_table(FILES)?;
        let mut tombstones = txn.open_table(TOMBSTONES)?;
        for (path, was, is) in moved {
            let file = files.get(path.as_str())?;
            let file = file.map(|row| postcard::from_bytes::<FileEntry>(row.value()));
            if let Some(mut file) = file.transpose()?.filter(|file| file.version == *was) {
                file.version = is.clone();
                files.insert(path.as_str(), postcard::to_stdvec(&file)?.as_slice())?;
            }
            let gone = tombstones.get(path.as_str())?;
            let gone = gone.map(|row| postcard::from_bytes::<Tombstone>(row.value()));
            if let Some(mut gone) = gone.transpose()?.filter(|gone| gone.version == *was) {
                gone.version = is.clone();
                tombstones.insert(path.as_str(), postcard::to_stdvec(&gone)?.as_slice())?;
            }
        }
        Ok(())
    }

    /// Where the segments [`Self::take_own_segments`] took and that are still to
    /// be applied start, if there are some.
    pub(crate) fn own_log_unread(&self) -> Result<Option<u64>> {
        let txn = self.db.begin_read()?;
        let from = txn.open_table(META)?.get(META_OWN_UNREAD)?;
        // A version before this one noted that there are, not where.
        Ok(from.map(|row| row.value().try_into().map_or(0, u64::from_le_bytes)))
    }

    /// They were, in a replay of the first `length` segments of the chain:
    /// unless it grew since.
    pub(crate) fn note_own_log_read(&self, length: u64) -> Result<()> {
        let txn = self.db.begin_write()?;
        {
            let mut meta = txn.open_table(META)?;
            if Self::read_u64(&meta, META_CHAIN_LENGTH)? != length {
                return Ok(());
            }
            meta.remove(META_OWN_UNREAD)?;
        }
        txn.commit()?;
        Ok(())
    }

    /// The segments of the chain from `position` on, oldest first.
    pub(crate) fn segments_from(&self, position: u64) -> Result<Vec<SegmentEnvelope>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(SEGMENTS)?;
        let rows = table.range(position..)?;
        rows.map(|row| SegmentEnvelope::decode(row?.1.value()))
            .collect()
    }

    /// When this disk was seen to have been put back, if that still stands.
    pub(crate) fn put_back_at(&self) -> Result<Option<u64>> {
        self.date(META_PUT_BACK)
    }

    /// Since when nothing is sealed for want of a machine to compare the log
    /// with, over every run since it last was.
    pub(crate) fn alone_since(&self) -> Result<Option<u64>> {
        self.date(META_ALONE)
    }

    /// The machines whose word on this log's end was taken once already.
    pub(crate) fn doubted(&self) -> Result<BTreeSet<DeviceId>> {
        let txn = self.db.begin_read()?;
        let Some(row) = txn.open_table(META)?.get(META_DOUBTED)? else {
            return Ok(BTreeSet::new());
        };
        let (ids, _) = row.value().as_chunks::<32>();
        Ok(ids.iter().copied().map(DeviceId::from_bytes).collect())
    }

    pub(crate) fn note_doubted(&self, them: &BTreeSet<DeviceId>) -> Result<()> {
        let bytes: Vec<u8> = them.iter().flat_map(|one| one.to_bytes()).collect();
        let txn = self.db.begin_write()?;
        txn.open_table(META)?
            .insert(META_DOUBTED, bytes.as_slice())?;
        txn.commit()?;
        Ok(())
    }

    fn date(&self, key: &str) -> Result<Option<u64>> {
        let txn = self.db.begin_read()?;
        let at = txn.open_table(META)?.get(key)?;
        Ok(at.and_then(|row| row.value().try_into().ok().map(u64::from_le_bytes)))
    }

    /// How far a version written here counts this device, when that is further
    /// than its log.
    pub(crate) fn counted(&self) -> Result<u64> {
        let txn = self.db.begin_read()?;
        Self::read_u64(&txn.open_table(META)?, META_COUNTED)
    }

    pub(crate) fn note_counted(&self, most: u64) -> Result<()> {
        self.note_date(META_COUNTED, Some(most))
    }

    /// Note that this disk was put back, seen at `now`; or, with `None`, that
    /// all that can be known of it is.
    pub(crate) fn note_put_back(&self, now: Option<u64>) -> Result<()> {
        self.note_date(META_PUT_BACK, now)
    }

    /// Note since when the log waits ([`Self::alone_since`]); `None` once it was
    /// compared.
    pub(crate) fn note_alone(&self, since: Option<u64>) -> Result<()> {
        self.note_date(META_ALONE, since)
    }

    fn note_date(&self, key: &str, at: Option<u64>) -> Result<()> {
        let txn = self.db.begin_write()?;
        {
            let mut meta = txn.open_table(META)?;
            match at {
                Some(at) => meta.insert(key, at.to_le_bytes().as_slice())?,
                None => meta.remove(key)?,
            };
        }
        txn.commit()?;
        Ok(())
    }

    /// Forget what a presence of `device` said of the length of its log.
    pub(crate) fn forget_known_head(&self, device: &DeviceId) -> Result<()> {
        let txn = self.db.begin_write()?;
        txn.open_table(KNOWN_HEADS)?
            .remove(device.as_bytes().as_slice())?;
        txn.commit()?;
        Ok(())
    }

    /// The machines that may hold this device's log: the account's other ones,
    /// and those recorded as holding some of it. Not one withdrawn, which nothing
    /// dials any more.
    pub(crate) fn may_hold_the_log(&self, mine: &DeviceId) -> Result<BTreeSet<DeviceId>> {
        let mut all: BTreeSet<DeviceId> = self.members()?.into_iter().collect();
        let gone = self.revoked()?;
        let txn = self.db.begin_read()?;
        for row in txn.open_table(HOLDER_COUNTS)?.iter()? {
            let (device, count) = row?;
            if count.value() > 0 {
                all.insert(DeviceId::from_slice(device.value())?);
            }
        }
        all.retain(|one| one != mine && !gone.contains(one));
        Ok(all)
    }
}
