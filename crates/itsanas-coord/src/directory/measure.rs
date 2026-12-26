//! What a host declares it keeps, and what this coordinator's own probes of
//! it found: a count per day over [`KEPT_DAYS`], one row per device, of which
//! the last [`PROBE_DAYS`] make its level.
//!
//! The declaration is the host's word and only decides how often it is
//! probed. The counts are the measure. Both go with the device's withdrawal
//! and the account's deletion.
//!
//! Each row starts with its format ([`MEASURE_FORMAT`]); a row of another
//! format, or one that does not decode, is read as absent and replaced at the
//! next write, so a later format never makes this build fail a listing.

use std::collections::BTreeSet;

use itsanas_crypto::DeviceId;
use redb::{ReadableTable, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

use super::Directory;
use super::feed::{Kind, mark};
use crate::error::Result;
use crate::protocol::Year;
use crate::service::PRESENCE_TTL;

/// Device -> [`DeclaredRecord`].
pub(super) const DECLARED: TableDefinition<'_, &[u8], &[u8]> =
    TableDefinition::new("declared_levels");
/// Device -> [`ProbeRecord`].
pub(super) const PROBED: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("probe_days");

/// Days of probes a device's level is taken over: what it did a year ago says
/// little of today.
pub const PROBE_DAYS: u32 = 90;

/// Days of probes kept per device: what its record of a year is read from, and
/// what bounds a row on disk.
pub const KEPT_DAYS: u32 = 365;

/// Probes a stretch of time needs before anything is said of it.
const ENOUGH_PROBES: u32 = 10;

const DAY: u64 = 86_400;

/// The format of the rows in this module's tables.
pub(super) const MEASURE_FORMAT: u8 = 1;

/// A host's declaration, as kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct DeclaredRecord {
    pub(super) format: u8,
    /// Per mille, or zero.
    pub(super) level: u16,
    /// The band of time zones it said, or none. Neither is no row.
    pub(super) band: Option<u8>,
}

/// One day of probes of one device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ProbeDay {
    /// Days since the Unix epoch, by this coordinator's clock.
    pub(super) day: u32,
    pub(super) probes: u16,
    pub(super) seen: u16,
}

/// The days of probes of one device, oldest first, at most [`KEPT_DAYS`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ProbeRecord {
    pub(super) format: u8,
    pub(super) days: Vec<ProbeDay>,
}

/// What [`Directory::measure_of`] returns: the declaration and the counts
/// over the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    /// What the device declared, per mille; zero for nothing.
    pub declared: u16,
    /// The band it said it is in.
    pub band: Option<u8>,
    /// Probes over the last [`PROBE_DAYS`].
    pub probes: u32,
    /// Those the device answered, as itself.
    pub seen: u32,
}

/// `days` once `today`'s probe is counted, and every day out of the window
/// dropped: never more than [`KEPT_DAYS`] entries, whatever the dates.
fn counted(mut days: Vec<ProbeDay>, today: u32, seen: bool) -> Vec<ProbeDay> {
    let oldest = today.saturating_sub(KEPT_DAYS - 1);
    // A day after today means this clock was set back: dropped with the rest
    // out of the window rather than kept to count for ever.
    days.retain(|day| day.day >= oldest && day.day <= today);
    match days.last_mut() {
        Some(last) if last.day == today => {
            last.probes = last.probes.saturating_add(1);
            last.seen = last.seen.saturating_add(u16::from(seen)).min(last.probes);
        }
        _ => days.push(ProbeDay {
            day: today,
            probes: 1,
            seen: u16::from(seen),
        }),
    }
    let excess = days.len().saturating_sub(KEPT_DAYS as usize);
    days.drain(..excess);
    days
}

/// A row of either table, if it decodes and is of this format.
fn read<T: for<'de> Deserialize<'de>>(bytes: &[u8], format: impl Fn(&T) -> u8) -> Option<T> {
    postcard::from_bytes::<T>(bytes)
        .ok()
        .filter(|row| format(row) == MEASURE_FORMAT)
}

