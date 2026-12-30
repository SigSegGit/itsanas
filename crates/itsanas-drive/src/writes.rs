//! What a file saved, deleted or renamed in the folder does to the account.
//!
//! # The answer
//!
//! The folder is the account, so it does what any synced folder does here: a
//! saved file is a new version on every machine, a deleted one is deleted on
//! every machine. What makes a drive different is that Windows reports each act
//! as it happens, half-written files and editors' scratch files included. So:
//!
//! - **Nothing is read at once.** A change waits until [`SETTLE_SECS`] have gone
//!   by with nothing further on that path ([`Settling`]).
//! - **Scratch files stay out** ([`may_keep`]): Office's `~$` locks, `.tmp` and
//!   half a download would otherwise reach every machine.
//! - **A wave of deletions is refused** ([`Deletions`]), the rule
//!   `itsanas-folder` applies to a synced folder. Something deleting most of the
//!   account through this folder is more often a program than a person, and
//!   here one act reaches every copy. The account keeps the files.
//!
//! Recycling a file is a rename to outside the folder, and Windows reports it
//! so: it is a deletion. Restoring it is a file moved in.
//!
//! All of this is here and not in `projfs.rs` because it can be tested on any
//! system, with no driver.

use crate::names::{find, key, placed, rest_under};
use itsanas_folder::DELETIONS_ALWAYS_ALLOWED;
use std::io;
use std::path::Path;

/// How long a path stays quiet before its change is read.
pub const SETTLE_SECS: u64 = 2;

/// How far back [`Deletions`] counts: a slow wave is still a wave.
const DELETION_WINDOW_SECS: u64 = 3600;

/// What Windows reported, in this crate's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Created,
    Modified,
    Deleted,
    Renamed,
}

/// What a report means for the account. Paths are logical (`crate::logical`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Change {
    Written(String),
    Deleted(String),
    Renamed { from: String, to: String },
}

/// The change a report stands for, if any. An account stores paths and not a
/// tree, so a directory created or closed means nothing until a file is in it.
#[must_use]
pub fn change_of(event: Event, path: &str, destination: &str, directory: bool) -> Option<Change> {
    let path = crate::logical(path);
    let destination = crate::logical(destination);
    match event {
        Event::Created | Event::Modified if directory || path.is_empty() => None,
        Event::Created | Event::Modified => Some(Change::Written(path)),
        Event::Deleted if path.is_empty() => None,
        Event::Deleted => Some(Change::Deleted(path)),
        Event::Renamed => match (path.is_empty(), destination.is_empty()) {
            (true, true) => None,
            (true, false) => Some(Change::Written(destination)),
            (false, true) => Some(Change::Deleted(path)),
            (false, false) => Some(Change::Renamed {
                from: path,
                to: destination,
            }),
        },
    }
}

/// Whether a file with this path belongs in the account at all.
#[must_use]
pub fn may_keep(path: &str) -> bool {
    !path.is_empty() && !path.ends_with('/') && !itsanas_folder::scan::is_ignored(path)
}

/// The files a written `path` under `root` stands for: itself, or every file
/// under it when it is a directory, the root for an empty one, scratch files
/// left out. With them, what of it could not be read, which hides none of the
/// rest.
///
/// A link is never followed, as `itsanas-folder`'s scan never follows one: a
/// junction to the profile moved into the drive would upload `.ssh`. On
/// Windows `is_symlink` covers junctions too, and not the reparse points
/// `ProjFS` puts on its own placeholders.
#[must_use]
pub fn files_to_keep(root: &Path, path: &str) -> (Vec<String>, Vec<(String, io::Error)>) {
    let (mut files, mut unread) = (Vec::new(), Vec::new());
    gather(root, path, &mut files, &mut unread);
    (files, unread)
}

fn gather(root: &Path, path: &str, files: &mut Vec<String>, unread: &mut Vec<(String, io::Error)>) {
    let real = root.join(path);
    let looked = std::fs::symlink_metadata(&real).and_then(|metadata| {
        if metadata.is_symlink() {
            return Ok(());
        }
        if !metadata.is_dir() {
            files.push(path.to_owned());
            return Ok(());
        }
        for entry in std::fs::read_dir(&real)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let child = if path.is_empty() {
                name
            } else {
                format!("{path}/{name}")
            };
            // A folder is judged by the files in it: `Old.tmp` is no scratch file.
            if entry.file_type()?.is_dir() || may_keep(&child) {
                gather(root, &child, files, unread);
            }
        }
        Ok(())
    });
    if let Err(error) = looked {
        unread.push((path.to_owned(), error));
    }
}

