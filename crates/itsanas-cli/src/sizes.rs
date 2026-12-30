//! `itsanas sizes` and the Settings section "What takes the space"
//! (`/api/sizes`): the account, or one folder of it, by kind of file, by
//! folder, and its largest files. Read from the account's log: it dials nobody
//! and opens no file. A file chosen there leaves as a duplicate does
//! ([`crate::duplicates::remove_file`]).

use std::collections::BTreeMap;

use itsanas_node::Node;
use itsanas_node::config::format_size;
use itsanas_store::kinds::Kind;
use itsanas_store::{Known, Presence};
use serde_json::{Value, json};

use crate::error::CliError;
use crate::failure::Failure;
use crate::terminal::{say, say_on};

/// The folders and the files one look lists.
const FOLDERS: usize = 40;
const LARGEST: usize = 30;

/// How many files, and their sizes together.
#[derive(Clone, Copy, Default)]
struct Sum {
    files: u64,
    bytes: u64,
    /// The part of it on this machine.
    here: u64,
}

impl Sum {
    fn add(&mut self, file: &Known) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(file.size);
        if file.presence == Presence::Local {
            self.here = self.here.saturating_add(file.size);
        }
    }

    fn json(self, name: &str) -> Value {
        json!({ "name": name, "files": self.files, "bytes": self.bytes, "here": self.here })
    }
}

/// What takes the space in `folder`, or in the whole account.
///
/// # Errors
///
/// When the store cannot be read.
pub fn to_json(node: &Node, folder: &str) -> Result<Value, Failure> {
    let mut shown = of(&crate::duplicates::shown_files(node)?, folder);
    shown["hereOnly"] = crate::duplicates::here_only(node)?.into();
    Ok(shown)
}

fn of(files: &[Known], folder: &str) -> Value {
    let folder = folder.trim().replace('\\', "/");
    let folder = folder.trim_matches('/');
    let below = |path: &str| -> Option<usize> {
        if folder.is_empty() {
            return Some(0);
        }
        let rest = path.strip_prefix(folder)?;
        rest.starts_with('/').then_some(folder.len() + 1)
    };
    let mut all = Sum::default();
    let mut kinds: BTreeMap<Kind, Sum> = BTreeMap::new();
    let mut folders: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut largest: Vec<&Known> = Vec::new();
    for file in files {
        let Some(from) = below(&file.path) else {
            continue;
        };
        all.add(file);
        kinds.entry(Kind::of(&file.path)).or_default().add(file);
        if let Some(end) = file.path[from..].find('/') {
            folders
                .entry(&file.path[..from + end])
                .or_default()
                .add(file);
        }
        largest.push(file);
    }
    largest.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    largest.truncate(LARGEST);
    let mut folders: Vec<_> = folders.into_iter().collect();
    folders.sort_by_key(|(_, sum)| std::cmp::Reverse(sum.bytes));
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|(_, sum)| std::cmp::Reverse(sum.bytes));
    json!({
        "at": folder,
        "all": all.json(folder),
        "kinds": kinds.iter().map(|(kind, sum)| sum.json(kind.as_str())).collect::<Vec<_>>(),
        "folders": folders.iter().take(FOLDERS).map(|(path, sum)| sum.json(path)).collect::<Vec<_>>(),
        "more": folders.len().saturating_sub(FOLDERS),
        "largest": largest.iter().map(|file| json!({
            "path": file.path,
            "bytes": file.size,
            "here": file.presence == Presence::Local,
        })).collect::<Vec<_>>(),
    })
}

/// What the page asks: a look at `folder`, or `path` away first.
///
/// # Errors
///
/// When the store cannot be read or written, or `path` is no file that leaves
/// from here.
pub(crate) fn answer(node: &Node, folder: &str, gone: Option<&str>) -> Result<Value, Failure> {
    let removed = match gone {
        Some(path) => Some(crate::duplicates::remove_file(node, path)?),
        None => None,
    };
    let mut shown = to_json(node, folder)?;
    if let Some(removed) = removed {
        shown["removed"] = json!({ "bytes": removed.bytes, "days": removed.days });
    }
    Ok(shown)
}

