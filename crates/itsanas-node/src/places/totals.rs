//! What each machine of the account gives, keeps and has left, so a person
//! sees the whole account from any one of them.
//!
//! A row of its own in the list the positions travel in, after the versions:
//! signed by the machine it speaks of and sealed for the account. A machine of
//! an older version skips it, and says none itself.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::PoisonError;

use itsanas_crypto::DeviceId;
use serde::{Deserialize, Serialize};

use super::{Said, WRITING, read_or_empty};
use crate::error::Result;
use crate::node::Node;

/// In a node's home, the sealed figures.
pub const TOTALS_FILE: &str = "machine-totals";

/// Figures that moved are said again no sooner than this: a round runs every
/// few seconds, and each row said is written by every machine.
const MOVED_AFTER: u64 = 60 * 60;

/// Figures that did not move are said again after this, so that the others
/// know them for current.
const SAID_AGAIN: u64 = 24 * 60 * 60;

/// No figure of one machine is larger: an exbibyte.
const MOST: u64 = 1 << 60;

/// What one machine says of its space, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Offered to other accounts.
    pub given: u64,
    /// Held for them.
    pub held: u64,
    /// This account's files, kept there.
    pub own: u64,
    /// Of those, about how much no other machine holds yet.
    pub alone: u64,
    /// Free on the disk that holds them.
    pub free: Option<u64>,
}

impl Totals {
    fn credible(&self) -> bool {
        [self.given, self.held, self.own, self.free.unwrap_or(0)]
            .iter()
            .all(|bytes| *bytes <= MOST)
            && self.alone <= self.own
    }
}

/// "These are my figures", said by the machine itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Counted {
    pub(super) device: DeviceId,
    /// Higher is newer, per machine.
    pub(super) seq: u64,
    pub(super) totals: Totals,
    /// When it counted them, by its own clock.
    pub(super) at_unix: u64,
}

impl Said for Counted {
    const DOMAIN: &'static str = "itsanas v1 machine totals";
    const PURPOSE: &'static str = "machine-totals";

    fn signer(&self) -> DeviceId {
        self.device
    }
}

type Known = BTreeMap<DeviceId, (Counted, Vec<u8>)>;

impl Node {
    /// What each machine of the account last said of its space, and when.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read.
    pub fn machine_totals(&self) -> Result<BTreeMap<DeviceId, (Totals, u64)>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .known_totals()?
            .into_iter()
            .map(|(device, (row, _))| (device, (row.totals, row.at_unix)))
            .collect())
    }

    /// When `device` last gave word of itself, as its own signed rows say, by
    /// whichever machine they came. A phone that takes no port and holds
    /// nothing for others tells the coordinator nothing and is dialled by
    /// nobody: it goes to the others, and its rows are all that shows it
    /// (field report 2026-12-30: a phone used that day was said silent for 31
    /// hours). A date past `now` is of a clock ahead, and shows nothing.
    #[must_use]
    pub fn gave_word(&self, device: &DeviceId, now: u64) -> Option<u64> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let counted = self.known_totals().ok();
        let counted = counted.and_then(|known| known.get(device).map(|(row, _)| row.at_unix));
        let runs = self.known_versions().ok();
        let runs = runs.and_then(|known| known.get(device).map(|(row, _)| row.since_unix));
        [counted, runs]
            .into_iter()
            .flatten()
            .filter(|at| *at <= now)
            .max()
    }

    /// When this machine last knew `device` to be there: it met it, or has
    /// its word ([`Self::gave_word`]).
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn heard(&self, device: &DeviceId, now: u64) -> Result<Option<u64>> {
        Ok(self
            .store
            .last_seen(device)?
            .max(self.gave_word(device, now)))
    }

    /// Say what this machine gives and keeps at `now`, if it is time to. What
    /// it gives is a person's choice, and is said at once. Returns whether
    /// anything was said.
    ///
    /// # Errors
    ///
    /// If the file, the index or the roster cannot be read or written.
    pub fn say_totals(&self, mut totals: Totals, now: u64) -> Result<bool> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = self.known_totals()?;
        let me = self.store.device_id();
        let had = known.get(&me).map(|(row, _)| *row);
        // Said in the future: by a clock since put right, or by this home
        // before it was put back from a copy.
        let since = had.and_then(|row| now.checked_sub(row.at_unix));
        if let (Some(had), Some(since)) = (had, since) {
            let chosen = had.totals.given != totals.given;
            if !chosen && since < MOVED_AFTER {
                return Ok(false);
            }
        }
        let coverage = self.store.coverage(now)?;
        let part = u128::from(totals.own) * coverage.only_here as u128
            / coverage.live_chunks.max(1) as u128;
        totals.alone = u64::try_from(part).unwrap_or(u64::MAX).min(totals.own);
        if !totals.credible()
            || (had.is_some_and(|had| had.totals == totals)
                && since.is_some_and(|since| since < SAID_AGAIN))
        {
            return Ok(false);
        }
        let row = Counted {
            device: me,
            seq: had.map_or(0, |row| row.seq).saturating_add(1),
            totals,
            at_unix: now,
        };
        let sealed = self.seal_said(&row)?;
        known.insert(me, (row, sealed));
        self.keep_totals(&known)?;
        Ok(true)
    }

    /// The figures to give a machine of the account, at most `room`.
    pub(super) fn total_rows(&self, room: usize) -> Result<Vec<Vec<u8>>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .known_totals()?
            .into_values()
            .map(|(_, sealed)| sealed)
            .take(room)
            .collect())
    }

    /// Take in the figures among `rows`: those not signed by the machine they
    /// speak of, about a machine that is not a live one of the account, that
    /// no machine could have, or no newer than the ones known change nothing.
    pub(super) fn take_totals(&self, rows: &[Vec<u8>]) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = self.known_totals()?;
        let mut changed = false;
        for sealed in rows {
            let Some(row) = self.open_totals(sealed) else {
                continue;
            };
            let newer = known
                .get(&row.device)
                .is_none_or(|(had, _)| had.seq < row.seq);
            if !newer || !self.places_of(&row.device)? {
                continue;
            }
            known.insert(row.device, (row, sealed.clone()));
            changed = true;
        }
        if changed {
            self.keep_totals(&known)?;
        }
        Ok(())
    }

    fn totals_file(&self) -> PathBuf {
        self.home.join(TOTALS_FILE)
    }

    fn known_totals(&self) -> Result<Known> {
        let bytes = read_or_empty(&self.totals_file())?;
        // A file that does not read is no figure: each says its own again.
        let rows: Vec<Vec<u8>> = postcard::from_bytes(&bytes).unwrap_or_default();
        let mut known = Known::new();
        for sealed in rows {
            if let Some(row) = self.open_totals(&sealed)
                && self.places_of(&row.device)?
            {
                known.insert(row.device, (row, sealed));
            }
        }
        Ok(known)
    }

    fn keep_totals(&self, known: &Known) -> Result<()> {
        let rows: Vec<&Vec<u8>> = known.values().map(|(_, sealed)| sealed).collect();
        crate::files::replace(
            &self.totals_file(),
            postcard::to_stdvec(&rows).unwrap_or_default(),
        )
    }

    fn open_totals(&self, sealed: &[u8]) -> Option<Counted> {
        self.open_said(sealed)
            .filter(|row: &Counted| row.totals.credible())
    }
}
