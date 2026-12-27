//! What hosts hold for the accounts that rent their room, and the days they
//! proved it.
//!
//! A host and its buyer sign one hash of all that is held
//! ([`itsanas_crypto::held`]). Each coordinator, once a day, picks places in
//! it that nobody can foresee, and the host shows what is there. So a host is
//! tested by others than its buyer, also where nobody can dial it, and no
//! coordinator sees more than four pieces of sealed bytes.
//!
//! Each coordinator writes only its own row, and reads those of all.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_crypto::held::{Agreed, Proof};
use itsanas_crypto::{DeviceId, UserId, message_digest};
use redb::{ReadableTable, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

use super::Directory;
use super::feed::{Kind, mark};
use super::measure::PROBE_DAYS;
use crate::error::Result;

/// `device`, `owner` and coordinator, hashed -> [`Watched`].
pub(super) const HELD: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("held_for_buyers");

/// Places looked at in one day.
pub const LOOKED_AT: usize = 4;

/// Days without a proof, before a lease begins, after which what was seen is of
/// an earlier one.
const BEFORE: u32 = 7;

/// What one coordinator saw of what one host holds for one buyer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Watched {
    seat: DeviceId,
    pub(super) agreed: Agreed,
    /// The day it was first told.
    since: u32,
    /// The days all it asked for was shown, oldest first.
    proven: Vec<u32>,
}

impl Watched {
    fn key(&self) -> [u8; 32] {
        let held = self.agreed.held();
        name(held.device, held.owner, self.seat)
    }

    fn last_day(&self) -> u32 {
        self.proven
            .last()
            .map_or(self.since, |day| self.since.max(*day))
    }
}

fn name(device: DeviceId, owner: UserId, seat: DeviceId) -> [u8; 32] {
    let whole = [device.to_bytes(), owner.to_bytes(), seat.to_bytes()].concat();
    message_digest("itsanas v1 what a host holds", &whole)
}

/// What every coordinator saw together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) since: u32,
    pub(crate) proven: BTreeSet<u32>,
}

impl Kept {
    pub(crate) fn last_day(&self) -> u32 {
        self.proven
            .last()
            .map_or(self.since, |day| self.since.max(*day))
    }

    /// How many of the days `looked` from `from` to `until` it proved what it
    /// holds, per mille, two missed being nobody's fault; `None` when no whole
    /// day of it was looked at.
    pub(crate) fn share(&self, (from, until): (u32, u32), looked: &BTreeSet<u32>) -> Option<u16> {
        let first = from.max(self.since) + 1;
        if first >= until {
            return None;
        }
        let days: Vec<_> = looked.range(first..until).collect();
        let shown = days.iter().filter(|day| self.proven.contains(day)).count() + 2;
        let share = (shown * 1000).checked_div(days.len())?;
        Some(u16::try_from(share).unwrap_or(1000).min(1000))
    }
}

/// Every row kept, but one that does not decode.
fn rows(table: &impl ReadableTable<&'static [u8], &'static [u8]>) -> Result<Vec<Watched>> {
    let mut out = Vec::new();
    for row in table.iter()? {
        out.extend(postcard::from_bytes(row?.1.value()).ok());
    }
    Ok(out)
}

/// Erase what is kept about `id`, a device or an account, inside `txn`.
pub(super) fn forget(txn: &WriteTransaction, id: &[u8]) -> Result<()> {
    let mut table = txn.open_table(HELD)?;
    let gone: Vec<_> = rows(&table)?
        .into_iter()
        .filter(|row| {
            let held = row.agreed.held();
            held.device.as_bytes() == id || held.owner.as_bytes() == id
        })
        .collect();
    for row in gone {
        table.remove(row.key().as_slice())?;
    }
    Ok(())
}

/// A row another coordinator sent, if it is what it says.
pub(super) fn sent(key: &[u8; 32], value: &[u8]) -> Option<Watched> {
    postcard::from_bytes::<Watched>(value)
        .ok()
        .filter(|row| row.key() == *key && row.proven.len() <= PROBE_DAYS as usize)
}

impl Directory {
    fn watched(&self, key: &[u8; 32]) -> Result<Option<Watched>> {
        let txn = self.db.begin_read()?;
        let table = txn.open_table(HELD)?;
        let row = table.get(key.as_slice())?;
        Ok(row.and_then(|row| postcard::from_bytes(row.value()).ok()))
    }

