//! `itsanas duplicates` and the Settings section "Duplicates"
//! (`/api/duplicates`): the account's exact duplicates, the one to keep first,
//! with what removing the others would free on a device holding them all
//! (PHONE-LIBRARY.md, part B). Read from the account's log: it dials nobody
//! and removes nothing.

use std::fmt::Write as _;
use std::path::Path;

use itsanas_node::config::format_size;
use itsanas_store::Duplicate;
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;

/// The account's exact duplicates, as [`fn@itsanas_store::duplicates`] finds them.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn duplicates(node: &Node) -> Result<Vec<Duplicate>, Failure> {
    let listed = itsanas_store::catalogue(&node.store, &node.vault)?;
    Ok(itsanas_store::duplicates(&listed.files))
}

/// What `/api/duplicates` and `itsanas duplicates --json` answer.
#[must_use]
pub fn to_json(found: &[Duplicate]) -> Value {
    json!({
        "freed": found.iter().map(Duplicate::freed).sum::<u64>(),
        "groups": found.iter().map(|group| json!({
            "size": group.size,
            "freed": group.freed(),
            "keep": group.paths[0],
            "others": group.paths[1..],
        })).collect::<Vec<_>>(),
    })
}

/// The text `itsanas duplicates` prints.
#[must_use]
pub fn render(found: &[Duplicate]) -> String {
    if found.is_empty() {
        return "No file of this account has the content of another.\n".to_owned();
    }
    let freed: u64 = found.iter().map(Duplicate::freed).sum();
    let mut out = format!(
        "{} contents held at more than one path: removing the copies frees {} on a machine that holds them all.\n",
        found.len(),
        format_size(freed)
    );
    for group in found {
        let _ = writeln!(
            out,
            "\nkeep   {} ({})",
            group.paths[0],
            format_size(group.size)
        );
        for other in &group.paths[1..] {
            let _ = writeln!(out, "  copy {other}");
        }
    }
    out
}

pub(crate) fn command(home: &Path, json: bool) -> crate::error::Result<()> {
    let node = crate::opening::open(home)?;
    let found =
        duplicates(&node).map_err(|failure| crate::error::CliError::Usage(failure.message()))?;
    if json {
        println!("{}", to_json(&found));
    } else {
        print!("{}", render(&found));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{duplicates, render, to_json};
    use crate::node::Node;

    #[test]
    fn a_file_put_twice_under_two_names_is_listed_once_with_what_it_frees() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "camille").expect("create");
        node.store
            .write_file("DCIM/IMG_1.jpg", b"one photo")
            .expect("write");
        node.store
            .write_file("WhatsApp/IMG-1.jpg", b"one photo")
            .expect("write");
        node.store
            .write_file("DCIM/IMG_2.jpg", b"another photo")
            .expect("write");
        node.store.flush_segment().expect("flush");

        let found = duplicates(&node).expect("duplicates");
        let answer = to_json(&found);
        assert_eq!(answer["freed"], 9, "one copy of nine bytes: {answer}");
        assert_eq!(
            answer["groups"][0]["others"].as_array().map(Vec::len),
            Some(1)
        );
        let text = render(&found);
        assert!(
            text.contains("IMG_1.jpg") && text.contains("IMG-1.jpg"),
            "{text}"
        );
        assert!(
            !text.contains("IMG_2.jpg"),
            "a file held once is no duplicate: {text}"
        );
    }
}
