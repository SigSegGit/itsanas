//! The country each device says it is in, and the one its address is seen in.

use itsanas_crypto::DeviceId;
use itsanas_ledger::Country;
use redb::TableDefinition;
use serde::{Deserialize, Serialize};

use super::feed::{Kind, mark};
use super::{Directory, Pass};
use crate::error::{CoordError, Result};
use crate::place::{HELD_FOR, SignedPlace};

/// Device -> what it last said of its country ([`Said`]).
pub(super) const PLACES: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("places");

/// Device -> where its address is ([`Seen`]). Of this operator's own eyes: it
/// is not in what coordinators run by several people pass on.
pub(super) const SEEN_IN: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("seen_in");

/// How long an address must stay in another country before the machine is
/// taken to be there. Meanwhile nobody knows: it is what a VPN turned on and
/// off looks like.
pub const SETTLED_AFTER: u64 = 24 * 3600;

#[derive(Serialize, Deserialize)]
struct Said {
    signed: SignedPlace,
    /// The last country it said, and since when: one that says nothing for a
    /// while is still held to it.
    last: Option<(Country, u64)>,
}

/// A country, or none when the tables do not know the address.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    country: Option<Country>,
    /// Another its address was in since, and from when.
    next: Option<(Option<Country>, u64)>,
}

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
        let held: Option<Said> = self.read_place(PLACES, device)?;
        if held
            .as_ref()
            .is_some_and(|held| signed.place.at_unix <= held.signed.place.at_unix)
        {
            return Ok(false);
        }
        let before = held.and_then(|held| held.last);
        let last = match (signed.place.country, before) {
            // Taking it back is never refused.
            (None, before) => before,
            (Some(country), Some((last, since))) if country == last => Some((last, since)),
            (Some(_), Some((_, since))) if now < since.saturating_add(HELD_FOR) => {
                return Err(CoordError::Rejected(
                    "a machine changes country once in 36 hours at most",
                ));
            }
            (Some(country), _) => Some((country, now)),
        };
        let row = Said {
            signed: *signed,
            last,
        };
        let txn = pass.open(&self.db)?;
        txn.open_table(PLACES)?.insert(
            device.as_bytes().as_slice(),
            postcard::to_stdvec(&row)?.as_slice(),
        )?;
        pass.close(txn)?;
        Ok(true)
    }

    fn read_place<T: for<'de> Deserialize<'de>>(
        &self,
        table: TableDefinition<'_, &'static [u8], &'static [u8]>,
        device: DeviceId,
    ) -> Result<Option<T>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(table)?;
        Ok(match table.get(device.as_bytes().as_slice())? {
            Some(row) => Some(postcard::from_bytes(row.value())?),
            None => None,
        })
    }

    /// What `device` said of where it is.
    pub fn place_of(&self, device: DeviceId) -> Result<Option<SignedPlace>> {
        let said: Option<Said> = self.read_place(PLACES, device)?;
        Ok(said.map(|said| said.signed))
    }

    /// The country the address of `device` has been in for [`SETTLED_AFTER`].
    pub fn seen_in(&self, device: DeviceId) -> Result<Option<Country>> {
        let seen: Option<Seen> = self.read_place(SEEN_IN, device)?;
        Ok(seen
            .filter(|seen| seen.next.is_none())
            .and_then(|seen| seen.country))
    }

    /// The address of `device` is in `country` at `now`, or in none that is
    /// known.
    pub fn note_seen_in(&self, device: DeviceId, country: Option<Country>, now: u64) -> Result<()> {
        let held: Option<Seen> = self.read_place(SEEN_IN, device)?;
        // Nothing is believed at first sight: a machine that enrols behind a
        // VPN is not where the VPN is.
        let was = held.unwrap_or_default();
        let seen = if was.country == country {
            Seen { next: None, ..was }
        } else {
            match was.next {
                Some((next, since)) if next == country => {
                    if now.saturating_sub(since) < SETTLED_AFTER {
                        was
                    } else {
                        Seen {
                            country,
                            next: None,
                        }
                    }
                }
                _ => Seen {
                    next: Some((country, now)),
                    ..was
                },
            }
        };
        if held == Some(seen) {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        txn.open_table(SEEN_IN)?.insert(
            device.as_bytes().as_slice(),
            postcard::to_stdvec(&seen)?.as_slice(),
        )?;
        mark(&txn, Kind::Seen, device.as_bytes())?;
        txn.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine at home that turns a VPN on and off, and one that moved.
    /// Sabotages: believe the last address at once; the first one; go on believing
    /// the last that was known.
    #[test]
    fn red_team_an_address_that_jumps_from_country_to_country_is_in_none() {
        let dir = tempfile::tempdir().unwrap();
        let directory = Directory::open(dir.path().join("d.redb")).unwrap();
        let device = DeviceId::from_bytes([3; 32]);
        let hour = 3600;
        let from = |country: &str, at: u64| {
            directory
                .note_seen_in(device, country.parse().ok(), at * hour)
                .unwrap();
            directory
                .seen_in(device)
                .unwrap()
                .map(|country| country.to_string())
        };
        assert_eq!(directory.seen_in(device).unwrap(), None);
        assert_eq!(from("NL", 0), None, "enrolled behind a VPN");
        assert_eq!(from("FR", 1), None);
        assert_eq!(from("FR", 25).as_deref(), Some("FR"));
        assert_eq!(from("NL", 26), None, "the VPN is on");
        assert_eq!(from("US", 27), None, "and goes elsewhere");
        assert_eq!(from("FR", 28).as_deref(), Some("FR"), "and off");
        assert_eq!(from("PT", 40), None);
        assert_eq!(from("PT", 63), None, "a day is not over");
        assert_eq!(from("PT", 64).as_deref(), Some("PT"), "it moved");
        assert_eq!(from("-", 65), None, "an address nobody knows");
        assert_eq!(from("-", 90), None);
        assert_eq!(from("PT", 91), None, "a day again");
    }
}
