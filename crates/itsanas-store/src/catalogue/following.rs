//! A rename follows the edit it did not know of.
//!
//! A device renames a file it only lists: the new name is given to the version
//! it knew. Edited elsewhere before that, the file stayed under its old name
//! with the edit, which had not seen the delete, and the new name pointed at a
//! version nobody may hold any more: a name that never had a content.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::activity::{Act, Did, ONE_MOVE};
use super::{Known, move_all, walk_vault};
use crate::{conflict, error::Result, store::Store, vault::Vault, version::CausalOrder};

/// Give each file this device renamed from the log alone, and that another
/// machine had edited, its newest version under the new name: the one renamed
/// is among its versions. Answers how many.
///
/// Only while the new name has what the rename put there, and for an edit made
/// without knowing of it: written at the old name since, it is another file.
///
/// # Errors
///
/// When the store or the vault cannot be read or written.
pub fn follow_edits(store: &Store, vault: &Vault) -> Result<usize> {
    keep_what_comes_after(store, vault)?;
    let renamed = store.renamed()?;
    if renamed.is_empty() || !store.still_reading(vault, crate::now_unix())?.is_empty() {
        return Ok(0);
    }
    let me = store.device_id();
    let (mut over, mut moves) = (Vec::new(), Vec::new());
    {
        let from_log = &walk_vault(store, vault)?.latest;
        for (new, (old, known)) in renamed {
            let placed = from_log.get(&new).and_then(|latest| latest.file.as_ref());
            let Some(placed) =
                placed.filter(|file| file.author == me && conflict::alike(file, &known))
            else {
                over.push(new);
                continue;
            };
            let Some(edited) = from_log.get(&old).and_then(|latest| latest.file.as_ref()) else {
                continue;
            };
            if edited.version.dominates(&placed.version) {
                over.push(new);
            } else if edited.version.compare(&known.version) == CausalOrder::After {
                over.push(new.clone());
                moves.push((old, new));
            }
        }
    }
    // Moved before it is forgotten: stopped in between, there is nothing left
    // at the old name, and the row goes with the next look.
    let count = if moves.is_empty() {
        0
    } else {
        move_all(store, vault, &moves)?
    };
    store.forget_renamed(&over)?;
    Ok(count)
}

/// What a person asked to have here always, and that has another name since a
/// rename made anywhere, on another machine or in the folder of this one: it is
/// kept by its new name. Without this a folder renamed elsewhere followed the
/// limit again, and left. `files` is the account as it is listed now.
///
/// The logs are read once when an entry names nothing any more: a rename is in
/// one segment, so what says the old name is gone says the new one too.
///
/// # Errors
///
/// When the store or the vault cannot be read, or the record cannot be written.
pub fn follow_always(store: &Store, vault: &Vault, files: &[Known]) -> Result<usize> {
    static LOOKED: Mutex<BTreeMap<PathBuf, BTreeSet<String>>> = Mutex::new(BTreeMap::new());
    let mut lost = crate::always::list(store.root());
    if lost.is_empty() || !store.still_reading(vault, crate::now_unix())?.is_empty() {
        return Ok(0);
    }
    // A file in the trash stays at its old name when its folder is renamed.
    let shared = crate::deletion::shared(store, vault)?;
    let own = crate::trash::list(store.root());
    let there: BTreeSet<&str> = files
        .iter()
        .map(|file| file.path.as_str())
        .filter(|path| !shared.contains_key(*path) && !own.contains_key(*path))
        .collect();
    let is_there = |name: &str| there.iter().any(|path| rest_of(path, name).is_some());
    lost.retain(|name| !is_there(name));
    let mut looked = LOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    let before = looked.insert(store.root().to_owned(), lost.clone());
    drop(looked);
    if lost.is_empty() || before.is_some_and(|before| before == lost) {
        return Ok(0);
    }
    let acts = super::activity::activity(store, vault, 0)?;
    let mut count = 0;
    for name in lost {
        let mut now = name.clone();
        // Renamed again before this machine heard of it: a few times at most.
        for _ in 0..8 {
            let Some(next) = moved_to(&acts, &there, &now) else {
                break;
            };
            now = next;
            if is_there(&now) {
                crate::always::renamed(store.root(), &name, &now)
                    .map_err(|error| crate::StoreError::io(&name, error))?;
                count += 1;
                break;
            }
        }
    }
    Ok(count)
}

/// What comes after `name` in `path`, when it is that file or is in that folder.
fn rest_of<'a>(path: &'a str, name: &str) -> Option<&'a str> {
    path.strip_prefix(name)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The name `name` was given by the move that emptied it, the last one made out
/// of it: where most of it went, and only when nothing was there before. Put
/// into a folder that had files of its own, it would keep all of those here.
fn moved_to(acts: &[Act], there: &BTreeSet<&str>, name: &str) -> Option<String> {
    let mut out = acts
        .iter()
        .filter(|act| rest_of(&act.path, name).is_none())
        .filter_map(|act| Some((act, rest_of(act.from.as_deref()?, name)?)))
        .peekable();
    let last = out.peek()?.0;
    // Filled or emptied some other way since: it is not this move that did it.
    // The end of a wait in the trash that began before is.
    let since = acts.iter().take_while(|act| act.at > last.at);
    let waited = |act: &Act| {
        let of_it = |other: &&Act| other.path == act.path && other.at < act.at;
        let before = acts.iter().find(of_it);
        act.did == Did::Deleted
            && before.is_some_and(|other| other.did == Did::Trashed && other.at <= last.at)
    };
    if since
        .filter(|act| rest_of(&act.path, name).is_some())
        .any(|act| !waited(act))
    {
        return None;
    }
    let mut began = last.at;
    let (mut places, mut came) = (BTreeMap::<&str, usize>::new(), BTreeSet::new());
    let mut left = BTreeSet::new();
    for (act, rest) in out.filter(|(act, _)| act.by == last.by) {
        if began.saturating_sub(act.at) > ONE_MOVE {
            break;
        }
        began = act.at;
        // What went out of it twice counts for the last time.
        if left.insert(act.from.as_deref()) {
            came.insert(act.path.as_str());
            let place = act.path.strip_suffix(rest).unwrap_or_default();
            *places.entry(place).or_default() += 1;
        }
    }
    let (place, count) = places.into_iter().max_by_key(|(_, count)| *count)?;
    let had_its_own = acts.iter().any(|act| {
        act.at < began
            && rest_of(&act.path, place).is_some()
            && there.contains(act.path.as_str())
            && !came.contains(act.path.as_str())
    });
    (!place.is_empty() && count * 2 > left.len() && !had_its_own).then(|| place.to_owned())
}

/// Take out of the files freed here those the account deleted: a file written
/// at that name later is another one, which nobody asked to leave off this
/// machine. It never came.
fn keep_what_comes_after(store: &Store, vault: &Vault) -> Result<()> {
    let freed = crate::freed::list(store.root());
    if freed.is_empty() || !store.still_reading(vault, crate::now_unix())?.is_empty() {
        return Ok(());
    }
    let from_log = &walk_vault(store, vault)?.latest;
    let deleted = |path: &&String| {
        let latest = from_log.get(*path);
        latest.is_some_and(|latest| latest.file.is_none())
    };
    let gone: Vec<&str> = freed.iter().filter(deleted).map(String::as_str).collect();
    crate::freed::take_out_many(store.root(), &gone)
        .map_err(|source| crate::StoreError::io(store.root(), source))
}