/// Changes waiting for their path to go quiet, in the order they happened.
#[derive(Debug, Default)]
pub struct Settling {
    waiting: Vec<(Change, u64)>,
}

impl Settling {
    /// Add a change. A file written again waits again, and a file deleted needs
    /// no write that came before it read.
    pub fn push(&mut self, change: Change, now: u64) {
        let mut moved = Vec::new();
        self.waiting.retain(|(before, _)| match (before, &change) {
            (Change::Written(p), Change::Written(path) | Change::Deleted(path)) => p != path,
            // Its bytes are at the new name now, and are read there once the
            // account has given it that name.
            (Change::Written(p), Change::Renamed { from, to }) if is_or_under(p, from) => {
                moved.push(Change::Written(format!("{to}{}", &p[from.len()..])));
                false
            }
            _ => true,
        });
        self.waiting.push((change, now));
        self.waiting
            .extend(moved.into_iter().map(|change| (change, now)));
    }

    /// Have `changes`, which could not be applied, wait again ahead of all that
    /// came after them.
    pub fn put_back(&mut self, changes: Vec<Change>, now: u64) {
        let again = changes.into_iter().map(|change| (change, now));
        self.waiting.splice(0..0, again);
    }

    /// The changes whose time has come. Only from the front: a rename applied
    /// ahead of the write before it would move the wrong bytes.
    pub fn due(&mut self, now: u64) -> Vec<Change> {
        let ready = self
            .waiting
            .iter()
            .take_while(|(_, at)| now.saturating_sub(*at) >= SETTLE_SECS)
            .count();
        self.waiting
            .drain(..ready)
            .map(|(change, _)| change)
            .collect()
    }
}

/// The deletions of the last hour, to tell a person from a wave.
#[derive(Debug, Default)]
pub struct Deletions {
    recent: Vec<u64>,
}

impl Deletions {
    /// Whether `count` more deletions may go ahead on an account that holds
    /// `known` files now, and note them if so. The rule of `itsanas-folder`:
    /// a few always may, more than half of what was there may not.
    pub fn allow(&mut self, count: usize, known: usize, now: u64) -> bool {
        // A save deletes nothing, and a refused wave must not stop saves.
        if count == 0 {
            return true;
        }
        self.recent
            .retain(|at| now.saturating_sub(*at) < DELETION_WINDOW_SECS);
        let total = self.recent.len() + count;
        let held = known + self.recent.len();
        if total > DELETIONS_ALWAYS_ALLOWED && total * 2 > held {
            return false;
        }
        self.recent.extend(std::iter::repeat_n(now, count));
        true
    }
}

/// What applying a change needs from the account.
pub trait Target {
    /// Every path the account has.
    ///
    /// # Errors
    ///
    /// When the account cannot be read.
    fn known(&self) -> io::Result<Vec<String>>;
    /// Read this path from the disk into the account, a directory's files too.
    ///
    /// # Errors
    ///
    /// When it cannot be read or the account will not take it.
    fn keep(&self, path: &str) -> io::Result<()>;
    /// Have what was kept go to the other machines, all in one segment of the log.
    ///
    /// # Errors
    ///
    /// When the account cannot be written.
    fn seal(&self) -> io::Result<()> {
        Ok(())
    }
    /// Whether `path` is a folder on the disk, whose files each have their own
    /// name to be judged by.
    fn is_folder(&self, path: &str) -> bool;
    /// Delete these files from the account, all in one go: one segment per
    /// file pushed a big folder past what a listing reads of the log.
    ///
    /// # Errors
    ///
    /// When the account cannot be written.
    fn remove(&self, paths: &[String]) -> io::Result<()>;
    /// Give files of the account, each `(old, new)`, new names, all in one go.
    /// Not through the disk: a file renamed before it was ever opened has no
    /// bytes there. A new name that is taken is replaced, as the person agreed
    /// to in the file manager.
    ///
    /// # Errors
    ///
    /// When the account will not take a name or cannot be written.
    fn rename(&self, moves: &[(String, String)]) -> io::Result<()>;
}

