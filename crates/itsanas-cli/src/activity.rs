//! `itsanas activity` and the Settings section "What changed"
//! (`/api/activity`): which machine added, edited, moved or deleted what, and
//! when. Read from the account's logs ([`itsanas_store::activity`]): it dials
//! nobody.

use std::collections::HashMap;
use std::path::Path;

use itsanas_node::config::format_size;
use itsanas_store::activity::{Act, activity};
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

const DAY: i64 = 86_400;
/// The furthest back a page asks.
const MOST_DAYS: u64 = 3_650;
/// The most lines drawn, and the files named in one.
const LINES: usize = 200;
const NAMED: usize = 5;

/// What one machine did of one kind, in one folder, in one day.
struct Line<'a> {
    last: &'a Act,
    first: u64,
    count: usize,
    size: u64,
    named: Vec<&'a str>,
    /// The folder that holds all of them, and where those moved came from:
    /// going back in the place they went to would not bring them back.
    all_in: &'a str,
}

/// The deepest folder that holds both.
fn common<'a>(one: &'a str, other: &str) -> &'a str {
    let holds = |folder: &str| {
        other
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let mut folder = one;
    while !folder.is_empty() && !holds(folder) {
        folder = split(folder).0;
    }
    folder
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// `acts`, the newest first, a line for each day, machine, kind and folder, for
/// a person whose clock is `utc` seconds ahead of UTC.
fn lines(acts: &[Act], utc: i64) -> Vec<Line<'_>> {
    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut open: HashMap<_, usize> = HashMap::new();
    for act in acts {
        let day = (i64::try_from(act.at).unwrap_or(i64::MAX - DAY) + utc).div_euclid(DAY);
        let (folder, name) = split(&act.path);
        let at = *open
            .entry((day, act.by, act.did, folder))
            .or_insert_with(|| {
                lines.push(Line {
                    last: act,
                    first: act.at,
                    count: 0,
                    size: 0,
                    named: Vec::new(),
                    all_in: folder,
                });
                lines.len() - 1
            });
        let line = &mut lines[at];
        line.first = line.first.min(act.at);
        line.count += 1;
        line.size += act.size;
        if let Some(from) = &act.from {
            line.all_in = common(line.all_in, split(from).0);
        }
        if line.named.len() < NAMED {
            line.named.push(name);
        }
    }
    lines
}

/// What changed these last `days` days in `folder`, or in the whole account.
pub(crate) fn to_json(
    node: &Node,
    folder: &str,
    days: u64,
    utc: i64,
    now: u64,
) -> Result<Value, Failure> {
    let folder = folder.trim().trim_matches('/').replace('\\', "/");
    let since = now.saturating_sub(days.clamp(1, MOST_DAYS) * DAY.unsigned_abs());
    let mut acts = activity(&node.store, &node.vault, since)?;
    let under = |path: &str| {
        path.strip_prefix(&*folder)
            .is_some_and(|rest| folder.is_empty() || rest.is_empty() || rest.starts_with('/'))
    };
    acts.retain(|act| under(&act.path) || act.from.as_deref().is_some_and(under));
    let names = node.machine_names()?;
    let mine = node.store.device_id();
    let lines = lines(&acts, utc);
    let rows: Vec<Value> = lines
        .iter()
        .take(LINES)
        .map(|line| {
            let by = &line.last.by;
            json!({
                "at": line.last.at,
                "first": line.first,
                "machine": names.get(by).cloned().unwrap_or_else(|| by.short()),
                "here": *by == mine,
                "did": line.last.did.as_str(),
                "folder": split(&line.last.path).0,
                "all_in": line.all_in,
                "count": line.count,
                "size": line.size,
                "names": line.named,
                // Of one file alone: of several, each has its own.
                "from": line.last.from.as_ref().filter(|_| line.count == 1),
            })
        })
        .collect();
    Ok(json!({ "rows": rows, "more": lines.len().saturating_sub(LINES), "files": acts.len() }))
}

pub(crate) fn command(
    home: &Path,
    folder: &str,
    days: u64,
    json: bool,
) -> crate::error::Result<()> {
    let days = days.to_string();
    let form = [("folder", folder), ("days", &*days)];
    let shown = crate::desk::shown(home, &Ask::new("activity", &form))?;
    if json {
        println!("{shown}");
    } else {
        print!("{}", render(&shown));
    }
    Ok(())
}

fn render(shown: &Value) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    let rows = shown["rows"].as_array().map_or(&[][..], Vec::as_slice);
    for row in rows {
        let word = |key: &str| row[key].as_str().unwrap_or_default();
        let count = row["count"].as_u64().unwrap_or(0);
        let names: Vec<&str> = row["names"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let more = count.saturating_sub(names.len() as u64);
        let _ = write!(
            text,
            "{}  {}  {} {count} ({})  {}/{}",
            crate::control::describe_moment(row["at"].as_u64().unwrap_or(0)).unwrap_or_default(),
            word("machine"),
            word("did"),
            format_size(row["size"].as_u64().unwrap_or(0)),
            word("folder"),
            names.join(", "),
        );
        if let Some(from) = row["from"].as_str() {
            let _ = write!(text, " (was {from})");
        }
        if more > 0 {
            let _ = write!(text, " and {more} more");
        }
        text.push('\n');
    }
    if rows.is_empty() {
        text.push_str("Nothing changed in that time.\n");
    }
    if let Some(more @ 1..) = shown["more"].as_u64() {
        let _ = writeln!(text, "and {more} lines more: name a folder, or fewer days.");
    }
    text
}

#[cfg(test)]
mod tests {
    use itsanas_store::now_unix;

    use super::*;

    /// A thousand photos brought in are one line that says how many, a move
    /// says from where, and a folder named leaves the others out.
    #[test]
    fn what_a_machine_did_in_a_folder_in_a_day_is_one_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "camille").expect("create");
        for at in 0..7 {
            let path = format!("Lisbon/{at}.jpg");
            node.store
                .write_file(&path, path.as_bytes())
                .expect("write");
        }
        node.store.write_file("notes.txt", b"notes").expect("write");
        itsanas_store::rename_known(&node.store, &node.vault, "notes.txt", "old/notes.txt")
            .expect("rename");
        // Past midnight between two writes, there would be a line each.
        let look = |folder: &str| to_json(&node, folder, 1, 0, now_unix()).expect("look");
        let all = look("");
        assert_eq!(all["files"], 9, "{all}");
        let row = |did: &str| {
            let rows = all["rows"].as_array().expect("rows");
            let of = rows.iter().find(|row| row["did"] == did);
            of.unwrap_or_else(|| panic!("no {did} in {all}")).clone()
        };
        let moved = row("moved");
        assert_eq!(moved["from"], "notes.txt");
        assert_eq!(moved["all_in"], "", "it left the top");
        assert_eq!(row("added")["all_in"], row("added")["folder"]);
        for (one, other, both) in [
            ("a/b/c", "a/b/d", "a/b"),
            ("a/bc", "a/b", "a"),
            ("a", "a/b", "a"),
            ("a", "b", ""),
        ] {
            assert_eq!(common(one, other), both);
        }
        assert_eq!(
            (&moved["folder"], &moved["here"]),
            (&"old".into(), &true.into())
        );
        let lisbon = look("Lisbon/");
        assert_eq!(lisbon["files"], 7);
        assert_eq!(
            lisbon["rows"][0]["names"].as_array().map(Vec::len),
            Some(NAMED)
        );
        assert!(render(&lisbon).contains("added 7"), "{}", render(&lisbon));
        assert_eq!(look("Lis")["files"], 0, "a folder is a whole name");
    }
}
