//! A new name for a file, or a new place for a folder or for several files, on
//! every machine: all of it, or nothing when a name is taken.

use std::collections::BTreeSet;

use super::{catalogue, movable, move_all};
use crate::error::Result;
use crate::store::Store;
use crate::vault::Vault;

/// What [`rename_known`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renamed {
    /// So many files moved: one for a file, every file under it for a folder.
    Moved(usize),
    /// Nothing of the account is at the old name, as a file or as a folder.
    NoSuchFile,
    /// The account already has a file at this new name: nothing was moved,
    /// since a rename that replaced it would delete it without a word.
    Taken(String),
    /// The file waits in the account's trash: it is put back first, and then
    /// it has a name to change.
    InTrash(String),
}

/// Give a file of the account a new name, or a folder (every file under
/// `from/`) a new place, on every machine.
///
/// The same content under the new name and a delete of the old, written in one
/// segment so a machine that applies one applies the other: a rename seen half
/// done would show the file twice or not at all. Nothing is read or uploaded
/// again, so a phone renames a file it has not downloaded, and the date stays
/// the file's own.
///
/// Every new name is checked before anything is written: one taken name moves
/// nothing.
///
/// # Errors
///
/// When a name is not a valid path or is one of the account's own files, or the
/// store cannot be read or written.
pub fn rename_known(store: &Store, vault: &Vault, from: &str, to: &str) -> Result<Renamed> {
    let from = from.trim_end_matches('/');
    let to = to.trim_end_matches('/');
    movable(from)?;
    movable(to)?;
    let listed: BTreeSet<String> = catalogue(store, vault)?
        .files
        .into_iter()
        .map(|known| known.path)
        .collect();
    let under = format!("{from}/");
    let moves: Vec<(String, String)> = if listed.contains(from) {
        vec![(from.to_owned(), to.to_owned())]
    } else {
        listed
            .iter()
            .filter_map(|path| {
                path.strip_prefix(&under)
                    .map(|rest| (path.clone(), format!("{to}/{rest}")))
            })
            .collect()
    };
    if moves.is_empty() {
        return Ok(Renamed::NoSuchFile);
    }
    if to == from || to.starts_with(&under) {
        // Into itself: every new name is under the old one.
        return Err(crate::StoreError::InvalidPath(
            to.to_owned(),
            "a folder cannot move into itself",
        ));
    }
    let renamed = move_checked(store, vault, &listed, &moves)?;
    if matches!(renamed, Renamed::Moved(_)) {
        let into = format!("{to}/");
        // Into a folder with files of its own, which nobody asked to keep here.
        let joins = listed
            .iter()
            .any(|path| path.starts_with(&into) && !path.starts_with(&under));
        let kept = if joins {
            crate::always::joined(store.root(), from, &moves)
        } else {
            crate::always::renamed(store.root(), from, to)
        };
        kept.map_err(|error| crate::StoreError::io(to, error))?;
    }
    Ok(renamed)
}

/// Move the files `paths` into `folder`, the top of the account when it is
/// empty, each under the name it has: all of them, or none when one cannot. A
/// file that is there already stays there. Otherwise as [`rename_known`].
///
/// # Errors
///
/// As [`rename_known`].
pub fn move_into(store: &Store, vault: &Vault, paths: &[String], folder: &str) -> Result<Renamed> {
    let folder = folder.trim_matches('/');
    let listed: BTreeSet<String> = catalogue(store, vault)?
        .files
        .into_iter()
        .map(|known| known.path)
        .collect();
    let mut moves = Vec::new();
    for path in paths {
        if !listed.contains(path) {
            return Ok(Renamed::NoSuchFile);
        }
        let name = path.rsplit('/').next().unwrap_or(path);
        let new = if folder.is_empty() {
            name.to_owned()
        } else {
            format!("{folder}/{name}")
        };
        movable(path)?;
        movable(&new)?;
        if new != *path {
            moves.push((path.clone(), new));
        }
    }
    let mut names = BTreeSet::new();
    // Two names a Windows or a Mac folder takes for one are one.
    let twice = |(_, new): &&(String, String)| !names.insert(new.to_lowercase());
    if let Some((_, twice)) = moves.iter().find(twice) {
        return Ok(Renamed::Taken(twice.clone()));
    }
    move_checked(store, vault, &listed, &moves)
}

/// Each `(old, new)` of `moves`, none when a name is taken or one is in the
/// trash.
fn move_checked(
    store: &Store,
    vault: &Vault,
    listed: &BTreeSet<String>,
    moves: &[(String, String)],
) -> Result<Renamed> {
    let trashed = crate::deletion::shared(store, vault)?;
    let leaving: BTreeSet<&String> = moves.iter().map(|(old, _)| old).collect();
    let staying: BTreeSet<String> = listed
        .iter()
        .filter(|path| !leaving.contains(path))
        .map(|path| path.to_lowercase())
        .collect();
    for (old, new) in moves {
        if trashed.contains_key(old) {
            return Ok(Renamed::InTrash(old.clone()));
        }
        if listed.contains(new)
            || trashed.contains_key(new)
            || staying.contains(&new.to_lowercase())
        {
            return Ok(Renamed::Taken(new.clone()));
        }
        crate::path::validate(new)?;
    }
    move_all(store, vault, moves)?;
    Ok(Renamed::Moved(moves.len()))
}
