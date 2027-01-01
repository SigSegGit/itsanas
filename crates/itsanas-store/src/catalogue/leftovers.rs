//! The conflict copies a version before 0.1.34 left behind.
//!
//! It set a version aside even when both held the same, and noted nowhere that
//! it had: the copy is in the index of the machines that met both logs then,
//! and no log names it. Every later version makes one file of the two. So those
//! machines showed files no other had, for ever.
//!
//! Such a copy is let go of when what it holds is still in the account: its
//! file holds the same, or came after it. Otherwise it goes in the log, as the
//! next edit of its file would put it there today ([`crate::conflict`]), and
//! every machine has it.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    each_chain, keep_from_here,
    walk::{Logs, Walk, walk_vault},
};
use crate::{
    conflict::{alike, is_sibling, sibling_path},
    error::Result,
    oplog::{FileEntry, Operation},
    store::Store,
    vault::Vault,
    version::CausalOrder,
};

/// How many are settled at once: the rest with the next call.
const AT_ONCE: usize = 2_000;

/// What [`settle_leftovers`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Leftovers {
    /// Copies let go of, what they held being in the account elsewhere.
    pub let_go: usize,
    /// Copies put in the log, for every machine to have.
    pub named: usize,
}

/// Settle the conflict copies here that no log names, once a day and once
/// after a start: nothing else is looked at while there are none.
///
/// Only when every log is here as far as its device signed: one still on its
/// way may name them.
///
/// # Errors
///
/// When the store or the vault cannot be read or written.
pub fn settle_leftovers(store: &Store, vault: &Vault, now: u64) -> Result<Leftovers> {
    if !store.leftovers_are_due(now) {
        return Ok(Leftovers::default());
    }
    let copies = store.copies_here()?;
    if copies.is_empty() {
        store.leftovers_seen(now, true);
        return Ok(Leftovers::default());
    }
    let logs = Logs::now(store, vault)?;
    let walk = walk_vault(store, vault)?;
    let unnamed: Vec<String> = copies
        .into_iter()
        .filter(|copy| !walk.latest.contains_key(copy))
        .collect();
    let all_here = walk.complete && store.behind(vault)?.is_empty();
    if !all_here && !unnamed.is_empty() {
        store.leftovers_seen(now, false);
        return Ok(Leftovers::default());
    }
    let judged = judge(store, vault, &walk, &unnamed)?;
    let still = || Ok(Logs::now(store, vault)? == logs);
    let Some((let_go, named)) = store.end_leftovers(&judged.over, judged.alone, still)? else {
        // Something was written meanwhile: looked at again with the next call.
        return Ok(Leftovers::default());
    };
    if !judged.more {
        store.leftovers_seen(now, true);
    }
    Ok(Leftovers { let_go, named })
}

/// Those of `paths` that are conflict copies no log names. Another machine may
/// hold their content and can list none of them: their content stays until they
/// are settled.
///
/// # Errors
///
/// When the vault cannot be read.
pub fn unnamed_copies<'a>(
    store: &Store,
    vault: &Vault,
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<BTreeSet<String>> {
    let paths = paths.into_iter();
    let mut copies: BTreeSet<String> = paths
        .filter(|path| is_sibling(path))
        .map(str::to_owned)
        .collect();
    if !copies.is_empty() {
        let walk = walk_vault(store, vault)?;
        let own = store.unsealed_paths()?;
        copies.retain(|copy| !walk.latest.contains_key(copy) && !own.contains(copy));
    }
    Ok(copies)
}

/// What becomes of each copy.
#[derive(Default)]
struct Judged {
    over: Vec<(String, FileEntry)>,
    alone: Vec<(String, FileEntry)>,
    /// Some were not looked at.
    more: bool,
}

/// A copy its file came after.
struct Seen {
    copy: String,
    file: String,
    entry: FileEntry,
}

