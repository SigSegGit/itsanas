//! What the logs still say of a file that went into a private folder
//! (`docs/PRIVATE-FOLDERS.md`): every version it had is sealed under the
//! account's key, and opens without the folder's password.
//!
//! Their chunks are set apart: offered, served and backed up by nobody. Nothing
//! is destroyed on the word of a log, which whoever has the account can write:
//! a machine that was away may name one again, and has it.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_crypto::ChunkId;

use super::walk::Logs;
use super::{chunks_not_held, each_chain, private, walk_vault};
use crate::oplog::Operation;
use crate::{Result, StoreError, deletion, store::Store, vault::Vault, version::VersionVector};

/// The logs are read whole again after this: one of a machine that was away
/// says what a file was before.
const AGAIN: u64 = 24 * 60 * 60;

/// What the logs were at the last look.
#[derive(Debug)]
pub(crate) struct Seen {
    logs: Logs,
    marks: BTreeMap<String, VersionVector>,
    at: u64,
}

/// One path that went in, as the logs tell it.
#[derive(Default)]
struct Path {
    /// The delete that was the move.
    went: Vec<VersionVector>,
    held: Vec<(VersionVector, [u8; 32], Vec<ChunkId>)>,
}

/// Set apart what the logs newly say went into a private folder, and take back
/// what a file names again. Answers the contents that went in, whose pictures
/// are to go too; nothing, when no log moved.
///
/// # Errors
///
/// When the store or the vault cannot be read, or the store written.
pub fn keep_apart(store: &Store, vault: &Vault, now: u64) -> Result<Vec<[u8; 32]>> {
    let _one_reading = store.hold_listing();
    let logs = Logs::now(store, vault)?;
    let (moved, scanned) = match &store.apart_state().seen {
        Some(seen) if seen.logs == logs && now.abs_diff(seen.at) < AGAIN => {
            return Ok(Vec::new());
        }
        Some(seen) => (Some(seen.marks.clone()), seen.at),
        None => (None, 0),
    };
    let marks = private::marks(store, vault)?;
    let walk = walk_vault(store, vault)?;
    // A log that is not whole may name what would be set apart.
    let whole = all_ours_read(store, &walk)?;
    let mut contents = Vec::new();
    let again = moved.as_ref() != Some(&marks) || now.abs_diff(scanned) >= AGAIN;
    if whole && (!marks.is_empty() || store.any_apart()?) {
        let needed = needed(store, vault)?;
        if again && !marks.is_empty() {
            let (went, chunks) = what_went(store, vault, &marks)?;
            let chunks: Vec<ChunkId> = chunks.difference(&needed).copied().collect();
            store.set_apart(&chunks, now)?;
            contents = went;
        }
        store.no_more_apart(&needed, now)?;
    }
    if whole {
        let at = if again { now } else { scanned };
        store.apart_state().seen = Some(Seen { logs, marks, at });
    }
    Ok(contents)
}

/// Whether the log of every machine of the account was read. One left out that
/// is of none of them does not count: anybody can leave one in a vault, and it
/// would keep the old copies there for ever.
fn all_ours_read(store: &Store, walk: &super::walk::Walk) -> Result<bool> {
    for device in &walk.left_out {
        if store.may_apply_chain_of(device)? || store.is_revoked(device)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What is not to be destroyed or set apart whatever a private folder has: the
/// files only listed here, the versions this machine has not taken yet, and what
/// a protected delete keeps.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn needed(store: &Store, vault: &Vault) -> Result<BTreeSet<ChunkId>> {
    let mut needed = chunks_not_held(store, vault)?;
    for (path, latest) in &walk_vault(store, vault)?.latest {
        needed.extend(latest.aside.iter().flat_map(|entry| &entry.chunks));
        if let Some(file) = &latest.file
            && store
                .stat(path)?
                .is_some_and(|here| here.version != file.version)
        {
            needed.extend(&file.chunks);
        }
    }
    let protected = deletion::protected_chunks(store.root())
        .map_err(|error| StoreError::io(store.root().to_owned(), error))?;
    needed.extend(protected);
    Ok(needed)
}

/// Destroy here, for good, what files that went into a private folder were, set
/// apart by `until`; the bytes given back. Every log is read again first.
///
/// # Errors
///
/// When a log is not whole here: it may name what would be destroyed. Or when the
/// store or the vault cannot be written.
pub fn destroy(store: &Store, vault: &Vault, until: u64, now: u64) -> Result<u64> {
    let _one_reading = store.hold_listing();
    store.apart_state().seen = None;
    keep_apart(store, vault, now)?;
    if !store.any_apart()? {
        // None to destroy, and none missed: the logs were read whole.
        return if store.apart_state().seen.is_some() {
            Ok(0)
        } else {
            Err(StoreError::LogsNotWhole)
        };
    }
    if store.apart_state().seen.is_none() || !store.behind(vault)?.is_empty() {
        return Err(StoreError::LogsNotWhole);
    }
    store.destroy_apart(vault, until, &needed(store, vault)?)
}

/// Every version the moves saw, of the paths `marks` are of: their contents and
/// their chunks.
fn what_went(
    store: &Store,
    vault: &Vault,
    marks: &BTreeMap<String, VersionVector>,
) -> Result<(Vec<[u8; 32]>, BTreeSet<ChunkId>)> {
    let mut said = Vec::new();
    each_chain(
        store,
        vault,
        |entries| {
            let of = |entry: &crate::LogEntry| match &entry.operation {
                Operation::Upsert { path, .. } | Operation::Remove { path, .. } => {
                    marks.contains_key(&private::gone_at(path))
                }
            };
            entries.into_iter().filter(of).collect()
        },
        &mut said,
    )?;
    let mut paths: BTreeMap<String, Path> = BTreeMap::new();
    for entry in said {
        match entry.operation {
            Operation::Upsert { path, entry } => {
                let held = (entry.version, entry.content_hash, entry.chunks);
                paths.entry(path).or_default().held.push(held);
            }
            Operation::Remove { path, version } => {
                let mark = marks.get(&private::gone_at(&path));
                if mark.is_some_and(|mark| private::is_the_move(mark, &version)) {
                    paths.entry(path).or_default().went.push(version);
                }
            }
        }
    }
    let (mut contents, mut chunks) = (BTreeSet::new(), BTreeSet::new());
    for Path { went, held } in paths.into_values() {
        for (version, content, of) in held {
            if went.iter().any(|move_| move_.dominates(&version)) {
                contents.insert(content);
                chunks.extend(of);
            }
        }
    }
    Ok((contents.into_iter().collect(), chunks))
}

#[cfg(test)]
mod tests;
