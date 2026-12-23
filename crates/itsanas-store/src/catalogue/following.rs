//! A rename follows the edit it did not know of.
//!
//! A device renames a file it only lists: the new name is given to the version
//! it knew. Edited elsewhere before that, the file stayed under its old name
//! with the edit, which had not seen the delete, and the new name pointed at a
//! version nobody may hold any more: a name that never had a content.

use super::{move_all, walk_vault};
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
    let moved = if moves.is_empty() {
        0
    } else {
        move_all(store, vault, &moves)?
    };
    store.forget_renamed(&over)?;
    Ok(moved)
}