/// Erase what this module keeps for the device `key`, inside `txn`.
pub(super) fn forget(txn: &WriteTransaction, key: &[u8]) -> Result<()> {
    txn.open_table(DECLARED)?.remove(key)?;
    txn.open_table(super::places::PLACES)?.remove(key)?;
    txn.open_table(super::places::SEEN_IN)?.remove(key)?;
    txn.open_table(PROBED)?.remove(key)?;
    super::held::forget(txn, key)?;
    Ok(())
}

impl Measure {
    /// What it was there of the time at least, per mille
    /// (`itsanas_placement::wilson_lower`); `None` with no probe.
    #[must_use]
    pub fn lower_bound(&self) -> Option<u16> {
        itsanas_placement::wilson_lower(self.seen, self.probes)
    }
}

impl Directory {
    /// Keep what `device` says of itself: what it keeps, per mille (zero for
    /// nothing), and its band. Saying nothing takes it back. Every host says
    /// it every hour, so the same thing again is not a write.
    pub fn declare(&self, device: DeviceId, level: u16, band: Option<u8>) -> Result<()> {
        let key = device.to_bytes();
        let said = (level != 0 || band.is_some()).then_some(DeclaredRecord {
            format: MEASURE_FORMAT,
            level,
            band,
        });
        if self.declaration(device)? == said {
            return Ok(());
        }
        let txn = self.db.begin_write()?;
        {
            let mut declared = txn.open_table(DECLARED)?;
            if let Some(record) = said {
                declared.insert(key.as_slice(), postcard::to_stdvec(&record)?.as_slice())?;
            } else {
                declared.remove(key.as_slice())?;
            }
        }
        mark(&txn, Kind::Declared, &key)?;
        txn.commit()?;
        Ok(())
    }

    /// What `device` said of itself, if anything.
    fn declaration(&self, device: DeviceId) -> Result<Option<DeclaredRecord>> {
        let txn = self.db.begin_read()?;
        let declared = txn.open_table(DECLARED)?;
        Ok(declared
            .get(device.to_bytes().as_slice())?
            .and_then(|value| read(value.value(), |row: &DeclaredRecord| row.format)))
    }

    /// What `device` declared, per mille; zero for nothing.
    pub fn declared(&self, device: DeviceId) -> Result<u16> {
        Ok(self.declaration(device)?.map_or(0, |row| row.level))
    }

    /// Count one probe of `device` on `today`, answered or not.
    pub fn record_probe(&self, device: DeviceId, today: u32, seen: bool) -> Result<()> {
        let key = device.to_bytes();
        let txn = self.db.begin_write()?;
        {
            let mut probed = txn.open_table(PROBED)?;
            let days = probed
                .get(key.as_slice())?
                .and_then(|value| read(value.value(), |row: &ProbeRecord| row.format))
                .map(|row| row.days)
                .unwrap_or_default();
            let record = ProbeRecord {
                format: MEASURE_FORMAT,
                days: counted(days, today, seen),
            };
            probed.insert(key.as_slice(), postcard::to_stdvec(&record)?.as_slice())?;
        }
        mark(&txn, Kind::Probes, &key)?;
        txn.commit()?;
        Ok(())
    }

    /// The declaration and the probes of `device` over the [`PROBE_DAYS`]
    /// up to `today`.
    pub fn measure_of(&self, device: DeviceId, today: u32) -> Result<Measure> {
        let said = self.declaration(device)?;
        let oldest = today.saturating_sub(PROBE_DAYS - 1);
        let mut measure = Measure {
            declared: said.map_or(0, |row| row.level),
            band: said.and_then(|row| row.band),
            ..Measure::default()
        };
        let days = self.probe_days(device)?;
        for day in days
            .iter()
            .filter(|day| (oldest..=today).contains(&day.day))
        {
            measure.probes += u32::from(day.probes);
            measure.seen += u32::from(day.seen);
        }
        Ok(measure)
    }

    /// The record of `device` over the [`KEPT_DAYS`] up to `today`.
    pub fn year_of(&self, device: DeviceId, today: u32) -> Result<Year> {
        let oldest = today.saturating_sub(KEPT_DAYS - 1);
        let mut year = Year::default();
        for day in self.probe_days(device)? {
            // Another coordinator's row may say anything.
            if (oldest..=today).contains(&day.day) && day.probes > 0 {
                year.days = year.days.saturating_add(1);
                year.missed = year.missed.saturating_add(u16::from(day.seen < day.probes));
            }
        }
        Ok(year)
    }

