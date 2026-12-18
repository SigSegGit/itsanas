//! `itsanas duplicates` and the Settings section "Duplicates"
//! (`/api/duplicates`): the account's exact duplicates, the one to keep first,
//! with what removing the others would free on a device holding them all,
//! then what is not the owner's own (forwarded media, screenshots, downloads)
//! with its size (PHONE-LIBRARY.md, part B). Read from the account's log: it
//! dials nobody.
//!
//! Removing the copies ([`remove`]) puts them in the account's trash, where any
//! machine restores them until their days are over, and never the file kept.

use std::fmt::Write as _;
use std::path::Path;

use itsanas_node::config::format_size;
use itsanas_store::{Burst, Duplicate, Known, OriginTotal, Presence, deletion};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;

/// What sorting would act on: the exact duplicates and what is not the
/// owner's own.
#[derive(Clone, Debug, Default)]
pub struct Sorting {
    /// As [`fn@itsanas_store::duplicates`] finds them.
    pub duplicates: Vec<Duplicate>,
    /// As [`fn@itsanas_store::not_taken`] counts them.
    pub not_taken: Vec<OriginTotal>,
    /// As [`fn@itsanas_store::bursts`] finds them: a suggestion, removed one
    /// burst at a time.
    pub bursts: Vec<Burst>,
}

/// The account's exact duplicates and what is not its owner's own.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn duplicates(node: &Node) -> Result<Sorting, Failure> {
    Ok(sorting(&shown_files(node)?))
}

fn sorting(files: &[Known]) -> Sorting {
    Sorting {
        duplicates: itsanas_store::duplicates(files),
        not_taken: itsanas_store::not_taken(files),
        bursts: itsanas_store::bursts(files),
    }
}

/// The account's files but those in a trash: one of them kept as the original
/// would leave with its copies.
fn shown_files(node: &Node) -> Result<Vec<Known>, Failure> {
    let mut files = itsanas_store::catalogue(&node.store, &node.vault)?.files;
    let here = itsanas_store::trash::list(&crate::trash::record_dir(&node.home));
    let shared = deletion::shared(&node.store, &node.vault)?;
    files.retain(|file| !here.contains_key(&file.path) && !shared.contains_key(&file.path));
    Ok(files)
}

/// Whose copies to remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which<'a> {
    /// Every photo, film and recording's ([`itsanas_store::is_media`]).
    Media,
    /// Every file's.
    All,
    /// Those of the file kept at this path.
    Of(&'a str),
}

impl Which<'_> {
    fn takes(self, group: &Duplicate) -> bool {
        match self {
            Self::Media => media(group),
            Self::All => true,
            Self::Of(kept) => group.paths[0] == kept,
        }
    }
}

fn media(group: &Duplicate) -> bool {
    group.paths.iter().all(|path| itsanas_store::is_media(path))
}

/// What names a list of duplicates and bursts: the page sends back the one it
/// showed, so nothing leaves that the person was not shown.
fn stamp(sorting: &Sorting) -> String {
    let mut hasher = blake3::Hasher::new();
    let duplicates = sorting.duplicates.iter().map(|group| &group.paths);
    let bursts = sorting.bursts.iter().map(|burst| &burst.paths);
    // Each path ended, each group ended: `[a, b], [c]` is not `[a], [b, c]`.
    for group in duplicates.chain(bursts) {
        for path in group {
            hasher.update(path.as_bytes());
            hasher.update(b"\0");
        }
        hasher.update(b"\x01");
    }
    hasher.finalize().to_hex()[..16].to_owned()
}

/// What [`remove`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removed {
    /// How many copies went to the trash.
    pub copies: usize,
    /// Their size together.
    pub bytes: u64,
    /// The days they stay there.
    pub days: u64,
    /// How many stay: the file to keep is not here, or the trash cannot name
    /// the copy.
    pub left: usize,
}

