//! Which version of ITSaNAS each machine of the account runs, so a person
//! sees on one machine that another waits for its update.
//!
//! A row of its own in the list the positions travel in, after the names:
//! signed by the machine it speaks of and sealed for the account. A machine
//! of an older version skips it as it skips any row it cannot open, and says
//! none itself: heard from and silent on this, it is an older one
//! ([`Node::machine_versions`] says since when this one tells its own).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::PoisonError;

use itsanas_crypto::DeviceId;
use serde::{Deserialize, Serialize};

use super::{Said, WRITING, read_or_empty};
use crate::error::Result;
use crate::node::Node;

/// In a node's home, the sealed versions.
pub const VERSIONS_FILE: &str = "machine-versions";

/// The longest version read, in bytes: three numbers and two dots.
const MAX_VERSION: usize = 32;

/// "I run this version", said by the machine itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Runs {
    pub(super) device: DeviceId,
    /// Higher is newer, per machine.
    pub(super) seq: u64,
    pub(super) version: String,
    /// When it first ran that version, by its own clock.
    pub(super) since_unix: u64,
}

impl Said for Runs {
    const DOMAIN: &'static str = "itsanas v1 machine version";
    const PURPOSE: &'static str = "machine-version";

    fn signer(&self) -> DeviceId {
        self.device
    }
}

type Versions = BTreeMap<DeviceId, (Runs, Vec<u8>)>;

/// Whether `text` reads as a version: another machine's word is shown only so.
fn reads(text: &str) -> bool {
    text.len() <= MAX_VERSION
        && text.split('.').count() == 3
        && text
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

impl Node {
    /// The version each machine of the account last said it runs, and since
    /// when: this one's own is what runs now.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read or written.
    pub fn machine_versions(&self) -> Result<BTreeMap<DeviceId, (String, u64)>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .versions_now(env!("CARGO_PKG_VERSION"))?
            .into_iter()
            .map(|(device, (runs, _))| (device, (runs.version, runs.since_unix)))
            .collect())
    }

    /// The versions to give a machine of the account, at most `room`.
    pub(super) fn version_rows(&self, room: usize) -> Result<Vec<Vec<u8>>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .versions_now(env!("CARGO_PKG_VERSION"))?
            .into_values()
            .map(|(_, sealed)| sealed)
            .take(room)
            .collect())
    }

    /// Take in the versions among `rows`: one not signed by the machine it
    /// speaks of, about a machine that is not a live one of the account, or no
    /// newer than the one known, changes nothing.
    pub(super) fn take_versions(&self, rows: &[Vec<u8>]) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = self.known_versions()?;
        let me = self.store.device_id();
        let mut changed = false;
        for sealed in rows {
            let Some(row) = self.open_version(sealed) else {
                continue;
            };
            let newer = known
                .get(&row.device)
                .is_none_or(|(had, _)| had.seq < row.seq);
            if !newer || !self.places_of(&row.device)? {
                continue;
            }
            // This machine's own, from before its home was put back from a
            // copy: what it says now must be newer than that everywhere.
            let (row, sealed) = if row.device == me {
                let now = Runs {
                    seq: row.seq.saturating_add(1),
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    ..row
                };
                let sealed = self.seal_said(&now)?;
                (now, sealed)
            } else {
                (row, sealed.clone())
            };
            known.insert(row.device, (row, sealed));
            changed = true;
        }
        if changed {
            self.keep_versions(&known)?;
        }
        Ok(())
    }

    /// The versions known, this machine's own brought to `running`: written
    /// once per version, not once per round.
    pub(super) fn versions_now(&self, running: &str) -> Result<Versions> {
        let mut known = self.known_versions()?;
        let me = self.store.device_id();
        let had = known.get(&me).map(|(runs, _)| runs.clone());
        if had.as_ref().is_some_and(|runs| runs.version == running) {
            return Ok(known);
        }
        let row = Runs {
            device: me,
            seq: had.map_or(0, |runs| runs.seq).saturating_add(1),
            version: running.to_owned(),
            since_unix: itsanas_discover::now_unix(),
        };
        let sealed = self.seal_said(&row)?;
        known.insert(me, (row, sealed));
        self.keep_versions(&known)?;
        Ok(known)
    }

    fn versions_file(&self) -> PathBuf {
        self.home.join(VERSIONS_FILE)
    }

    fn known_versions(&self) -> Result<Versions> {
        let bytes = read_or_empty(&self.versions_file())?;
        // A file that does not read is no version: each says its own again.
        let rows: Vec<Vec<u8>> = postcard::from_bytes(&bytes).unwrap_or_default();
        let mut known = Versions::new();
        for sealed in rows {
            if let Some(runs) = self.open_version(&sealed)
                && self.places_of(&runs.device)?
            {
                known.insert(runs.device, (runs, sealed));
            }
        }
        Ok(known)
    }

    fn keep_versions(&self, known: &Versions) -> Result<()> {
        let rows: Vec<&Vec<u8>> = known.values().map(|(_, sealed)| sealed).collect();
        crate::files::replace(
            &self.versions_file(),
            postcard::to_stdvec(&rows).unwrap_or_default(),
        )
    }

    fn open_version(&self, sealed: &[u8]) -> Option<Runs> {
        self.open_said(sealed)
            .filter(|runs: &Runs| reads(&runs.version))
    }
}