/// The same in a terminal.
pub(crate) fn on(node: &Node, folder: &str, json: bool) -> crate::error::Result<()> {
    let shown = to_json(node, folder).map_err(|error| CliError::Usage(error.message()))?;
    if json {
        say!("{shown}");
        return Ok(());
    }
    say_on!("{}", render(&shown));
    Ok(())
}

fn render(shown: &Value) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let sum = |row: &Value| {
        let size = |key: &str| row[key].as_u64().unwrap_or(0);
        format!(
            "{:>12}  {:>8} {}  {}",
            format_size(size("bytes")),
            size("files"),
            if size("files") == 1 { "file " } else { "files" },
            row["name"].as_str().unwrap_or_default()
        )
    };
    let rows = |key: &str| shown[key].as_array().cloned().unwrap_or_default();
    let _ = writeln!(out, "{}", sum(&shown["all"]).trim_end());
    let _ = writeln!(
        out,
        "{:>12}  of it on this machine",
        format_size(shown["all"]["here"].as_u64().unwrap_or(0))
    );
    for (title, key) in [("By kind", "kinds"), ("By folder", "folders")] {
        let rows = rows(key);
        if rows.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n{title}");
        for row in &rows {
            let _ = writeln!(out, "{}", sum(row));
        }
    }
    let largest = rows("largest");
    if !largest.is_empty() {
        let _ = writeln!(out, "\nLargest files");
    }
    for row in largest {
        let _ = writeln!(
            out,
            "{:>12}  {}{}",
            format_size(row["bytes"].as_u64().unwrap_or(0)),
            row["path"].as_str().unwrap_or_default(),
            if row["here"] == true {
                ""
            } else {
                "  (not here)"
            }
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64, here: bool) -> Known {
        Known {
            path: path.to_owned(),
            size,
            modified_unix: 0,
            presence: if here {
                Presence::Local
            } else {
                Presence::Absent
            },
            content_hash: [0; 32],
        }
    }

    /// A folder counts what is in it at any depth and nothing beside it, the
    /// largest first. Sabotage: compare folders with `starts_with` alone.
    #[test]
    fn what_takes_the_space_is_counted_by_folder_and_by_kind() {
        let files = [
            file("Films/a.mkv", 900, false),
            file("Films/old/b.mp4", 500, true),
            file("Films-2/c.mkv", 5_000, true),
            file("Papers/d.pdf", 20, true),
            file("Papers/scans/e.jpg", 30, true),
            file("loose.zip", 7, true),
        ];
        let account = of(&files, "");
        assert_eq!(account["all"]["bytes"], 6_457);
        assert_eq!(account["all"]["here"], 5_557);
        let names = |shown: &Value, key: &str| -> Vec<String> {
            let listed = shown[key].as_array().expect("rows");
            listed
                .iter()
                .map(|row| row["name"].as_str().expect("name").to_owned())
                .collect()
        };
        assert_eq!(names(&account, "folders"), ["Films-2", "Films", "Papers"]);
        assert_eq!(
            names(&account, "kinds"),
            ["videos", "photos", "documents", "archives"]
        );
        assert_eq!(account["largest"][0]["path"], "Films-2/c.mkv");

        let inside = of(&files, "/Films/");
        assert_eq!(
            inside["all"]["bytes"], 1_400,
            "a folder with a name that begins the same is counted in it"
        );
        assert_eq!(names(&inside, "folders"), ["Films/old"]);
        assert_eq!(
            of(&files, "Papers")["largest"][0]["path"],
            "Papers/scans/e.jpg"
        );
    }

    /// The file sent away from the list waits in the account's trash and is no
    /// longer counted; one the account does not have is refused.
    #[test]
    fn a_large_file_sent_away_from_the_list_waits_in_the_trash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        node.store
            .write_file("Films/a.mkv", b"a long film")
            .expect("write");
        node.store.write_file("note.txt", b"short").expect("write");
        let shown = answer(&node, "", Some("Films/a.mkv")).expect("away");
        assert_eq!(shown["all"]["files"], 1, "{shown}");
        assert!(shown["removed"]["days"].as_u64() > Some(0), "{shown}");
        let trash = itsanas_store::deletion::shared(&node.store, &node.vault).expect("trash");
        assert!(trash.contains_key("Films/a.mkv"), "nobody can restore it");
        assert!(answer(&node, "", Some("Films/a.mkv")).is_err(), "twice");
    }
}
