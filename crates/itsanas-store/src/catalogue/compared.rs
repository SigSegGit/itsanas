//! What this machine says the account holds, in a form two machines compare.
//!
//! Two machines whose logs end at the same place must show the same files. One
//! that does not has lost something without a word, or reads a log otherwise
//! than the other: what no check made on one machine alone sees. The logs are
//! compared first, in one figure; only when they are the same is there anything
//! to compare, a figure for each of [`GROUPS`] groups of paths, then the paths
//! of the groups that differ.
//!
//! A file whose content has not come yet is as the logs have it, and so is a
//! delete held back until the person confirms it: neither is a difference.

use std::collections::BTreeMap;

use super::{Latest, past::GROUPS, past::group_of, still_a_file, walk::Logs, walk_vault};
use crate::{error::Result, store::Store, vault::Vault, version::CausalOrder};

/// What a path holds, in short; a path that holds nothing has no word.
pub type Word = [u8; 8];

/// What this machine says the account holds while its logs are at `logs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// Where the logs were ([`logs_now`]).
    pub logs: [u8; 32],
    words: BTreeMap<String, Word>,
    /// The paths this machine shows otherwise than its own logs have them.
    aside: Vec<String>,
}

fn short(hash: &blake3::Hash) -> Word {
    let mut short = [0; 8];
    short.copy_from_slice(&hash.as_bytes()[..8]);
    short
}

/// Where every log of the account ends on this machine, in one figure, the same
/// on any other that has them all as far. `None` while something written here
/// is in no segment yet, which no other machine can know of.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn logs_now(store: &Store, vault: &Vault) -> Result<Option<[u8; 32]>> {
    if !store.unsealed_entries()?.is_empty() {
        return Ok(None);
    }
    let me = store.device_id();
    let mut ends: BTreeMap<_, _> = vault
        .heads_for(store.owner())?
        .into_iter()
        .map(|(device, head, length)| (device, (head, length)))
        .collect();
    // What the vault has of this machine's own log may be behind it.
    ends.remove(&me);
    if let Some(head) = store.head_segment()? {
        ends.insert(me, (head, store.chain_length()?));
    }
    let mut hasher = blake3::Hasher::new_derive_key("itsanas v1 where the logs end");
    for (device, (head, length)) in ends {
        hasher.update(device.as_bytes());
        hasher.update(head.as_bytes());
        hasher.update(&length.to_le_bytes());
    }
    Ok(Some(*hasher.finalize().as_bytes()))
}

/// What this machine says of every path. `None` when its logs hold something
/// not sealed yet, or moved while they were read.
///
/// # Errors
///
/// If the vault or the store cannot be read.
pub fn said(store: &Store, vault: &Vault) -> Result<Option<Said>> {
    let before = Logs::now(store, vault)?;
    let Some(logs) = logs_now(store, vault)? else {
        return Ok(None);
    };
    let walk = walk_vault(store, vault)?;
    let mut here: BTreeMap<String, _> = store.entries()?.into_iter().collect();
    let mut found = Said {
        logs,
        words: BTreeMap::new(),
        aside: Vec::new(),
    };
    for (path, latest) in &walk.latest {
        let indexed = here.remove(path);
        let by_logs = latest.file.as_ref().map(|file| file.content_hash);
        let shows = match &indexed {
            Some(entry) if !is_waiting(&entry.version, latest) => Some(entry.content_hash),
            Some(_) => by_logs,
            None => still_a_file(store, path, latest)?.map(|file| file.content_hash),
        };
        found.say(path, by_logs, shows);
    }
    for (path, entry) in here {
        found.say(&path, None, Some(entry.content_hash));
    }
    Ok((Logs::now(store, vault)? == before).then_some(found))
}

/// Whether the logs are past `version`, what this machine still shows: the
/// content is on its way, a delete waits for the person, or two edits made
/// apart are not settled here yet.
fn is_waiting(version: &crate::version::VersionVector, latest: &Latest) -> bool {
    matches!(
        latest.version.compare(version),
        CausalOrder::After | CausalOrder::Concurrent
    )
}

impl Said {
    fn say(&mut self, path: &str, by_logs: Option<[u8; 32]>, shows: Option<[u8; 32]>) {
        if by_logs != shows {
            self.aside.push(path.to_owned());
        }
        if let Some(content) = shows {
            self.words
                .insert(path.to_owned(), short(&blake3::hash(&content)));
        }
    }

    /// A figure for each group of paths.
    #[must_use]
    pub fn groups(&self) -> Vec<Word> {
        let mut hashers = vec![blake3::Hasher::new(); GROUPS];
        for (path, word) in &self.words {
            let hasher = &mut hashers[group_of(path)];
            hasher.update(&(path.len() as u64).to_le_bytes());
            hasher.update(path.as_bytes());
            hasher.update(word);
        }
        hashers
            .into_iter()
            .map(|hasher| short(&hasher.finalize()))
            .collect()
    }

    /// The paths of a group and what each holds, in order, at most `most`.
    #[must_use]
    pub fn of_group(&self, group: usize, most: usize) -> Vec<(String, Word)> {
        self.words
            .iter()
            .filter(|(path, _)| group_of(path) == group)
            .take(most)
            .map(|(path, word)| (path.clone(), *word))
            .collect()
    }

    /// The paths of a group that the other machine, which says `theirs` of it,
    /// shows otherwise. `cut` when `theirs` is only its beginning: nothing is
    /// said of what comes after.
    #[must_use]
    pub fn other_than(&self, group: usize, theirs: &[(String, Word)], cut: bool) -> Vec<String> {
        let last = theirs.last().map(|(path, _)| path.as_str());
        let mut mine: BTreeMap<&str, Word> = self
            .words
            .iter()
            .filter(|(path, _)| group_of(path) == group)
            .filter(|(path, _)| !cut || last.is_some_and(|last| path.as_str() <= last))
            .map(|(path, word)| (path.as_str(), *word))
            .collect();
        let mut other: Vec<String> = theirs
            .iter()
            .filter(|(path, word)| mine.remove(path.as_str()) != Some(*word))
            .map(|(path, _)| path.clone())
            .collect();
        other.extend(mine.into_keys().map(str::to_owned));
        other.sort_unstable();
        other.dedup();
        other
    }

    /// Whether this machine shows `path` otherwise than its own logs have it:
    /// it is the one that is wrong.
    #[must_use]
    pub fn is_aside(&self, path: &str) -> bool {
        self.aside.iter().any(|one| one == path)
    }
}

#[cfg(test)]
mod tests;
