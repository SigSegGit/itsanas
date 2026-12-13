//! What a person calls the machines of the account: "PC", "Phone", "NAS".
//!
//! A name is a row of its own, exchanged in the same list as the positions,
//! after them and the asks ([`super::asks`]): sealed with the same key under
//! another purpose, signed by the machine it was typed on. A machine of an
//! older version skips it as it skips any row it cannot open.
//!
//! Any live machine of the account names any other, so a phone is named from
//! the computer beside it. The newest name wins everywhere; two given apart
//! are settled by the writer's id, the same way on every machine. What a
//! withdrawn machine wrote counts for nothing, so the one that withdraws it
//! first takes up the names it gave ([`Node::keep_names_of`]).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::PoisonError;

use itsanas_crypto::{DeviceId, SealContext, Signature, open_random, seal_random, verify};
use serde::{Deserialize, Serialize};

use super::{WRITING, write_synced};
use crate::error::{NodeError, Result};
use crate::node::Node;

/// In a node's home, the sealed names.
pub const NAMES_FILE: &str = "machine-names";

/// The longest name, in characters.
pub const MAX_NAME: usize = 32;

const DOMAIN: &str = "itsanas v1 machine name";
const PURPOSE: &str = "machine-name";

/// "That machine is called this", said by one machine of the account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Named {
    pub(super) device: DeviceId,
    pub(super) by: DeviceId,
    /// Higher is newer, per named machine.
    pub(super) seq: u64,
    /// Empty: the name is taken back.
    pub(super) name: String,
}

#[derive(Serialize, Deserialize)]
struct SignedName {
    named: Named,
    signature: Signature,
}

type Names = BTreeMap<DeviceId, (Named, Vec<u8>)>;

/// `typed` as a name: trimmed, runs of spaces made one; `None` when it is too
/// long or holds what does not show, such as a mark that turns the text
/// around it. Empty is a name taken back.
#[must_use]
pub fn clean(typed: &str) -> Option<String> {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    let hidden = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{ad}'
                    | '\u{61c}'
                    | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{206f}'
                    | '\u{feff}'
            )
    };
    (name.chars().count() <= MAX_NAME && !name.contains(hidden)).then_some(name)
}

