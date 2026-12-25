//! What a host declares it keeps, and what this coordinator's own probes of
//! it found: a count per day over [`PROBE_DAYS`], one row per device.
//!
//! The declaration is the host's word and only decides how often it is
//! probed. The counts are the measure. Both go with the device's withdrawal
//! and the account's deletion.
//!
//! Each row starts with its format ([`MEASURE_FORMAT`]); a row of another
//! format, or one that does not decode, is read as absent and replaced at the
//! next write, so a later format never makes this build fail a listing.

use itsanas_crypto::DeviceId;
use redb::{ReadableTable, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

use super::Directory;
use super::feed::{Kind, mark};
use crate::error::Result;

/// Device -> [`DeclaredRecord`].
pub(super) const DECLARED: TableDefinition<'_, &[u8], &[u8]> =
    TableDefinition::new("declared_levels");
/// Device -> [`ProbeRecord`].
pub(super) const PROBED: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("probe_days");

/// Days of probes kept per device: what a measure is taken over, and what
/// bounds a row on disk.
pub const PROBE_DAYS: u32 = 90;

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

/// The days of probes of one device, oldest first, at most [`PROBE_DAYS`].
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
/// dropped: never more than [`PROBE_DAYS`] entries, whatever the dates.
fn counted(mut days: Vec<ProbeDay>, today: u32, seen: bool) -> Vec<ProbeDay> {
    let oldest = today.saturating_sub(PROBE_DAYS - 1);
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
    let excess = days.len().saturating_sub(PROBE_DAYS as usize);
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
    Ok(())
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
        let key = device.to_bytes();
        let said = self.declaration(device)?;
        let txn = self.db.begin_read()?;
        let oldest = today.saturating_sub(PROBE_DAYS - 1);
        let mut measure = Measure {
            declared: said.map_or(0, |row| row.level),
            band: said.and_then(|row| row.band),
            ..Measure::default()
        };
        if let Some(record) = txn
            .open_table(PROBED)?
            .get(key.as_slice())?
            .and_then(|value| read(value.value(), |row: &ProbeRecord| row.format))
        {
            for day in record
                .days
                .iter()
                .filter(|day| day.day >= oldest && day.day <= today)
            {
                measure.probes += u32::from(day.probes);
                measure.seen += u32::from(day.seen);
            }
        }
        Ok(measure)
    }

    /// The days of probes kept for `device`, for the bound's test.
    #[cfg(test)]
    pub(crate) fn probe_days_kept(&self, device: DeviceId) -> Result<usize> {
        let txn = self.db.begin_read()?;
        Ok(txn
            .open_table(PROBED)?
            .get(device.to_bytes().as_slice())?
            .and_then(|value| read(value.value(), |row: &ProbeRecord| row.format))
            .map_or(0, |row| row.days.len()))
    }
}
