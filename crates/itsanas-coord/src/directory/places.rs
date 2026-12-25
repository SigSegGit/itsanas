//! The country each device says it is in.

use itsanas_crypto::DeviceId;
use redb::TableDefinition;

use super::{Directory, Pass};
use crate::error::{CoordError, Result};
use crate::place::{HELD_FOR, SignedPlace};

/// Device -> when its country last changed here, and its signed word.
pub(super) const PLACES: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("places");

impl Directory {
    pub(crate) fn place_as(&self, signed: &SignedPlace, (now, pass): (u64, Pass)) -> Result<bool> {
        signed.verify(now)?;
        let device = signed.place.device;
        let claim = self
            .claim_for(device)?
            .filter(|claim| !claim.claim.revoked)
            .ok_or_else(|| CoordError::UnclaimedDevice(device.short()))?;
        if self.is_suspended(claim.claim.owner)? {
            return Err(CoordError::Suspended);
        }
        let mut since = now;
        if let Some((changed, held)) = self.place_row(device)? {
            if signed.place.at_unix <= held.place.at_unix {
                return Ok(false);
            }
            if signed.place.country == held.place.country {
                since = changed;
            } else if now < changed.saturating_add(HELD_FOR) {
                return Err(CoordError::Rejected(
                    "a machine changes country once in 36 hours at most",
                ));
            }
        }
        let txn = pass.open(&self.db)?;
        txn.open_table(PLACES)?.insert(
            device.as_bytes().as_slice(),
            postcard::to_stdvec(&(since, signed))?.as_slice(),
        )?;
        pass.close(txn)?;
        Ok(true)
    }

    fn place_row(&self, device: DeviceId) -> Result<Option<(u64, SignedPlace)>> {
        let txn = self.db.begin_read()?;
        let places = txn.open_table(PLACES)?;
        Ok(match places.get(device.as_bytes().as_slice())? {
            Some(row) => Some(postcard::from_bytes(row.value())?),
            None => None,
        })
    }

    /// What `device` said of where it is.
    pub fn place_of(&self, device: DeviceId) -> Result<Option<SignedPlace>> {
        Ok(self.place_row(device)?.map(|(_, signed)| signed))
    }
}
