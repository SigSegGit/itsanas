//! A few files of the account at random, with the pieces they are made of: what
//! a question about all of them is answered from without reading them all.

use std::collections::BTreeMap;

use super::{catalogue, still_a_file, walk::walk_vault};
use crate::error::Result;
use crate::oplog::FileEntry;
use crate::store::Store;
use crate::vault::Vault;

/// At most `most` files of the account that hold something, downloaded or not,
/// as `seed` draws them: another seed draws others, each file as likely.
///
/// # Errors
///
/// If the store or the vault cannot be read.
pub fn sample(
    store: &Store,
    vault: &Vault,
    seed: &[u8; 32],
    most: usize,
) -> Result<Vec<(String, FileEntry)>> {
    let mut drawn: BTreeMap<[u8; 32], String> = BTreeMap::new();
    for known in catalogue(store, vault)?.files {
        if known.size == 0 {
            continue;
        }
        let place = *blake3::keyed_hash(seed, known.path.as_bytes()).as_bytes();
        drawn.insert(place, known.path);
        if drawn.len() > most {
            drawn.pop_last();
        }
    }
    let walk = walk_vault(store, vault)?;
    let mut files = Vec::with_capacity(drawn.len());
    for path in drawn.into_values() {
        let entry = match (store.stat(&path)?, walk.latest.get(&path)) {
            (Some(entry), _) => Some(entry),
            (None, Some(latest)) => still_a_file(store, &path, latest)?.cloned(),
            (None, None) => None,
        };
        files.extend(entry.map(|entry| (path, entry)));
    }
    Ok(files)
}