impl std::fmt::Display for Removed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Copies put in the trash of the account: {} ({}). They leave every machine in {} days, unless one restores them.",
            self.copies,
            format_size(self.bytes),
            self.days
        )?;
        if self.left > 0 {
            write!(
                f,
                " Copies left alone: {}, the file to keep is not on this machine or the path is too long.",
                self.left
            )?;
        }
        Ok(())
    }
}

/// Put the copies of `which` in the account's trash, the first path of each
/// group kept. With `seen`, only if the list is still the one it names.
///
/// A file kept whose content is here under a copy's name only is kept here
/// first; one that cannot be is left alone, its copies with it.
///
/// # Errors
///
/// When the list changed since it was shown, or the store cannot be written.
pub fn remove(node: &Node, which: Which<'_>, seen: Option<&str>) -> Result<Removed, Failure> {
    let files = shown_files(node)?;
    let sorted = sorting(&files);
    check_seen(&sorted, seen)?;
    let found = sorted.duplicates;
    let known: std::collections::BTreeMap<&str, &Known> = files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    let here = |path: &str| known[path].presence == Presence::Local;
    let mut done = Removed {
        days: deletion::rules_here(&node.store, &node.vault)?.days.max(1),
        ..Removed::default()
    };
    let now = itsanas_store::now_unix();
    for group in found.iter().filter(|group| which.takes(group)) {
        let (kept, copies) = group.paths.split_first().expect("a group holds two paths");
        if !here(kept)
            && copies.iter().any(|copy| here(copy))
            && !itsanas_store::keep_from_here(&node.store, &node.vault, kept)?
        {
            done.left += copies.len();
            continue;
        }
        for copy in copies {
            match deletion::trash_shared_known(&node.store, known[copy.as_str()], now, done.days) {
                Ok(()) => {
                    done.copies += 1;
                    done.bytes = done.bytes.saturating_add(group.size);
                }
                // A path too long for the trash's own entry: the others go on.
                Err(itsanas_store::StoreError::InvalidPath(..)) => done.left += 1,
                Err(error) => {
                    node.store.flush_segment()?;
                    return Err(error.into());
                }
            }
        }
    }
    node.store.flush_segment()?;
    Ok(done)
}

fn check_seen(sorted: &Sorting, seen: Option<&str>) -> Result<(), Failure> {
    if seen.is_some_and(|seen| seen != stamp(sorted)) {
        return Err(Failure::Usage(
            "The files changed since this list was shown: read it again, nothing was removed."
                .to_owned(),
        ));
    }
    Ok(())
}

/// Put every shot of the burst whose kept shot is `kept` but that one in the
/// account's trash, the list being the one `seen` names. A shot not here is
/// left alone with the rest: the one kept must be here to be looked at.
///
/// # Errors
///
/// When the list changed since it was shown, there is no such burst, or the
/// store cannot be written.
pub fn remove_burst(node: &Node, kept: &str, seen: &str) -> Result<Removed, Failure> {
    let files = shown_files(node)?;
    let sorted = sorting(&files);
    check_seen(&sorted, Some(seen))?;
    let burst = sorted
        .bursts
        .iter()
        .find(|burst| burst.paths[0] == kept)
        .ok_or_else(|| Failure::Usage(format!("{kept} keeps no burst: nothing was removed.")))?;
    let known: std::collections::BTreeMap<&str, &Known> = files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    let mut done = Removed {
        days: deletion::rules_here(&node.store, &node.vault)?.days.max(1),
        ..Removed::default()
    };
    if known[kept].presence != Presence::Local {
        done.left = burst.paths.len() - 1;
        return Ok(done);
    }
    let now = itsanas_store::now_unix();
    for (path, size) in burst.paths.iter().zip(&burst.sizes).skip(1) {
        // A shot not here is a photo this machine never showed: left alone.
        if known[path.as_str()].presence != Presence::Local {
            done.left += 1;
            continue;
        }
        match deletion::trash_shared_known(&node.store, known[path.as_str()], now, done.days) {
            Ok(()) => {
                done.copies += 1;
                done.bytes = done.bytes.saturating_add(*size);
            }
            Err(itsanas_store::StoreError::InvalidPath(..)) => done.left += 1,
            Err(error) => {
                node.store.flush_segment()?;
                return Err(error.into());
            }
        }
    }
    node.store.flush_segment()?;
    Ok(done)
}

