//! This account's device roster: who is a member, who was revoked.

use itsanas_crypto::{DeviceId, LogEnd};
use redb::{ReadableTable, ReadableTableMetadata};
use serde::{Deserialize, Serialize};

use super::{FILES, Index, ROSTER, TOMBSTONES, WITHDRAWN};
use crate::{
    error::Result,
    oplog::{FileEntry, Tombstone},
};

/// What is known of a withdrawn device's log.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Withdrawn {
    /// Where the account's machines had read it, the farthest first.
    pub(crate) ends: Vec<LogEnd>,
    /// How long the device had said it was, when more than was here; 0 once
    /// all of that came.
    pub(crate) awaited: u64,
    /// When it was withdrawn, by the clock of the machine that signed it.
    pub(crate) issued: u64,
    /// Whether the vault was looked at: not while its disk is away.
    pub(crate) settled: bool,
}

impl Index {
    /// Admit `device` to this account's roster, or mark it revoked. The
    /// caller has verified the claim's signature against this account; a
    /// revocation is never undone by a later admission.
    ///
    /// # Errors
    ///
    /// If the index cannot be written.
    pub fn admit_member(&self, device: &DeviceId, revoked: bool) -> Result<()> {
        // Every round admits the same members again: a row that already says
        // what this would write is not written (no commit).
        let current = self
            .db
            .begin_read()?
            .open_table(ROSTER)?
            .get(device.as_bytes().as_slice())?
            .map(|row| row.value());
        if current == Some(0) || current == Some(u8::from(!revoked)) {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        {
            let mut roster = txn.open_table(ROSTER)?;
            let key = device.as_bytes().as_slice();
            let already_revoked = roster.get(key)?.is_some_and(|row| row.value() == 0);
            if !already_revoked {
                roster.insert(key, u8::from(!revoked))?;
            }
        }
        txn.commit()?;
        Ok(())
    }

    /// Mark `device` withdrawn, and what is known of its log, in one commit.
    pub(crate) fn withdraw(&self, device: &DeviceId, known: &Withdrawn) -> Result<()> {
        let encoded = postcard::to_stdvec(known)?;
        let key = device.as_bytes().as_slice();
        let txn = self.db.begin_write()?;
        txn.open_table(ROSTER)?.insert(key, 0)?;
        txn.open_table(WITHDRAWN)?.insert(key, encoded.as_slice())?;
        txn.commit()?;
        Ok(())
    }

    /// What is known of the log of `device`, withdrawn; `None` when nothing
    /// was looked for yet, or what was written does not read.
    pub(crate) fn withdrawn(&self, device: &DeviceId) -> Result<Option<Withdrawn>> {
        let txn = self.db.begin_read()?;
        let row = txn
            .open_table(WITHDRAWN)?
            .get(device.as_bytes().as_slice())?;
        Ok(row.and_then(|row| postcard::from_bytes(row.value()).ok()))
    }

    /// The latest write of `device` that a file or a delete here came after,
    /// or is; 0 when there is none.
    pub(crate) fn newest_seen_of(&self, device: &DeviceId) -> Result<u64> {
        let txn = self.db.begin_read()?;
        let mut newest = 0;
        for row in txn.open_table(FILES)?.iter()? {
            let entry: FileEntry = postcard::from_bytes(row?.1.value())?;
            newest = newest.max(entry.version.get(device));
        }
        for row in txn.open_table(TOMBSTONES)?.iter()? {
            let gone: Tombstone = postcard::from_bytes(row?.1.value())?;
            newest = newest.max(gone.version.get(device));
        }
        Ok(newest)
    }

    /// Whether the roster has any row: an unarmed roster (a store no claim
    /// was ever admitted to, which a node never is once open) gates nothing.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn roster_armed(&self) -> Result<bool> {
        let txn = self.db.begin_read()?;
        Ok(!txn.open_table(ROSTER)?.is_empty()?)
    }

    /// Whether `device` was withdrawn from this account: its roster row says
    /// revoked, for good.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn is_revoked(&self, device: &DeviceId) -> Result<bool> {
        let txn = self.db.begin_read()?;
        Ok(txn
            .open_table(ROSTER)?
            .get(device.as_bytes().as_slice())?
            .is_some_and(|row| row.value() == 0))
    }

    /// The live members of this account's roster.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn members(&self) -> Result<Vec<DeviceId>> {
        self.rostered(1)
    }

    /// The devices withdrawn from this account.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn revoked(&self) -> Result<Vec<DeviceId>> {
        self.rostered(0)
    }

    fn rostered(&self, as_what: u8) -> Result<Vec<DeviceId>> {
        let txn = self.db.begin_read()?;
        let mut out = Vec::new();
        for row in txn.open_table(ROSTER)?.iter()? {
            let (key, value) = row?;
            if value.value() == as_what {
                out.push(DeviceId::from_slice(key.value())?);
            }
        }
        Ok(out)
    }

    /// Whether `device` is a live member of this account's roster.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn is_member(&self, device: &DeviceId) -> Result<bool> {
        let txn = self.db.begin_read()?;
        Ok(txn
            .open_table(ROSTER)?
            .get(device.as_bytes().as_slice())?
            .is_some_and(|row| row.value() == 1))
    }
}
