//! Which account the machines of others are of: two machines of one stranger
//! say no more of a copy than one, and enrolling a second costs nothing.

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceId, UserId};
use redb::{ReadableTable, TableDefinition};

use super::Index;
use crate::error::Result;

/// Device -> the account whose signed claim names it, as last read.
pub(super) const DEVICE_OWNERS: TableDefinition<'_, &[u8], &[u8]> =
    TableDefinition::new("device_owners");

impl Index {
    /// Remember the accounts of `devices`, from claims they signed. Nothing is
    /// written when all are known.
    pub(crate) fn note_owners(&self, devices: &BTreeMap<DeviceId, UserId>) -> Result<()> {
        let new = |(device, owner): &(&DeviceId, &UserId)| {
            let known = self.owner_of(device);
            known.map_or_else(
                |error| Some(Err(error)),
                |known| (known != Some(**owner)).then_some(Ok((**device, **owner))),
            )
        };
        let new: Vec<(DeviceId, UserId)> = (devices.iter())
            .filter_map(|row| new(&row))
            .collect::<Result<_>>()?;
        if new.is_empty() {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        {
            let mut owners = txn.open_table(DEVICE_OWNERS)?;
            for (device, owner) in &new {
                owners.insert(device.as_bytes().as_slice(), owner.as_bytes().as_slice())?;
            }
        }
        Ok(txn.commit()?)
    }

    /// The account `device` is of, if a claim said so.
    pub(crate) fn owner_of(&self, device: &DeviceId) -> Result<Option<UserId>> {
        let owners = self.db.begin_read()?.open_table(DEVICE_OWNERS)?;
        owner_in(&owners, device)
    }
}

pub(super) fn owner_in(
    owners: &impl ReadableTable<&'static [u8], &'static [u8]>,
    device: &DeviceId,
) -> Result<Option<UserId>> {
    let row = owners.get(device.as_bytes().as_slice())?;
    Ok(row.and_then(|row| Some(UserId::from_bytes(row.value().try_into().ok()?))))
}
