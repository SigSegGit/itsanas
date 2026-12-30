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

use itsanas_node::config::format_size;
use itsanas_store::{Burst, Duplicate, Known, OriginTotal, Presence, deletion};
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;
use crate::terminal::{say, say_on};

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
/// would leave with its copies. Nor those of a folder shared with another
/// account: deleted there, a copy leaves theirs too, and kept there alone, it
/// is theirs to delete. Nor those of a shared album, or of one that was.
pub(crate) fn shown_files(node: &Node) -> Result<Vec<Known>, Failure> {
    let mut files = itsanas_store::catalogue(&node.store, &node.vault)?.files;
    let here = itsanas_store::trash::list(&crate::trash::record_dir(&node.home));
    let shared = deletion::shared(&node.store, &node.vault)?;
    let shelves = crate::sharing::albums::Shelves::of(node, &files)?;
    files.retain(|file| {
        !here.contains_key(&file.path)
            && !shared.contains_key(&file.path)
            && !shelves.is_apart(&file.path)
    });
    if here_only(node)? {
        // Let go here already: the other machines still have it, and this one
        // would list it for ever.
        let freed = itsanas_store::freed::list(node.store.root());
        files.retain(|file| !freed.contains(&file.path));
    }
    Ok(files)
}

/// Whether what leaves by this page leaves this machine alone, as its rule for
/// deletes says.
///
/// # Errors
///
/// When the rules cannot be read.
pub fn here_only(node: &Node) -> Result<bool, Failure> {
    let rules = deletion::rules_here(&node.store, &node.vault)?;
    Ok(rules.mode == deletion::Mode::Local)
}

/// The list as the page draws it.
///
/// # Errors
///
/// As [`duplicates`].
pub fn shown(node: &Node) -> Result<Value, Failure> {
    let _listing = node.store.hold_listing();
    let mut shown = to_json(&duplicates(node)?);
    shown["hereOnly"] = here_only(node)?.into();
    Ok(shown)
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
    /// The days they stay there; 0 when they left this machine alone.
    pub days: u64,
    /// How many stay: the file to keep is not here, or the trash cannot name
    /// the copy.
    pub left: usize,
}

impl std::fmt::Display for Removed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.days == 0 {
            return write!(
                f,
                "Copies let go on this machine alone: {} ({}).",
                self.copies,
                format_size(self.bytes)
            );
        }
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
/// group kept. With `seen`, only if the list is still the one it names; for one
/// group, only if that group is still those paths, one a line.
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
    match (which, seen) {
        // One group: what counts is that it is still the one shown.
        (Which::Of(kept), Some(shown)) => {
            let now = sorted
                .duplicates
                .iter()
                .find(|group| group.paths[0] == kept);
            check_group(now.map(|group| &group.paths), shown)?;
        }
        _ => check_seen(&sorted, seen)?,
    }
    let mut removal = Removal::new(node, &files)?;
    let copies = sorted.duplicates.iter().filter(|group| which.takes(group));
    let done = removal.copies(copies);
    removal.finish(done)
}

/// Every copy, then every shot of a burst but the one kept: the whole page at
/// once, from the list `seen` names. The bursts are read again without the
/// copies, so no file is kept by one and removed by the other.
///
/// The files go as this machine's rule for deletes says: from this machine
/// alone when it is that, and to the account's trash otherwise.
///
/// # Errors
///
/// When the list changed since it was shown, or the store cannot be written.
pub fn remove_everything(node: &Node, seen: Option<&str>) -> Result<Removed, Failure> {
    let mut files = shown_files(node)?;
    let sorted = sorting(&files);
    check_seen(&sorted, seen)?;
    let mut removal = Removal::new(node, &files)?;
    let done = removal.copies(sorted.duplicates.iter());
    let gone = removal.gone.clone();
    let first = removal.finish(done)?;
    files.retain(|file| !gone.contains(&file.path));
    let mut removal = Removal::new(node, &files)?;
    let done = removal.shots(&itsanas_store::bursts(&files));
    let then = removal.finish(done)?;
    Ok(Removed {
        copies: first.copies + then.copies,
        bytes: first.bytes.saturating_add(then.bytes),
        days: first.days,
        left: first.left + then.left,
    })
}