impl Node {
    /// The names given to the account's machines, by machine.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read.
    pub fn machine_names(&self) -> Result<BTreeMap<DeviceId, String>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .known_names()?
            .into_iter()
            .filter(|(_, (named, _))| !named.name.is_empty())
            .map(|(device, (named, _))| (device, named.name))
            .collect())
    }

    /// What to call `device`: its name, else the start of its id.
    #[must_use]
    pub fn machine_name(&self, device: &DeviceId) -> String {
        self.machine_names()
            .ok()
            .and_then(|mut names| names.remove(device))
            .unwrap_or_else(|| device.short())
    }

    /// Call `device`, this machine or a live one of the account, `typed`;
    /// nothing typed takes its name back. `Ok(false)` for a name [`clean`]
    /// refuses or a machine that is not of the account.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read or written.
    pub fn name_machine(&self, device: &DeviceId, typed: &str) -> Result<bool> {
        let Some(name) = clean(typed) else {
            return Ok(false);
        };
        if !self.places_of(device)? {
            return Ok(false);
        }
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut names = self.known_names()?;
        self.say_name(&mut names, device, name)?;
        self.keep_names(&names)?;
        Ok(true)
    }

    /// Say again, as this machine, the names `leaving` gave to the others:
    /// once it is withdrawn its word counts for nothing.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read or written.
    pub fn keep_names_of(&self, leaving: &DeviceId) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut names = self.known_names()?;
        let given: Vec<_> = names
            .values()
            .filter(|(named, _)| named.by == *leaving && named.device != *leaving)
            .map(|(named, _)| (named.device, named.name.clone()))
            .collect();
        for (device, name) in &given {
            self.say_name(&mut names, device, name.clone())?;
        }
        if given.is_empty() {
            return Ok(());
        }
        self.keep_names(&names)
    }

    /// The names to give a machine of the account, at most `room`.
    pub(super) fn name_rows(&self, room: usize) -> Result<Vec<Vec<u8>>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .known_names()?
            .into_values()
            .map(|(_, sealed)| sealed)
            .take(room)
            .collect())
    }

    /// Take in the names among `rows`: one not signed by the machine it was
    /// typed on, by or about a machine that is not a live one of the account,
    /// or no newer than the one known, changes nothing.
    pub(super) fn take_names(&self, rows: &[Vec<u8>]) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut names = self.known_names()?;
        let mut changed = false;
        for sealed in rows {
            let Some(row) = self.open_name(sealed) else {
                continue;
            };
            let newer = names
                .get(&row.device)
                .is_none_or(|(had, _)| (had.seq, had.by) < (row.seq, row.by));
            if newer && self.may_name(&row)? {
                names.insert(row.device, (row, sealed.clone()));
                changed = true;
            }
        }
        if changed {
            self.keep_names(&names)?;
        }
        Ok(())
    }

    fn may_name(&self, named: &Named) -> Result<bool> {
        Ok(self.places_of(&named.by)? && self.places_of(&named.device)?)
    }

    fn say_name(&self, names: &mut Names, device: &DeviceId, name: String) -> Result<()> {
        let row = Named {
            device: *device,
            by: self.store.device_id(),
            seq: names
                .get(device)
                .map_or(0, |(had, _)| had.seq)
                .saturating_add(1),
            name,
        };
        let sealed = self.seal_name(&row)?;
        names.insert(*device, (row, sealed));
        Ok(())
    }

    fn names_file(&self) -> PathBuf {
        self.home.join(NAMES_FILE)
    }

    fn known_names(&self) -> Result<Names> {
        let path = self.names_file();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Names::new()),
            Err(source) => return Err(NodeError::Io { path, source }),
        };
        // A file that does not read holds no name: the other machines still
        // hold them.
        let rows: Vec<Vec<u8>> = postcard::from_bytes(&bytes).unwrap_or_default();
        let mut names = Names::new();
        for sealed in rows {
            if let Some(named) = self.open_name(&sealed)
                && self.may_name(&named)?
            {
                names.insert(named.device, (named, sealed));
            }
        }
        Ok(names)
    }

    fn keep_names(&self, names: &Names) -> Result<()> {
        let rows: Vec<&Vec<u8>> = names.values().map(|(_, sealed)| sealed).collect();
        write_synced(
            self.names_file(),
            &postcard::to_stdvec(&rows).unwrap_or_default(),
        )
    }

    fn name_context(&self) -> SealContext<'static> {
        SealContext {
            purpose: PURPOSE,
            owner: self.store.owner(),
            address: &[],
        }
    }

    pub(super) fn seal_name(&self, named: &Named) -> Result<Vec<u8>> {
        let signature = self
            .device
            .sign(DOMAIN, &postcard::to_stdvec(named).unwrap_or_default());
        let signed = postcard::to_stdvec(&SignedName {
            named: named.clone(),
            signature,
        })
        .unwrap_or_default();
        Ok(seal_random(
            &self.user.places_key(),
            &self.name_context(),
            &signed,
        )?)
    }

    /// The name in `sealed`, if the account's key opens it as one, the
    /// machine it says wrote it signed it, and it is fit to show.
    fn open_name(&self, sealed: &[u8]) -> Option<Named> {
        let bytes = open_random(&self.user.places_key(), &self.name_context(), sealed).ok()?;
        let SignedName { named, signature } = postcard::from_bytes(&bytes).ok()?;
        let message = postcard::to_stdvec(&named).ok()?;
        verify(named.by.as_bytes(), DOMAIN, &message, signature).ok()?;
        (clean(&named.name).as_deref() == Some(named.name.as_str())).then_some(named)
    }
}