/// What `/api/duplicates` and `itsanas duplicates --json` answer.
#[must_use]
pub fn to_json(sorting: &Sorting) -> Value {
    let found = &sorting.duplicates;
    json!({
        "freed": found.iter().map(Duplicate::freed).sum::<u64>(),
        "stamp": stamp(sorting),
        "media": json!({
            "copies": found.iter().filter(|group| media(group)).map(|group| group.paths.len() - 1).sum::<usize>(),
            "freed": found.iter().filter(|group| media(group)).map(Duplicate::freed).sum::<u64>(),
        }),
        "groups": found.iter().map(|group| json!({
            "size": group.size,
            "freed": group.freed(),
            "keep": group.paths[0],
            "others": group.paths[1..],
        })).collect::<Vec<_>>(),
        "notTaken": sorting.not_taken.iter().map(|total| json!({
            "origin": total.origin.name(),
            "files": total.files,
            "bytes": total.bytes,
        })).collect::<Vec<_>>(),
        "bursts": sorting.bursts.iter().map(|burst| json!({
            "keep": burst.paths[0],
            "others": burst.paths[1..],
            "freed": burst.freed(),
        })).collect::<Vec<_>>(),
    })
}

/// The text `itsanas duplicates` prints.
#[must_use]
pub fn render(sorting: &Sorting) -> String {
    let mut out = render_duplicates(&sorting.duplicates);
    if !sorting.bursts.is_empty() {
        let freed: u64 = sorting.bursts.iter().map(Burst::freed).sum();
        let _ = writeln!(
            out,
            "\n{} bursts of shots a second apart: keeping the largest of each frees {}.",
            sorting.bursts.len(),
            format_size(freed)
        );
        for burst in &sorting.bursts {
            let _ = writeln!(
                out,
                "  keep {} and {} shots more ({})",
                burst.paths[0],
                burst.paths.len() - 1,
                format_size(burst.freed())
            );
        }
    }
    if !sorting.not_taken.is_empty() {
        out.push_str("\nNot taken by this account's owner, still backed up:\n");
        for total in &sorting.not_taken {
            let _ = writeln!(
                out,
                "  {:<12} {} files, {}",
                total.origin.name(),
                total.files,
                format_size(total.bytes)
            );
        }
    }
    out
}

fn render_duplicates(found: &[Duplicate]) -> String {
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

/// What `itsanas duplicates --remove` takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Remove {
    /// The copies of photos, films and recordings.
    Media,
    /// The copies of every file.
    All,
}