/// Files leaving by one choice: what is known of each, and what went so far.
struct Removal<'a> {
    node: &'a Node,
    known: std::collections::BTreeMap<&'a str, &'a Known>,
    /// Let go on this machine alone, by its rule.
    here_only: bool,
    now: u64,
    done: Removed,
    gone: std::collections::BTreeSet<String>,
}

impl<'a> Removal<'a> {
    fn new(node: &'a Node, files: &'a [Known]) -> Result<Self, Failure> {
        let rules = deletion::rules_here(&node.store, &node.vault)?;
        let here_only = rules.mode == deletion::Mode::Local;
        Ok(Self {
            node,
            known: files
                .iter()
                .map(|file| (file.path.as_str(), file))
                .collect(),
            here_only,
            now: itsanas_store::now_unix(),
            done: Removed {
                days: if here_only { 0 } else { rules.days.max(1) },
                ..Removed::default()
            },
            gone: std::collections::BTreeSet::new(),
        })
    }

    fn here(&self, path: &str) -> bool {
        self.known[path].presence == Presence::Local
    }

    /// The copies of each group, its first path kept.
    fn copies<'g>(&mut self, groups: impl Iterator<Item = &'g Duplicate>) -> Result<(), Failure> {
        for group in groups {
            let (kept, copies) = group.paths.split_first().expect("a group holds two paths");
            if !self.here(kept)
                && copies.iter().any(|copy| self.here(copy))
                && !itsanas_store::keep_from_here(&self.node.store, &self.node.vault, kept)?
            {
                self.done.left += copies.len();
                continue;
            }
            for copy in copies {
                self.take(copy, group.size)?;
            }
        }
        Ok(())
    }

    /// The shots of each burst but the first. One whose kept shot is not here
    /// is left alone, and so is a shot this machine never showed.
    fn shots(&mut self, bursts: &[Burst]) -> Result<(), Failure> {
        for burst in bursts {
            if !self.here(&burst.paths[0]) {
                self.done.left += burst.paths.len() - 1;
                continue;
            }
            for (path, size) in burst.paths.iter().zip(&burst.sizes).skip(1) {
                if self.here(path) {
                    self.take(path, *size)?;
                } else {
                    self.done.left += 1;
                }
            }
        }
        Ok(())
    }

    fn take(&mut self, path: &str, size: u64) -> Result<(), Failure> {
        if !self.here_only {
            let known = self.known[path];
            match deletion::trash_shared_known(&self.node.store, known, self.now, self.done.days) {
                Ok(()) => {}
                // A path too long for the trash's own entry: the others go on.
                Err(itsanas_store::StoreError::InvalidPath(..)) => {
                    self.done.left += 1;
                    return Ok(());
                }
                Err(error) => return Err(error.into()),
            }
        }
        self.gone.insert(path.to_owned());
        self.done.copies += 1;
        self.done.bytes = self.done.bytes.saturating_add(size);
        Ok(())
    }

    /// Seal what was written, even when `ended` early: it did happen.
    fn finish(self, ended: Result<(), Failure>) -> Result<Removed, Failure> {
        if self.here_only && ended.is_ok() {
            let paths: Vec<String> = self.gone.into_iter().collect();
            itsanas_store::trash::delete_many(
                &self.node.store,
                &self.node.vault,
                &paths,
                self.now,
            )?;
        }
        self.node.store.flush_segment()?;
        ended.map(|()| self.done)
    }
}

/// That a group is still the one `shown`, a path a line, the one kept first.
/// The rest of the list may have changed: rows clicked one after another are
/// each asked as they were seen.
fn check_group(now: Option<&Vec<String>>, shown: &str) -> Result<(), Failure> {
    if now.is_some_and(|paths| paths.iter().eq(shown.lines())) {
        return Ok(());
    }
    Err(changed())
}

fn changed() -> Failure {
    Failure::Usage(
        "The files changed since this list was shown: read it again, nothing was removed."
            .to_owned(),
    )
}

fn check_seen(sorted: &Sorting, seen: Option<&str>) -> Result<(), Failure> {
    if seen.is_some_and(|seen| seen != stamp(sorted)) {
        return Err(changed());
    }
    Ok(())
}