fn judge(store: &Store, vault: &Vault, walk: &Walk, unnamed: &[String]) -> Result<Judged> {
    let mut judged = Judged::default();
    if unnamed.is_empty() {
        return Ok(judged);
    }
    let mut trashed: BTreeSet<String> = crate::trash::list(store.root()).into_keys().collect();
    trashed.extend(crate::deletion::shared(store, vault)?.into_keys());
    let all: BTreeSet<&String> = unnamed.iter().collect();
    // What is about to go, by this or by the person, holds nothing for another.
    let stays = |path: &String| !all.contains(path) && !trashed.contains(path);
    let mut seen: Vec<Seen> = Vec::new();
    for copy in unnamed.iter().filter(|copy| !trashed.contains(*copy)) {
        if judged.over.len() + judged.alone.len() + seen.len() >= AT_ONCE {
            judged.more = true;
            break;
        }
        let Some(entry) = store.stat(copy)? else {
            continue;
        };
        let files = store.originals_of(copy)?;
        let (author, sequence) = entry.authorship();
        let made_of = |path: &&String| sibling_path(path, author, sequence) == *copy;
        let Some(file) = files.iter().find(made_of) else {
            // Not as it was made: what it is, nobody can say.
            continue;
        };
        let copy = copy.clone();
        if holds_the_same(
            store,
            vault,
            walk,
            files.iter().filter(|path| stays(path)),
            &entry,
        )? {
            judged.over.push((copy, entry));
        } else if stays(file) && came_after(store, walk, file, &entry)? {
            let file = file.clone();
            seen.push(Seen { copy, file, entry });
        } else if entry.chunks.iter().all(|chunk| store.has_chunk(chunk)) {
            judged.alone.push((copy, entry));
        }
        // Else it cannot be named from here, and takes nobody's place.
    }
    let lost = lost_a_conflict(store, vault, &seen)?;
    for Seen { copy, entry, .. } in seen {
        if lost.contains(&copy) {
            judged.alone.push((copy, entry));
        } else {
            judged.over.push((copy, entry));
        }
    }
    Ok(judged)
}

/// Whether one of `files` holds what `entry` does, on this machine too once
/// this is answered: one with a limit may have the copy alone.
fn holds_the_same<'a>(
    store: &Store,
    vault: &Vault,
    walk: &Walk,
    files: impl Iterator<Item = &'a String>,
    entry: &FileEntry,
) -> Result<bool> {
    for path in files {
        let same = if let Some(here) = store.stat(path)? {
            alike(&here, entry)
        } else {
            let latest = walk.latest.get(path);
            let file = latest.and_then(|latest| latest.file.as_ref());
            file.is_some_and(|file| alike(file, entry)) && keep_from_here(store, vault, path)?
        };
        if same {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the file at `path` is a version that has seen `entry`. A deleted one
/// is not: what its copy holds may be nowhere else.
fn came_after(store: &Store, walk: &Walk, path: &str, entry: &FileEntry) -> Result<bool> {
    let after = |file: &FileEntry| file.version.compare(&entry.version) == CausalOrder::After;
    let Some(latest) = walk.latest.get(path) else {
        return Ok(false);
    };
    let Some(file) = &latest.file else {
        return Ok(false);
    };
    Ok(after(file) || store.stat(path)?.as_ref().is_some_and(after))
}

/// Those of `seen` that another version of their file, of another content, was
/// made apart from. Who edited the file since had that other version before
/// them and the copy beside it: today their log would name it.
fn lost_a_conflict(store: &Store, vault: &Vault, seen: &[Seen]) -> Result<BTreeSet<String>> {
    if seen.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut by_file: BTreeMap<&str, Vec<&Seen>> = BTreeMap::new();
    for one in seen {
        by_file.entry(&one.file).or_default().push(one);
    }
    let mut lost = Vec::new();
    each_chain(
        store,
        vault,
        |entries| {
            let mut apart = Vec::new();
            for said in entries {
                let Operation::Upsert { path, entry } = said.operation else {
                    continue;
                };
                for one in by_file.get(path.as_str()).into_iter().flatten() {
                    let order = entry.version.compare(&one.entry.version);
                    if order == CausalOrder::Concurrent && !alike(&entry, &one.entry) {
                        apart.push(one.copy.clone());
                    }
                }
            }
            apart
        },
        &mut lost,
    )?;
    Ok(lost.into_iter().collect())
}

#[cfg(test)]
mod tests;