/// Whether trying again can help. A file an editor holds open refuses a read for
/// a moment; a file the account no longer has will not be deleted by asking
/// five times.
#[must_use]
pub fn worth_retrying(error: &io::Error) -> bool {
    error.kind() != io::ErrorKind::Unsupported
}

/// Whether `candidate` is `path` or under it.
fn is_or_under(candidate: &str, path: &str) -> bool {
    candidate
        .strip_prefix(path)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The files of the account Windows means by `path`, the file there or all
/// those of a folder, each with what is left of its name after it. Windows takes
/// two spellings for one, so a folder is every folder it shows as one, while of
/// two files it can only be the one it shows, in two such folders as well.
fn meant<'a>(known: &'a [String], path: &str) -> Vec<(&'a String, &'a str)> {
    if let Some(one) = find(known.iter().map(String::as_str), path) {
        let one = known.iter().find(|file| *file == one);
        return one.map(|one| (one, "")).into_iter().collect();
    }
    let mut shown = std::collections::BTreeSet::new();
    let under = |file: &'a String| Some((file, rest_under(file, path)?));
    let all = known.iter().filter_map(under);
    all.filter(|(_, rest)| shown.insert(key(rest))).collect()
}

/// How many of the account's files a change would delete.
#[must_use]
pub fn deleted_by(change: &Change, known: &[String]) -> usize {
    match change {
        Change::Written(_) => 0,
        Change::Deleted(path) | Change::Renamed { from: path, .. } => meant(known, path).len(),
    }
}