    fn watch(&self, row: &Watched) -> Result<()> {
        let key = row.key();
        let txn = self.db.begin_write()?;
        txn.open_table(HELD)?
            .insert(key.as_slice(), postcard::to_stdvec(row)?.as_slice())?;
        mark(&txn, Kind::Held, &key)?;
        txn.commit()?;
        Ok(())
    }

    /// Take what a host and its buyer both signed, room being let between them
    /// since day `from`, unless something later is here: only one of the two
    /// may know of that. What is here then, and whether `seat` still has to
    /// see it proven on `today`.
    pub(crate) fn keep_held(
        &self,
        seat: DeviceId,
        agreed: &Agreed,
        (from, today): (u32, u32),
    ) -> Result<(Agreed, bool)> {
        let held = agreed.held();
        let Some(mut row) = self.watched(&name(held.device, held.owner, seat))? else {
            self.watch(&Watched {
                seat,
                agreed: agreed.clone(),
                since: today,
                proven: Vec::new(),
            })?;
            return Ok((agreed.clone(), true));
        };
        // Of an earlier lease of the same two.
        let begins = row.last_day().saturating_add(BEFORE) < from;
        if begins {
            row.since = today;
            row.proven.clear();
        }
        let follows = held.follows(row.agreed.held());
        if follows {
            row.agreed = agreed.clone();
        }
        if begins || follows {
            self.watch(&row)?;
        }
        let looks = row.proven.last() != Some(&today);
        Ok((row.agreed, looks))
    }

    /// Whether `device` showed what is at `offsets` of what it holds for
    /// `owner`: it is then `today`'s proof at `seat`.
    pub(crate) fn see_held(
        &self,
        seat: DeviceId,
        (device, owner): (DeviceId, UserId),
        proofs: &[Proof],
        (offsets, today): (impl Fn(&Agreed) -> [u64; LOOKED_AT], u32),
    ) -> Result<bool> {
        let Some(mut row) = self.watched(&name(device, owner, seat))? else {
            return Ok(false);
        };
        let held = row.agreed.held();
        let shown = proofs.len() == LOOKED_AT
            && offsets(&row.agreed)
                .iter()
                .zip(proofs)
                .all(|(offset, proof)| proof.proves(held, *offset));
        if shown && row.proven.last() != Some(&today) {
            row.proven.retain(|day| *day < today);
            row.proven.push(today);
            let excess = row.proven.len().saturating_sub(PROBE_DAYS as usize);
            row.proven.drain(..excess);
            self.watch(&row)?;
        }
        Ok(shown)
    }

    /// What the coordinators saw of what each host holds for each buyer.
    pub(crate) fn kept_for_buyers(&self) -> Result<BTreeMap<(DeviceId, UserId), Kept>> {
        let txn = self.db.begin_read()?;
        let mut out = BTreeMap::new();
        for row in rows(&txn.open_table(HELD)?)? {
            let held = row.agreed.held();
            let kept = out.entry((held.device, held.owner)).or_insert(Kept {
                since: row.since,
                proven: BTreeSet::new(),
            });
            kept.since = kept.since.min(row.since);
            kept.proven.extend(row.proven);
        }
        Ok(out)
    }

    /// Whether `device` and a machine of `owner` signed what it holds, as one of
    /// `seats` knows since day `from`.
    pub(crate) fn is_signed(
        &self,
        (device, owner): (DeviceId, UserId),
        from: u32,
        seats: &itsanas_ledger::Seats,
    ) -> Result<bool> {
        for seat in seats.all() {
            let row = self.watched(&name(device, owner, seat.device))?;
            if row.is_some_and(|row| row.last_day() >= from) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Forget what nobody proved for longer than days are kept: that room is
    /// rented no more.
    pub(crate) fn expire_held(&self, today: u32) -> Result<()> {
        let old = |row: &Watched| row.last_day().saturating_add(PROBE_DAYS) < today;
        let txn = self.db.begin_read()?;
        let gone: Vec<_> = rows(&txn.open_table(HELD)?)?
            .into_iter()
            .filter(old)
            .collect();
        if gone.is_empty() {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        for row in gone {
            txn.open_table(HELD)?.remove(row.key().as_slice())?;
            mark(&txn, Kind::Held, &row.key())?;
        }
        txn.commit()?;
        Ok(())
    }
}
