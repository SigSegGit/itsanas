//! Files and folders always kept on this machine, whatever its limit
//! (`itsanas keep --always`, "Always on this machine" in Settings, and the
//! same on a phone's Files screen). The record and the rule are
//! [`itsanas_store::always`]; the next round fetches what is missing.

use std::collections::BTreeSet;

use itsanas_node::Node;
use itsanas_node::config::format_size;
use itsanas_store::{Known, Presence, always};
use serde_json::{Value, json};

use crate::failure::Failure;

/// Keep `path`, a file or a folder of the account, here always, or (`on`
/// false) let it follow the limit again; says so.
///
/// # Errors
///
/// When the account has nothing there, or the record cannot be written.
pub fn set(node: &Node, path: &str, on: bool) -> Result<String, Failure> {
    let dir = node.store.root();
    let path = path.trim_matches('/');
    let failed = |error: std::io::Error| Failure::Usage(error.to_string());
    if !on {
        if always::take_out(dir, path).map_err(failed)? {
            return Ok(format!("{path} follows the limit of this machine again."));
        }
        return Err(Failure::Usage(match always::by(&always::list(dir), path) {
            Some(folder) => format!("{path} is always here with its folder: {folder}"),
            None => format!("{path} was not always here."),
        }));
    }
    let files = itsanas_store::catalogue(&node.store, &node.vault)?.files;
    let one = BTreeSet::from([path.to_owned()]);
    let held = Held::of(&files, &one, path);
    if held.files == 0 {
        return Err(Failure::Usage(format!(
            "{path} is not a file or a folder of the account"
        )));
    }
    always::add(dir, path).map_err(failed)?;
    Ok(if held.missing == 0 {
        format!("{path} stays on this machine.")
    } else {
        format!("{path} stays on this machine: the next round fetches what is missing.")
    })
}

/// Why `path` is not let go of here: it, or a folder it is in, is always here.
///
/// # Errors
///
/// When it is.
pub(crate) fn refuse(node: &Node, path: &str) -> Result<(), Failure> {
    match always::by(&always::list(node.store.root()), path) {
        None => Ok(()),
        Some(kept) => Err(Failure::Usage(format!(
            "always kept on this machine, change that first: {kept}"
        ))),
    }
}

/// What one entry holds.
#[derive(Default)]
struct Held {
    files: u64,
    bytes: u64,
    /// Not here yet.
    missing: u64,
}

impl Held {
    /// Of the entry `kept`, among those of `always`.
    fn of(files: &[Known], always: &BTreeSet<String>, kept: &str) -> Self {
        let mut held = Self::default();
        for file in files {
            if always::by(always, &file.path).is_some_and(|by| by == kept) {
                held.files += 1;
                held.bytes = held.bytes.saturating_add(file.size);
                held.missing += u64::from(file.presence != Presence::Local);
            }
        }
        held
    }
}

/// What is always here, as the page lists it. What the account no longer has
/// is listed too, empty: a person takes it out.
///
/// # Errors
///
/// When the store cannot be read.
pub fn to_json(node: &Node) -> Result<Value, Failure> {
    let always = always::list(node.store.root());
    if always.is_empty() {
        return Ok(json!({ "always": [] }));
    }
    let files = itsanas_store::catalogue(&node.store, &node.vault)?.files;
    let rows: Vec<Value> = always
        .iter()
        .map(|kept| {
            let held = Held::of(&files, &always, kept);
            json!({ "path": kept, "files": held.files, "bytes": held.bytes, "missing": held.missing })
        })
        .collect();
    Ok(json!({ "always": rows }))
}

/// The same for a terminal, a line each; nothing when nothing is.
///
/// # Errors
///
/// As [`to_json`].
pub(crate) fn lines(node: &Node) -> Result<Vec<String>, Failure> {
    let shown = to_json(node)?;
    let rows = shown["always"].as_array().cloned().unwrap_or_default();
    Ok(rows
        .iter()
        .map(|row| {
            let size = format_size(row["bytes"].as_u64().unwrap_or(0));
            let path = row["path"].as_str().unwrap_or_default();
            match row["missing"].as_u64().unwrap_or(0) {
                0 => format!("{path} ({size})"),
                missing => format!("{path} ({size}, {missing} not here yet)"),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        for path in ["Trip/a.jpg", "Trip/b.jpg", "Trip-old/c.jpg"] {
            node.store.write_file(path, path.as_bytes()).expect("write");
        }
        (dir, node)
    }

    /// A folder is always here with what is in it, no file of it is let go of
    /// by hand meanwhile, and it follows the limit again when asked. Sabotage:
    /// let `release_here` go without asking [`refuse`].
    #[test]
    fn what_is_always_here_is_listed_and_not_let_go_of_by_hand() {
        let (_dir, node) = node();
        set(&node, "Trip/", true).expect("always");
        let shown = to_json(&node).expect("list");
        assert_eq!(shown["always"][0]["path"], "Trip");
        assert_eq!(shown["always"][0]["files"], 2, "{shown}");
        let refused = crate::freeing::release_here(&node, "Trip/a.jpg").expect_err("let go of");
        assert!(refused.message().ends_with(": Trip"), "{refused:?}");
        crate::freeing::release_here(&node, "Trip-old/c.jpg").expect("another folder");

        assert!(set(&node, "Trip/a.jpg", false).is_err(), "it is the folder");
        assert!(set(&node, "Nowhere", true).is_err());
        set(&node, "Trip", false).expect("no longer");
        crate::freeing::release_here(&node, "Trip/a.jpg").expect("as any other");
    }

    /// A folder renamed from here stays always here.
    #[test]
    fn a_folder_always_here_is_so_under_its_new_name() {
        let (_dir, node) = node();
        set(&node, "Trip", true).expect("always");
        crate::phone::rename(&node, "Trip", "Rome").expect("rename");
        let shown = to_json(&node).expect("list");
        assert_eq!(shown["always"][0]["path"], "Rome", "{shown}");
        assert_eq!(shown["always"][0]["files"], 2, "{shown}");
    }
}
