//! Where else the account has what goes into a private folder: moved in, a file
//! of the same content would still be read without its password.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_node::Node;
use itsanas_store::albums;
use serde_json::{Value, json};

use super::{Answer, Failure, failed};
use crate::sharing::albums::Shelves;

/// For each of `asked`: when its content was last changed; its other places in
/// the albums this account shares, which go with it; those that stay; and the
/// accounts that have, or had, the folder it is in.
pub(super) fn copies(node: &Node, asked: &[&str]) -> Answer {
    let (store, vault) = (&node.store, &node.vault);
    let listed = itsanas_store::catalogue(store, vault).map_err(|error| failed(&error))?;
    let shelves = Shelves::of(node, &listed.files)?;
    let mut by_content: BTreeMap<[u8; 32], Vec<&str>> = BTreeMap::new();
    let mut dates = BTreeMap::new();
    for file in &listed.files {
        dates.insert(&*file.path, (file.content_hash, file.modified_unix));
        by_content
            .entry(file.content_hash)
            .or_default()
            .push(&file.path);
    }
    let rows = asked.iter().filter_map(|from| {
        let (content, made) = dates.get(from)?;
        let others = by_content[content].iter().filter(|path| *path != from);
        let (also, stay): (Vec<&str>, Vec<&str>) =
            others.copied().partition(|path| shelves.follows(path));
        let with: BTreeSet<&str> = std::iter::once(from)
            .chain(&also)
            .flat_map(|path| shelves.known_to(path))
            .collect();
        Some(json!({ "from": from, "made": made, "also": also, "stay": stay, "with": with }))
    });
    let rows: Vec<Value> = rows.collect();
    Ok(json!({ "files": rows }).to_string())
}

/// Take what says that `contents` were photos of an album out of the albums,
/// but of one that is still a file of the account.
pub(super) fn leave_albums(node: &Node, contents: &[[u8; 32]]) -> Result<(), Failure> {
    let (store, vault) = (&node.store, &node.vault);
    let went: BTreeSet<albums::Print> = contents.iter().map(albums::print).collect();
    let all = albums::read(store, vault).map_err(|error| failed(&error))?;
    let holds: Vec<_> = all
        .iter()
        .filter(|album| !album.photos.is_disjoint(&went))
        .collect();
    if holds.is_empty() {
        return Ok(());
    }
    let files = itsanas_store::catalogue(store, vault).map_err(|error| failed(&error))?;
    let live: BTreeSet<_> = (files.files.iter())
        .map(|file| albums::print(&file.content_hash))
        .collect();
    let went: BTreeSet<_> = went.difference(&live).copied().collect();
    for album in holds {
        albums::take_out(store, vault, &album.id, &went).map_err(|error| failed(&error))?;
    }
    Ok(())
}
