//! The files that came or changed last, whichever machine did it: what a person
//! looks for on a phone after working on a computer.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_node::Node;
use itsanas_store::activity::{Did, activity};

use super::account_files::shown;
use super::photos::row;
use crate::phone_folder::Originals;
use crate::shell::Answer;

/// The files listed, and how far back they are looked for.
const MOST: usize = 100;
const DAYS: u64 = 90;

/// The last files added, edited, renamed or restored, the newest first, each
/// once and where it is now: the rows of the other lists, with `at` when it was
/// and `by` the machine that did it.
///
/// # Errors
///
/// When the store cannot be read.
pub fn recent(node: &Node, now: u64) -> Answer {
    let files = shown(node)?.0;
    let known: BTreeMap<&str, _> = files.iter().map(|file| (&*file.path, file)).collect();
    let names = node.machine_names()?;
    let originals = Originals::of(&node.home);
    let always = itsanas_store::always::list(node.store.root());
    let mut said = BTreeSet::new();
    let mut rows = Vec::new();
    for act in activity(&node.store, &node.vault, now.saturating_sub(DAYS * 86_400))? {
        if matches!(act.did, Did::Trashed | Did::Deleted) || said.contains(&act.path) {
            continue;
        }
        let Some(file) = known.get(&*act.path) else {
            continue;
        };
        let mut shown = row(file, &originals, &always);
        shown["at"] = act.at.into();
        shown["by"] = names
            .get(&act.by)
            .cloned()
            .unwrap_or_else(|| act.by.short())
            .into();
        rows.push(shown);
        if rows.len() == MOST {
            break;
        }
        said.insert(act.path);
    }
    Ok(serde_json::json!({ "files": rows }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each file once, by its last change, under the name it has now, and none
    /// that is in the trash. Sabotage: keep the acts that sent one there.
    #[test]
    fn the_recent_files_are_each_there_once_under_their_present_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        let write = |path: &str, what: &[u8]| {
            node.store.write_file(path, what).expect("write");
        };
        write("a.txt", b"one");
        write("b.txt", b"two");
        write("gone.txt", b"three");
        write("a.txt", b"one again");
        super::super::rename(&node, "b.txt", "Papers/b.txt").expect("rename");
        crate::freeing::delete_everywhere(&node, "gone.txt").expect("trash");
        let text = recent(&node, itsanas_store::now_unix()).expect("recent");
        let shown: serde_json::Value = serde_json::from_str(&text).expect("json");
        let mut paths: Vec<_> = shown["files"]
            .as_array()
            .expect("files")
            .iter()
            .map(|file| file["path"].as_str().expect("path"))
            .collect();
        paths.sort_unstable();
        assert_eq!(paths, ["Papers/b.txt", "a.txt"], "{text}");
        assert!(shown["files"][0]["by"].is_string(), "{text}");
    }
}
