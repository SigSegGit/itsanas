//! Chunks of files that went into a private folder: sealed under the account's
//! key, which would open what the folder's password is there to close. Out of
//! the live set, so none is offered, copied or backed up; kept, because a
//! machine that was away may still name one, and then it is live again.

use std::sync::atomic::Ordering;

use itsanas_crypto::ChunkId;
use redb::{ReadableTable, ReadableTableMetadata, TableDefinition};

use super::{CHUNK_REFS, Index, UNREFERENCED};
use crate::error::Result;

/// Chunk -> when it was set apart.
pub(super) const SET_APART: TableDefinition<'_, &[u8], u64> = TableDefinition::new("set_apart");

impl Index {
    /// Set `chunks` apart, but those a file here names. How many were not
    /// before.
    pub(crate) fn set_apart(&self, chunks: &[ChunkId], now: u64) -> Result<usize> {
        let txn = self.db.begin_write()?;
        let mut new = 0;
        for chunk in chunks {
            let key = chunk.as_bytes().as_slice();
            {
                let mut refs = txn.open_table(CHUNK_REFS)?;
                if refs.get(key)?.is_some_and(|count| count.value() > 0) {
                    continue;
                }
                refs.remove(key)?;
                txn.open_table(UNREFERENCED)?.remove(key)?;
                let mut apart = txn.open_table(SET_APART)?;
                // The first date stays: what is read again is not newer.
                if apart.get(key)?.is_none() {
                    apart.insert(key, now)?;
                    new += 1;
                }
            }
            Self::purge_chunk_in(&txn, chunk)?;
        }
        txn.commit()?;
        self.kept.refs.fetch_add(1, Ordering::Release);
        Ok(new)
    }

    /// Have those apart that `wanted` says, and those a file here names again,
    /// be like any other; those `here` says are on this disk are listed as such.
    pub(crate) fn no_more_apart(
        &self,
        wanted: &dyn Fn(&ChunkId) -> bool,
        here: &dyn Fn(&ChunkId) -> bool,
        now: u64,
    ) -> Result<()> {
        let all = self.all_apart()?;
        let txn = self.db.begin_write()?;
        let mut moved = false;
        for (chunk, _) in &all {
            let key = chunk.as_bytes().as_slice();
            let mut refs = txn.open_table(CHUNK_REFS)?;
            let named = refs.get(key)?.is_some();
            if !named && !wanted(chunk) {
                continue;
            }
            txn.open_table(SET_APART)?.remove(key)?;
            moved = true;
            if !named && here(chunk) {
                refs.insert(key, 0)?;
                txn.open_table(UNREFERENCED)?.insert(key, now)?;
            }
        }
        if !moved {
            return Ok(txn.abort()?);
        }
        txn.commit()?;
        self.kept.refs.fetch_add(1, Ordering::Release);
        Ok(())
    }

    /// Whether `chunk` is apart: no file here named it since.
    pub(crate) fn is_apart(&self, chunk: &ChunkId) -> Result<bool> {
        let txn = self.db.begin_read()?;
        let key = chunk.as_bytes().as_slice();
        Ok(txn.open_table(SET_APART)?.get(key)?.is_some()
            && txn.open_table(CHUNK_REFS)?.get(key)?.is_none())
    }

    /// Whether any chunk is.
    pub(crate) fn any_apart(&self) -> Result<bool> {
        let txn = self.db.begin_read()?;
        Ok(!txn.open_table(SET_APART)?.is_empty()?)
    }

    /// Every chunk set apart, and since when.
    pub(crate) fn all_apart(&self) -> Result<Vec<(ChunkId, u64)>> {
        let txn = self.db.begin_read()?;
        let mut all = Vec::new();
        for row in txn.open_table(SET_APART)?.iter()? {
            let (key, since) = row?;
            all.push((ChunkId::from_slice(key.value())?, since.value()));
        }
        Ok(all)
    }
}