    /// The same as [`Self::measure_of`], with no probe counted once `device` is silent, or could not be
    /// probed, for too long: nothing would lower its figure any more.
    pub(crate) fn fresh_measure_of(&self, device: DeviceId, now: u64) -> Result<Measure> {
        let mut measure = self.measure_of(device, crate::service::today(now))?;
        let heard = self.last_seen(device)?.unwrap_or(0);
        let probed = self.probe_days(device)?.last().map_or(0, |last| last.day);
        // From the end of the last day it was probed on.
        let probed = (u64::from(probed) + 1) * DAY;
        if now.saturating_sub(heard.min(probed)) > PRESENCE_TTL {
            (measure.probes, measure.seen) = (0, 0);
        }
        Ok(measure)
    }

    /// How much of the time from `from` to `until` the probes found `device`,
    /// per mille, each day counting alike. `looked` are the days on which any
    /// device was probed: on one of them that `device` was not, it was silent
    /// for too long if the last probe before did not find it, and was not
    /// there; found then, nothing is known of that day. `None` when too little
    /// is known, never a guess against the host.
    pub(crate) fn there_between(
        &self,
        device: DeviceId,
        (from, until): (u64, u64),
        looked: &BTreeSet<u32>,
    ) -> Result<Option<u16>> {
        let day_of = |at: u64| u32::try_from(at / DAY).unwrap_or(u32::MAX);
        let (first, last) = (day_of(from), day_of(until.saturating_sub(1)));
        let kept = self.probe_days(device)?;
        let (mut dialled, mut days, mut sum) = (0, 0, 0);
        let mut found = true;
        for day in looked.range(..=last) {
            let probed = kept.iter().find(|kept| kept.day == *day && kept.probes > 0);
            if let Some(probed) = probed {
                found = probed.seen > 0;
            }
            if *day < first || (probed.is_none() && found) {
                continue;
            }
            days += 1;
            if let Some(probed) = probed {
                dialled += u32::from(probed.probes);
                // Another coordinator's row may say anything.
                sum += (u32::from(probed.seen) * 1000 / u32::from(probed.probes)).min(1000);
            }
        }
        // A machine nobody can dial for most of a month is not measured by
        // the days it chose to be found.
        if dialled < ENOUGH_PROBES || days * 2 < last - first + 1 {
            return Ok(None);
        }
        Ok(u16::try_from(sum / days).ok())
    }

    /// The days on which any device was probed, by any coordinator.
    pub(crate) fn days_looked(&self) -> Result<BTreeSet<u32>> {
        let txn = self.db.begin_read()?;
        let mut days = BTreeSet::new();
        for row in txn.open_table(PROBED)?.iter()? {
            let record = read(row?.1.value(), |row: &ProbeRecord| row.format);
            days.extend(record.iter().flat_map(|row| &row.days).map(|day| day.day));
        }
        Ok(days)
    }

    /// The days on which `device` was found by a probe.
    pub(crate) fn days_found(&self, device: DeviceId) -> Result<BTreeSet<u32>> {
        let days = self.probe_days(device)?.into_iter();
        Ok(days.filter(|day| day.seen > 0).map(|day| day.day).collect())
    }

    fn probe_days(&self, device: DeviceId) -> Result<Vec<ProbeDay>> {
        let txn = self.db.begin_read()?;
        let probed = txn.open_table(PROBED)?;
        let row = probed.get(device.to_bytes().as_slice())?;
        let record = row.and_then(|value| read(value.value(), |row: &ProbeRecord| row.format));
        Ok(record.map_or_else(Vec::new, |record| record.days))
    }

    /// The days of probes kept for `device`, for the bound's test.
    #[cfg(test)]
    pub(crate) fn probe_days_kept(&self, device: DeviceId) -> Result<usize> {
        Ok(self.probe_days(device)?.len())
    }
}