/// Put every shot of the burst whose kept shot is `kept` but that one in the
/// account's trash, the burst being the one `shown`, a path a line. A shot not here is
/// left alone with the rest: the one kept must be here to be looked at.
///
/// # Errors
///
/// When the list changed since it was shown, there is no such burst, or the
/// store cannot be written.
pub fn remove_burst(node: &Node, kept: &str, shown: &str) -> Result<Removed, Failure> {
    let files = shown_files(node)?;
    let sorted = sorting(&files);
    let burst = sorted
        .bursts
        .iter()
        .find(|burst| burst.paths[0] == kept)
        .ok_or_else(|| Failure::Usage(format!("{kept} keeps no burst: nothing was removed.")))?;
    check_group(Some(&burst.paths), shown)?;
    let mut removal = Removal::new(node, &files)?;
    let done = removal.shots(std::slice::from_ref(burst));
    removal.finish(done)
}

/// Put one file, chosen from a list of the largest, where the copies go.
///
/// # Errors
///
/// When it is not a file that leaves from here (in the trash already, or shared
/// with another account), or the store cannot be written.
pub(crate) fn remove_file(node: &Node, path: &str) -> Result<Removed, Failure> {
    let files = shown_files(node)?;
    let known = files.iter().find(|file| file.path == path);
    let known = known.ok_or_else(changed)?;
    let mut removal = Removal::new(node, &files)?;
    let done = removal.take(path, known.size);
    let removed = removal.finish(done)?;
    if removed.copies == 0 {
        return Err(Failure::Usage(format!(
            "this path is too long for the trash: {path}"
        )));
    }
    Ok(removed)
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
        "everything": json!({
            "copies": found.iter().map(|group| group.paths.len() - 1).sum::<usize>(),
            "shots": sorting.bursts.iter().map(|burst| burst.paths.len() - 1).sum::<usize>(),
            "freed": found.iter().map(Duplicate::freed).chain(sorting.bursts.iter().map(Burst::freed)).sum::<u64>(),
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
    /// The copies of every file, and the shots of a burst but the largest.
    Everything,
}

pub(crate) fn on(node: &Node, json: bool, take: Option<Remove>) -> crate::error::Result<()> {
    let refused = |failure: Failure| crate::error::CliError::Usage(failure.message());
    if let Some(take) = take {
        let done = match take {
            Remove::Media => remove(node, Which::Media, None),
            Remove::All => remove(node, Which::All, None),
            Remove::Everything => remove_everything(node, None),
        };
        say!("{}", done.map_err(refused)?);
        return Ok(());
    }
    let found = duplicates(node).map_err(refused)?;
    if json {
        say!("{}", to_json(&found));
    } else {
        say_on!("{}", render(&found));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Which, deletion, duplicates, remove, remove_burst, remove_everything, render, shown,
        to_json,
    };
    use crate::node::Node;

    /// Second audit, 2026-12-26: a photo put in a folder shared with somebody
    /// and kept in one's own was a duplicate, and removing it took theirs.
    /// Sabotage: do not leave the shared folders apart.
    #[test]
    fn red_team_duplicates_take_nothing_out_of_a_shared_folder() {
        use itsanas_store::sharing::{self, Share, ShareId, Side};
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("home"), "a passphrase", "camille").expect("create");
        for path in ["Photos/a.jpg", "Trip/a.jpg", "Photos/b.jpg", "Tripod/b.jpg"] {
            let bytes = &path.as_bytes()[path.len() - 5..];
            node.store.write_file(path, bytes).expect("write");
        }
        let secret = itsanas_crypto::MasterSecret::from_bytes([9; 32]);
        let share = Share {
            id: ShareId::random().expect("random"),
            side: Side::Gives,
            account: itsanas_crypto::UserKeys::derive(&secret).user_id(),
            name: "alex".to_owned(),
            folder: "Trip".to_owned(),
            may_edit: true,
            stands: true,
        };
        sharing::agree(&node.store, &node.vault, &share).expect("agree");
        node.store.flush_segment().expect("flush");
        let done = remove(&node, Which::All, None).expect("remove");
        assert_eq!(done.copies, 1);
        let trash = deletion::shared(&node.store, &node.vault).expect("trash");
        assert!(
            !trash.keys().any(|path| path.ends_with("a.jpg")),
            "{trash:?}"
        );
    }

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
        for stale in ["", "DCIM/b2.jpg\nDCIM/b1.jpg"] {
            assert!(remove_burst(&node, "DCIM/b2.jpg", stale).is_err());
        }
        assert!(trashed(&node).is_empty(), "a stale burst was removed");
        let seen = "DCIM/b2.jpg\nDCIM/b1.jpg\nDCIM/b3.jpg";
        let done = remove_burst(&node, "DCIM/b2.jpg", seen).expect("remove");
        assert_eq!(done.copies, 2);
        let mut gone = trashed(&node);
        gone.sort();
        assert_eq!(gone, ["DCIM/b1.jpg", "DCIM/b3.jpg"]);
    }

    /// Everything at once: the copies and the shots of the bursts, and of every
    /// content one file stays, and of the burst a shot, even where its largest is
    /// a copy of a photo in an album. Sabotage: read the bursts before the copies left.
    #[test]
    fn red_team_everything_at_once_leaves_one_file_of_every_content_worth_keeping() {
        let (_dir, node) = account(&[
            ("Album/best.jpg", "shot two, larger"),
            ("DCIM/b1.jpg", "shot one"),
            ("DCIM/b2.jpg", "shot two, larger"),
            ("DCIM/b3.jpg", "shot three"),
            ("DCIM/b4.jpg", "shot four"),
            ("notes/a.txt", "a note"),
            ("notes/b.txt", "a note"),
        ]);
        let listed = shown(&node).expect("listed");
        assert_eq!(listed["hereOnly"], false);
        assert!(remove_everything(&node, Some("stale")).is_err());
        assert!(trashed(&node).is_empty(), "a stale list removed files");

        let done = remove_everything(&node, listed["stamp"].as_str()).expect("remove");
        assert_eq!((done.copies, done.left), (4, 0), "{done}");
        let mut gone = trashed(&node);
        gone.sort();
        assert_eq!(
            gone,
            ["DCIM/b1.jpg", "DCIM/b2.jpg", "DCIM/b4.jpg", "notes/b.txt"],
            "a burst kept by a shot that left with the copies keeps none"
        );
        let after = shown(&node).expect("listed");
        assert_eq!(after["everything"]["copies"], 0, "{after}");
        assert_eq!(after["everything"]["shots"], 0, "{after}");
    }

    /// Two rows clicked one after the other: the second is still taken once the
    /// first changed the list, and refused when a copy nobody saw joined it.
    /// Sabotage: take whatever the group is now.
    #[test]
    fn red_team_a_row_clicked_later_takes_the_copies_it_showed_and_no_other() {
        let (_dir, node) = account(&[("a1", "one"), ("a2", "one"), ("b1", "two"), ("b2", "two")]);
        remove(&node, Which::Of("a1"), Some("a1\na2")).expect("the first row");
        node.store.write_file("b3", b"two").expect("write");
        node.store.flush_segment().expect("flush");
        assert!(remove(&node, Which::Of("b1"), Some("b1\nb2")).is_err());
        assert_eq!(trashed(&node), ["a2"], "a copy nobody was shown left");
        remove(&node, Which::Of("b1"), Some("b1\nb2\nb3")).expect("as shown now");
    }

    /// On a machine that deletes for itself only, the copies leave it alone:
    /// nothing goes to the account's trash and no other machine loses a file.
    /// Sabotage: put them in the account's trash whatever the rule.
    #[test]
    fn red_team_a_machine_that_deletes_for_itself_lets_its_copies_go_here_only() {
        let (_dir, node) = account(&[("a.txt", "a note"), ("b.txt", "a note")]);
        let rules = deletion::Rules {
            mode: deletion::Mode::Local,
            ..deletion::Rules::default()
        };
        deletion::set_rules_here(&node.store, &node.vault, Some(&rules)).expect("rules");
        // Set before the rule was: no trash here, which once meant everywhere.
        itsanas_store::trash::set_days(node.store.root(), 0).expect("days");
        let listed = shown(&node).expect("listed");
        assert_eq!(listed["hereOnly"], true);
        let done = remove_everything(&node, listed["stamp"].as_str()).expect("remove");
        assert_eq!((done.copies, done.days), (1, 0), "{done}");
        assert!(trashed(&node).is_empty(), "the account lost a file");
        assert!(
            node.store.tombstone("b.txt").expect("read").is_none(),
            "deleted everywhere"
        );
        let freed = itsanas_store::freed::list(node.store.root());
        assert!(freed.contains("b.txt"), "{freed:?}");
        let after = shown(&node).expect("listed");
        assert_eq!(after["everything"]["copies"], 0, "listed for ever: {after}");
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
