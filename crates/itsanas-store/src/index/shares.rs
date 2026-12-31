//! How much of this account each other machine holds: one row per machine,
//! read from the counts the ledger keeps, never from a walk of its records.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_crypto::{ChunkId, DeviceId};
use redb::ReadableTable;

use super::{
    DEVICE_SEEN, DRAINING, HOLDER_COUNTS, HOLDERS, Index, RELIABILITY, counted_in, coverage::told,
};
use crate::{
    error::Result,
    holders::{self, HeldBy},
};

impl Index {
    /// Every machine recorded as holding some of this account, most first.
    ///
    /// `counted` is the rule [`Index::coverage`] counts a copy by: heard from
    /// within [`holders::CONFIRMED_FOR`], neither draining nor paused. The cost
    /// is one row per machine: `HOLDER_COUNTS` is kept with every record.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn held_by_each(&self, now: u64) -> Result<Vec<HeldBy>> {
        let txn = self.db.begin_read()?;
        let counts = txn.open_table(HOLDER_COUNTS)?;
        let seen = txn.open_table(DEVICE_SEEN)?;
        let draining = txn.open_table(DRAINING)?;
        let reliability = txn.open_table(RELIABILITY)?;
        let fresh_since = now.saturating_sub(holders::CONFIRMED_FOR);
        let mut out = Vec::new();
        for row in counts.iter()? {
            let (key, value) = row?;
            let chunks = value.value();
            if chunks == 0 {
                continue;
            }
            let device = DeviceId::from_slice(key.value())?;
            let last_seen = seen.get(key.value())?.map(|v| v.value());
            let counted = last_seen.is_some_and(|at| told(at, fresh_since, now))
                && counted_in(&draining, &reliability, &device, now)?;
            out.push(HeldBy {
                device,
                chunks,
                counted,
                last_seen,
            });
        }
        out.sort_by(|a, b| b.chunks.cmp(&a.chunks).then(a.device.cmp(&b.device)));
        Ok(out)
    }

    /// Of `chunks`, how many are distinct, and how many of those each other
    /// machine is recorded as holding: one read, each chunk once however
    /// often the list names it.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn holders_of_chunks(&self, chunks: &[ChunkId]) -> Result<(u64, Vec<(DeviceId, u64)>)> {
        let distinct: BTreeSet<&ChunkId> = chunks.iter().collect();
        let txn = self.db.begin_read()?;
        let table = txn.open_table(HOLDERS)?;
        let mut held: BTreeMap<DeviceId, u64> = BTreeMap::new();
        for chunk in &distinct {
            for row in table.range(
                holders::range_start(chunk).as_slice()..=holders::range_end(chunk).as_slice(),
            )? {
                let (key, _) = row?;
                if let Some((_, device)) = holders::split(key.value()) {
                    *held.entry(device).or_default() += 1;
                }
            }
        }
        let mut held: Vec<(DeviceId, u64)> = held.into_iter().collect();
        held.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok((distinct.len() as u64, held))
    }
}