pub(crate) fn command(home: &Path, json: bool, take: Option<Remove>) -> crate::error::Result<()> {
    let node = crate::opening::open(home)?;
    let refused = |failure: Failure| crate::error::CliError::Usage(failure.message());
    if let Some(take) = take {
        let which = match take {
            Remove::Media => Which::Media,
            Remove::All => Which::All,
        };
        println!("{}", remove(&node, which, None).map_err(refused)?);
        return Ok(());
    }
    let found = duplicates(&node).map_err(refused)?;
    if json {
        println!("{}", to_json(&found));
    } else {
        print!("{}", render(&found));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Which, duplicates, remove, remove_burst, render, to_json};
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
        node.store
            .write_file("Download/notice.pdf", b"a leaflet")
            .expect("write");
        node.store.flush_segment().expect("flush");

        let found = duplicates(&node).expect("duplicates");
        let answer = to_json(&found);
        assert_eq!(answer["freed"], 9, "one copy of nine bytes: {answer}");
        assert_eq!(
            answer["groups"][0]["others"].as_array().map(Vec::len),
            Some(1)
        );
        assert_eq!(
            answer["notTaken"],
            serde_json::json!([
                {"origin": "forwarded", "files": 1, "bytes": 9},
                {"origin": "downloads", "files": 1, "bytes": 9},
            ]),
            "{answer}"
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
        assert!(text.contains("downloads    1 files"), "{text}");
    }

    fn account(files: &[(&str, &str)]) -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "camille").expect("create");
        for (path, content) in files {
            node.store
                .write_file(path, content.as_bytes())
                .expect("write");
        }
        node.store.flush_segment().expect("flush");
        (dir, node)
    }

    fn trashed(node: &Node) -> Vec<String> {
        itsanas_store::deletion::shared(&node.store, &node.vault)
            .expect("trash")
            .into_keys()
            .collect()
    }

    /// One click takes the copies of the photos, keeps one of each, and leaves
    /// a file that projects hold twice on purpose. What went is restorable.
    /// Sabotage: take every group for media.
    #[test]
    fn red_team_one_click_removes_the_copies_of_photos_and_keeps_one_of_each() {
        let (_dir, node) = account(&[
            ("DCIM/1.jpg", "one photo"),
            ("WhatsApp/1.jpg", "one photo"),
            ("Export/1.jpg", "one photo"),
            ("a/LICENSE", "the licence"),
            ("b/LICENSE", "the licence"),
        ]);
        let shown = duplicates(&node).expect("duplicates");
        let kept = shown
            .duplicates
            .iter()
            .find(|group| group.paths.len() == 3)
            .expect("the photo")
            .paths[0]
            .clone();
        let said = remove(&node, Which::Media, None).expect("remove");
        let gone = trashed(&node);
        assert_eq!(gone.len(), 2, "{said:?} {gone:?}");
        assert!(!gone.contains(&kept), "the original went with its copies");
        assert!(
            gone.iter().all(|path| itsanas_store::is_media(path)),
            "a licence two projects need left one of them: {gone:?}"
        );
        assert_eq!((said.copies, said.bytes), (2, 18), "{said}");
        let left = duplicates(&node).expect("duplicates").duplicates;
        assert_eq!(left.len(), 1, "a file in the trash is listed: {left:?}");
        remove(&node, Which::All, None).expect("remove");
        assert_eq!(trashed(&node).len(), 3);
    }

    /// The oldest file in the trash is not the one to keep: its copy would
    /// leave with it. Sabotage: list the trash's files too.
    #[test]
    fn red_team_a_file_in_the_trash_is_never_the_one_kept() {
        let (_dir, node) = account(&[("a.jpg", "one photo"), ("b.jpg", "one photo")]);
        let oldest = duplicates(&node).expect("duplicates").duplicates[0].paths[0].clone();
        itsanas_store::deletion::trash_shared(&node.store, &oldest, 1_000, 30).expect("trash");
        node.store.flush_segment().expect("flush");
        remove(&node, Which::All, None).expect("remove");
        assert_eq!(
            trashed(&node),
            [oldest],
            "the last copy of a photo went to the trash after the first"
        );
    }

    /// A list that changed since it was shown removes nothing. Sabotage: take
    /// any stamp.
    #[test]
    fn red_team_nothing_leaves_that_the_list_did_not_show() {
        let (_dir, node) = account(&[("a.jpg", "one photo"), ("b.jpg", "one photo")]);
        let shown = to_json(&duplicates(&node).expect("duplicates"));
        let stamp = shown["stamp"].as_str().expect("a stamp").to_owned();
        node.store.write_file("c.jpg", b"one photo").expect("write");
        node.store.flush_segment().expect("flush");
        let refused = remove(&node, Which::All, Some(&stamp));
        assert!(refused.is_err(), "{refused:?}");
        assert!(trashed(&node).is_empty(), "a file not shown left");
        let shown = to_json(&duplicates(&node).expect("duplicates"));
        remove(&node, Which::All, shown["stamp"].as_str()).expect("remove");
        assert_eq!(trashed(&node).len(), 2);
    }

    /// A burst is removed only on its own button, the largest shot kept and
    /// the others restorable from the trash; a list changed since it was shown
    /// removes nothing. Sabotage: trash every shot, the kept one included.
    #[test]
    fn red_team_a_burst_removed_keeps_its_largest_shot_and_nothing_else() {
        let (_dir, node) = account(&[
            ("DCIM/b1.jpg", "shot one"),
            ("DCIM/b2.jpg", "shot two, larger"),
            ("DCIM/b3.jpg", "shot three"),
        ]);
        let shown = to_json(&duplicates(&node).expect("duplicates"));
        assert_eq!(shown["bursts"][0]["keep"], "DCIM/b2.jpg", "{shown}");
        assert!(
            trashed(&node).is_empty(),
            "listing a burst removed something"
        );
        let stamp = shown["stamp"].as_str().expect("a stamp");
        assert!(remove_burst(&node, "DCIM/b2.jpg", "stale").is_err());
        assert!(trashed(&node).is_empty(), "a stale list removed shots");
        let done = remove_burst(&node, "DCIM/b2.jpg", stamp).expect("remove");
        assert_eq!(done.copies, 2);
        let mut gone = trashed(&node);
        gone.sort();
        assert_eq!(gone, ["DCIM/b1.jpg", "DCIM/b3.jpg"]);
    }

    /// The file to keep came from another machine and is not here, its content
    /// is, under the copy's name: it is kept here before the copy goes, or the
    /// last chunks would leave with it. Sabotage: skip `keep_from_here`.
    #[test]
    fn red_team_the_file_kept_holds_its_content_before_its_copy_goes() {
        let (_dir, _pc, phone) = crate::testing::one_that_knows_of(&[("DCIM/1.jpg", "one photo")]);
        std::thread::sleep(std::time::Duration::from_millis(1_100));
        phone
            .store
            .write_file("WhatsApp/1.jpg", b"one photo")
            .expect("write");
        phone.store.flush_segment().expect("flush");
        let found = duplicates(&phone).expect("duplicates").duplicates;
        assert_eq!(found[0].paths, ["DCIM/1.jpg", "WhatsApp/1.jpg"]);
        assert!(phone.store.stat("DCIM/1.jpg").expect("stat").is_none());

        remove(&phone, Which::Of("DCIM/1.jpg"), None).expect("remove");
        assert_eq!(trashed(&phone), ["WhatsApp/1.jpg"]);
        assert!(
            phone.store.stat("DCIM/1.jpg").expect("stat").is_some(),
            "the content of the photo kept rests on a file in the trash"
        );
    }

    /// A machine that holds a photo under the copy's name alone, the copy then
    /// deleted from another: `gc` there keeps the content, which the file kept
    /// still needs and no one else may have. Sabotage: collect it all.
    #[test]
    fn red_team_gc_keeps_what_a_file_of_the_account_not_held_here_needs() {
        let (_dir, _pc, phone) = crate::testing::one_that_knows_of(&[("DCIM/1.jpg", "one photo")]);
        let chunk = phone
            .store
            .write_file("WhatsApp/1.jpg", b"one photo")
            .expect("write")
            .chunks[0];
        let alone = phone
            .store
            .write_file("old.txt", b"needed by nothing")
            .expect("write")
            .chunks[0];
        for path in ["WhatsApp/1.jpg", "old.txt"] {
            phone.store.remove_file(path).expect("remove");
        }
        phone.store.flush_segment().expect("flush");
        crate::doctor::collect(&phone, 0).expect("gc");
        assert!(
            phone.store.has_chunk(&chunk),
            "the last content of a photo the account still lists was collected"
        );
        assert!(!phone.store.has_chunk(&alone), "gc collects nothing");
    }
}