/// Apply one change to the account.
///
/// # Errors
///
/// Whatever the account or the disk answered; what was done before it stays done.
pub fn apply(change: &Change, known: &[String], target: &impl Target) -> io::Result<()> {
    match change {
        Change::Written(path) => {
            if may_keep(path) || target.is_folder(path) {
                target.keep(path)?;
            }
        }
        Change::Deleted(path) => {
            let gone = meant(known, path).into_iter().map(|(file, _)| file.clone());
            let gone: Vec<String> = gone.collect();
            if !gone.is_empty() {
                target.remove(&gone)?;
            }
        }
        Change::Renamed { from, to } => {
            let moved = meant(known, from);
            // Not in the account: an editor's scratch file becoming the real
            // one, which is how Office saves. The bytes are on the disk.
            if moved.is_empty() && (may_keep(to) || target.is_folder(to)) {
                target.keep(to)?;
            }
            let others: Vec<String> = known
                .iter()
                .filter(|file| !moved.iter().any(|(one, _)| one == file))
                .cloned()
                .collect();
            let pairs: Vec<(String, String)> = moved
                .into_iter()
                .map(|(file, rest)| {
                    let new = if rest.is_empty() {
                        placed(&others, to)
                    } else {
                        placed(&others, &format!("{to}/{rest}"))
                    };
                    (file.clone(), new)
                })
                // Renamed to a scratch name (Word's save, or a program renaming
                // everything to .tmp): the account keeps it under its old name.
                .filter(|(_, new)| may_keep(new))
                .collect();
            if !pairs.is_empty() {
                target.rename(&pairs)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Change, Deletions, Event, SETTLE_SECS, Settling, Target, apply, change_of, deleted_by,
        files_to_keep, may_keep,
    };
    use std::{cell::RefCell, io};

    fn written(path: &str) -> Change {
        Change::Written(path.to_owned())
    }

    #[derive(Default)]
    struct Account {
        log: RefCell<Vec<String>>,
        refuse_renames: bool,
    }

    impl Target for Account {
        fn known(&self) -> io::Result<Vec<String>> {
            Ok(Vec::new())
        }
        fn keep(&self, path: &str) -> io::Result<()> {
            self.log.borrow_mut().push(format!("keep {path}"));
            Ok(())
        }
        fn is_folder(&self, path: &str) -> bool {
            path.ends_with("folder.tmp")
        }
        fn remove(&self, paths: &[String]) -> io::Result<()> {
            self.log
                .borrow_mut()
                .push(format!("remove {}", paths.join(" ")));
            Ok(())
        }
        fn rename(&self, moves: &[(String, String)]) -> io::Result<()> {
            if self.refuse_renames {
                return Err(io::Error::other("the account cannot be written"));
            }
            let moves: Vec<String> = moves.iter().map(|(a, b)| format!("{a}>{b}")).collect();
            self.log
                .borrow_mut()
                .push(format!("rename {}", moves.join(" ")));
            Ok(())
        }
    }

    fn known(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| (*p).to_owned()).collect()
    }

    /// Sabotage: read an empty destination as a real rename.
    #[test]
    fn red_team_recycling_a_file_is_a_deletion_and_restoring_it_a_write() {
        assert_eq!(
            change_of(Event::Renamed, "a\\b.txt", "", false),
            Some(Change::Deleted("a/b.txt".to_owned())),
            "a file sent to the recycle bin stays in the account, on every machine"
        );
        assert_eq!(
            change_of(Event::Renamed, "", "a\\b.txt", false),
            Some(written("a/b.txt")),
            "a file restored from the recycle bin never comes back to the account"
        );
        assert_eq!(
            change_of(Event::Renamed, "a.txt", "b\\a.txt", false),
            Some(Change::Renamed {
                from: "a.txt".to_owned(),
                to: "b/a.txt".to_owned()
            })
        );
    }

    #[test]
    fn a_directory_alone_is_nothing_to_keep() {
        assert_eq!(change_of(Event::Created, "photos", "", true), None);
        assert_eq!(change_of(Event::Modified, "photos", "", true), None);
        assert_eq!(
            change_of(Event::Modified, "photos\\a.jpg", "", false),
            Some(written("photos/a.jpg"))
        );
    }

    /// Sabotage: let them all in.
    #[test]
    fn red_team_an_editors_scratch_files_never_reach_the_account() {
        for scratch in [
            "docs/~$report.docx",
            "docs/~WRL0001.tmp",
            "docs/.~lock.report.odt#",
            "down/film.mkv.crdownload",
            "down/film.mkv.partial",
            "down/film.PART",
            "Photos/.DS_Store",
            "moved/.itsanas-folder",
            // The account's own files: an archive unpacked in the drive would
            // speak for it.
            ".itsanas/account/shared/x",
            ".ITSANAS/trash/x",
            "Photos/Thumbs.db",
            "Photos/desktop.ini",
        ] {
            assert!(
                !may_keep(scratch),
                "{scratch} would reach every machine, and vanish again a moment later"
            );
        }
        for real in [
            "docs/report.docx",
            "tmp/notes.txt",
            "a.tmp.txt",
            "Old.tmp/a",
        ] {
            assert!(may_keep(real), "{real} would silently never be kept");
        }
        // A folder moved in under such a name holds real files.
        let account = Account::default();
        for moved_in in ["a folder.tmp", "a file.tmp"] {
            apply(&written(moved_in), &[], &account).unwrap();
        }
        assert_eq!(account.log.borrow().as_slice(), ["keep a folder.tmp"]);
    }

    /// Sabotage: read at once, or do not move a rewritten file to the back.
    #[test]
    fn red_team_a_file_still_being_written_is_not_read() {
        let mut settling = Settling::default();
        settling.push(written("a"), 100);
        assert_eq!(
            settling.due(100),
            Vec::new(),
            "a file read the moment it changed: half of it reaches every machine"
        );
        settling.push(written("a"), 100 + SETTLE_SECS);
        assert_eq!(
            settling.due(100 + SETTLE_SECS),
            Vec::new(),
            "a file written again was read before it went quiet"
        );
        assert_eq!(settling.due(100 + 2 * SETTLE_SECS), vec![written("a")]);
        assert_eq!(settling.due(1000), Vec::new(), "the same change came twice");
    }

    /// A write then a rename must reach the account in that order. Sabotage:
    /// take everything old enough, wherever it is in the line.
    #[test]
    fn red_team_a_change_never_overtakes_the_one_before_it() {
        let mut settling = Settling::default();
        settling.push(written("a"), 100);
        let rename = Change::Renamed {
            from: "b".to_owned(),
            to: "c".to_owned(),
        };
        settling.push(rename.clone(), 100);
        settling.push(written("d"), 105);
        assert_eq!(settling.due(102), vec![written("a"), rename]);
        assert_eq!(settling.due(106), Vec::new());

        // The clock stepped back: the second is old enough and the first is not.
        settling.due(1000);
        settling.push(written("first"), 2000);
        settling.push(written("second"), 1000);
        assert_eq!(
            settling.due(1500),
            Vec::new(),
            "a later change was applied ahead of an earlier one: the account ends on the \
             wrong bytes"
        );
    }

    /// A deletion that follows a write: the write is gone, or a read of a file
    /// no longer there is retried for nothing. Sabotage: keep the write.
    #[test]
    fn a_deleted_file_needs_no_read() {
        let mut settling = Settling::default();
        settling.push(written("a"), 100);
        settling.push(Change::Deleted("a".to_owned()), 100);
        assert_eq!(settling.due(200), vec![Change::Deleted("a".to_owned())]);
    }

    /// Sabotage: forget earlier deletions, or never refuse.
    #[test]
    fn red_team_a_wave_of_deletions_is_refused_however_slowly_it_comes() {
        let mut deletions = Deletions::default();
        assert!(
            deletions.allow(1, 100, 1000),
            "one file could not be deleted"
        );
        let mut deletions = Deletions::default();
        assert!(
            !deletions.allow(60, 100, 1000),
            "most of the account deleted at once, on every machine: a program does that"
        );
        let mut deletions = Deletions::default();
        let mut known = 20;
        let mut refused = false;
        for second in 0..20 {
            if deletions.allow(1, known, 1000 + second) {
                known -= 1;
            } else {
                refused = true;
                break;
            }
        }
        assert!(
            refused,
            "the same wave one file at a time deleted the account: a limit per batch \
             stops nothing"
        );
        assert!(
            // Few files left, so the count alone would read as a wave.
            deletions.allow(0, 1, 1000 + 20),
            "during a refused wave a saved file was refused too: it never reaches the account"
        );
        assert!(
            deletions.allow(1, known, 1000 + 2 * 3600),
            "a refused wave blocks deletions for ever: nothing the person does clears it"
        );
    }

    /// Sabotage: retry everything.
    #[test]
    fn red_team_a_deletion_that_cannot_happen_is_said_once_and_not_retried() {
        assert!(
            !super::worth_retrying(&io::Error::from(io::ErrorKind::Unsupported)),
            "a deletion the store cannot do was tried again, five times for nothing"
        );
        assert!(
            super::worth_retrying(&io::Error::from(io::ErrorKind::PermissionDenied)),
            "a file an editor still held open was given up on at once: the save never arrives"
        );
    }

    /// Sabotage: remove the old name whatever the rename answered.
    #[test]
    fn red_team_a_rename_that_is_refused_deletes_nothing() {
        let account = Account {
            refuse_renames: true,
            ..Account::default()
        };
        let change = Change::Renamed {
            from: "a.txt".to_owned(),
            to: "b.txt".to_owned(),
        };
        assert!(apply(&change, &known(&["a.txt"]), &account).is_err());
        assert_eq!(
            account.log.borrow().len(),
            0,
            "a file whose rename was refused is gone from the account"
        );
    }

    /// How Office saves: new bytes in a scratch file, the old one renamed away,
    /// the scratch file renamed to the real name. Sabotage: drop the disk read.
    #[test]
    fn red_team_a_save_by_renaming_a_scratch_file_keeps_the_new_bytes() {
        let account = Account::default();
        let change = Change::Renamed {
            from: "~WRD0001.tmp".to_owned(),
            to: "report.docx".to_owned(),
        };
        apply(&change, &known(&["report.docx"]), &account).unwrap();
        assert_eq!(
            account.log.borrow().as_slice(),
            ["keep report.docx"],
            "a document saved from Word never reaches the account"
        );
    }

    /// Word renames the old document to a scratch name before it puts the new
    /// one in place; a program could rename every file to `.tmp`. Neither is a
    /// deletion: renames are exempt from the wave guard. Sabotage: remove the
    /// file whatever its new name.
    #[test]
    fn red_team_a_rename_to_a_scratch_name_deletes_nothing() {
        let account = Account::default();
        let away = Change::Renamed {
            from: "report.docx".to_owned(),
            to: "~WRL0002.tmp".to_owned(),
        };
        apply(&away, &known(&["report.docx"]), &account).unwrap();
        assert!(
            account.log.borrow().is_empty(),
            "renaming a document to a scratch name sent it to the trash: {:?}",
            account.log.borrow()
        );
        let back = Change::Renamed {
            from: "~WRL0001.tmp".to_owned(),
            to: "report.docx".to_owned(),
        };
        apply(&back, &known(&["report.docx"]), &account).unwrap();
        assert_eq!(account.log.borrow().as_slice(), ["keep report.docx"]);
    }

    /// A junction or symlink moved into the drive (`mklink /J home C:\Users\me`
    /// needs no administrator) is reported as a written path. Sabotage: decide
    /// on followed metadata, as `Path::is_dir` does.
    #[test]
    fn red_team_a_link_moved_into_the_drive_is_not_followed() {
        let base = std::env::temp_dir().join(format!("itsanas-drive-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, private) = (base.join("root"), base.join("private"));
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join("secret.txt"), b"key").unwrap();
        std::fs::write(root.join("docs/a.txt"), b"a").unwrap();
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("link"))
            .arg(&private)
            .output()
            .is_ok_and(|out| out.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&private, root.join("link")).is_ok();
        assert!(made, "the fixture could not make a link");

        let (followed, _) = files_to_keep(&root, "link");
        let (docs, unread) = files_to_keep(&root, "docs");
        let _ = std::fs::remove_dir_all(&base);
        assert!(
            followed.is_empty(),
            "a link moved into the drive uploaded what it points at: {followed:?}"
        );
        assert_eq!(docs, ["docs/a.txt"], "a real folder must still be kept");
        assert!(unread.is_empty(), "{unread:?}");
    }

    /// All in one call each, a scratch file left where it is. Sabotage: one
    /// call per file, as it was: a segment each.
    #[test]
    fn a_folder_renamed_or_deleted_takes_its_files_and_no_neighbours() {
        let files = known(&["a/1", "a/sub/2", "a/x.tmp", "ab/3"]);
        let account = Account::default();
        let rename = Change::Renamed {
            from: "a".to_owned(),
            to: "z".to_owned(),
        };
        apply(&rename, &files, &account).unwrap();
        assert_eq!(
            account.log.borrow().as_slice(),
            ["rename a/1>z/1 a/sub/2>z/sub/2"]
        );
        let delete = Change::Deleted("a".to_owned());
        assert_eq!(deleted_by(&delete, &files), 3, "`ab/3` is not under `a`");
        account.log.borrow_mut().clear();
        apply(&delete, &files, &account).unwrap();
        assert_eq!(
            account.log.borrow().as_slice(),
            ["remove a/1 a/sub/2 a/x.tmp"]
        );
    }

    /// Third audit, 2026-12-27: Windows has one `Photos` where the account has
    /// two, and may say `NOTES.TXT` of `notes.txt`: read as it is spelled, a
    /// save made a second file and a rename left half of the folder. Of two
    /// files it takes for one, the other is never touched. Sabotage: compare
    /// the names as they are spelled in `meant`, or `placed`.
    #[test]
    fn red_team_what_windows_calls_otherwise_is_still_the_accounts_file() {
        let files = known(&["Photos/a", "photos/b", "IMG.jpg", "img.jpg", "notes.txt"]);
        let done = |change: &Change| {
            let account = Account::default();
            apply(change, &files, &account).unwrap();
            account.log.into_inner()
        };
        let renamed = |from: &str, to: &str| Change::Renamed {
            from: from.to_owned(),
            to: to.to_owned(),
        };
        let deleted = |path: &str| Change::Deleted(path.to_owned());
        assert_eq!(done(&deleted("Photos")), ["remove Photos/a photos/b"]);
        assert_eq!(done(&deleted("IMG.jpg")), ["remove IMG.jpg"]);
        assert_eq!(done(&deleted("img.jpg")), ["remove img.jpg"]);
        assert_eq!(done(&deleted("NOTES.TXT")), ["remove notes.txt"]);
        let trip = "rename Photos/a>trip/a photos/b>trip/b";
        assert_eq!(done(&renamed("Photos", "trip")), [trip]);
        // One of the two is not shown here: it is not put over the other.
        let twins = known(&["Photos/a", "photos/A"]);
        let account = Account::default();
        apply(&renamed("Photos", "trip"), &twins, &account).unwrap();
        assert_eq!(account.log.into_inner(), ["rename Photos/a>trip/a"]);
        assert_eq!(
            done(&renamed("NOTES.TXT", "Notes.txt")),
            ["rename notes.txt>Notes.txt"],
            "a name changed by case alone"
        );
        assert_eq!(
            done(&renamed("IMG.jpg", "NOTES.txt")),
            ["rename IMG.jpg>notes.txt"],
            "the file it replaced is a second one"
        );
        assert_eq!(
            done(&renamed("notes.txt", "PHOTOS/n")),
            ["rename notes.txt>Photos/n"]
        );
    }
}
