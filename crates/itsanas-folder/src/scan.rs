//! Reading the folder, and mapping between disk paths and logical paths.
//!
//! # Two rules that are not negotiable
//!
//! **A logical path may never resolve outside the folder.** These strings
//! arrive in a peer's operation log, which means they are attacker-controlled
//! the moment the sync engine materialises anything. `itsanas_store::path`
//! already rejects traversal, absolute paths, backslashes, drive letters and
//! Windows device names; this module checks the *result* as well, because a
//! defence that is only applied once is a defence that stops working the day
//! somebody adds a second caller.
//!
//! **Symlinks are skipped, never followed.** Following one would let a symlink
//! inside the folder pointing at `~/.ssh` quietly upload a private key to the
//! network — the user would see a harmless-looking link in their synced folder
//! and never suspect it. Materialising a symlink on the other side is equally
//! unhelpful, since the target almost certainly does not exist there.

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

use crate::error::{FolderError, Result};

/// Directory used for staging atomic writes.
///
/// Lives inside the folder so a rename into place stays on one filesystem —
/// a rename across devices is not atomic and would reintroduce torn files.
pub const STAGING_DIR: &str = ".itsanas-tmp";

/// Names that are never synced.
///
/// Operating-system and editor debris. Syncing these achieves nothing and
/// causes constant spurious conflicts: every machine writes its own
/// `.DS_Store` or `Thumbs.db`, so they would fight forever. In lower case, as
/// the two lists below: [`is_ignored`] compares without case.
const IGNORED_NAMES: [&str; 4] = [".ds_store", "thumbs.db", "desktop.ini", "ehthumbs.db"];

/// Prefixes that mark a file as an in-progress save by some other program.
const IGNORED_PREFIXES: [&str; 2] = ["~$", ".~lock"];

/// Suffixes that mark a file as transient. No folder is in progress: one named
/// `Old.tmp` holds files somebody keeps.
const IGNORED_SUFFIXES: [&str; 4] = [".tmp", ".crdownload", ".part", ".partial"];

/// Folders a system keeps at the root of a disk, most of them closed to any
/// other account, in lower case; and what the bin of a Linux desktop starts with.
const SYSTEM_FOLDERS: [&str; 8] = [
    "lost+found",
    "system volume information",
    "$recycle.bin",
    ".trashes",
    ".spotlight-v100",
    ".fseventsd",
    ".temporaryitems",
    ".documentrevisions-v100",
];
const DESKTOP_BIN: &str = ".trash-";

/// What the filesystem says about one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskFile {
    pub size: u64,
    pub modified_unix: u64,
}

/// Whether the file at `path` stays out of the account, for its own name or
/// that of a folder it is in: the one rule, for the synced folder and for the
/// drive.
#[must_use]
pub fn is_ignored(path: &str) -> bool {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let top = folders.split('/').next().unwrap_or_default();
    if folders.split('/').any(is_never_synced) || is_never_synced(name) || is_the_systems(top) {
        return true;
    }
    let name = name.to_ascii_lowercase();
    IGNORED_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || IGNORED_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

/// Whether a folder of this name, at the top of the synced one, is the system's.
fn is_the_systems(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SYSTEM_FOLDERS.contains(&name.as_str()) || name.starts_with(DESKTOP_BIN)
}

/// Whether nothing of this name is synced, a file or a folder.
fn is_never_synced(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    // The marker is this system's own bookkeeping. Syncing it would send one
    // machine's device id to every other machine, where it would then name the
    // wrong device and make every folder look foreign.
    name == MARKER || name == STAGING_DIR || IGNORED_NAMES.contains(&name.as_str())
}

/// The file that says "this directory really is the synced folder".
///
/// Holds the device id of the node that owns it. It exists to answer one
/// question that the filesystem cannot: **is this directory empty because the
/// files are gone, or because the disk is not there?** An unmounted disk leaves
/// its mount point behind as an empty directory, and every file in the ledger
/// then looks deleted -- which replicates, to every machine of the account,
/// as a deletion of everything.
///
/// A marker on the disk that vanished goes with it. A marker that is present
/// and names another device says this directory belongs to a different node,
/// which is the other way somebody loses a folder: pointing two nodes at one
/// directory.
pub const MARKER: &str = ".itsanas-folder";

/// Characters no Windows file name holds. The colon is worse than refused:
/// NTFS reads `a:b` as the stream `b` of a file `a`, so a file named
/// `12:30 notes.txt` on Linux or a Mac would have been written, unseen, into
/// a hidden stream of a file `12`, and the person would have looked for it
/// in vain. The others make the write fail on every round.
const NOT_ON_WINDOWS: [char; 7] = [':', '*', '?', '"', '<', '>', '|'];

/// Whether `logical` can be a file's name here: on Windows, none of
/// `: * ? " < > |`. Every other system takes them.
#[must_use]
pub fn fits(logical: &str, windows: bool) -> bool {
    !windows || !logical.contains(NOT_ON_WINDOWS)
}

/// Turn a logical path into a real one, refusing anything that escapes, or
/// that this system cannot name ([`fits`]): that file stays in the account,
/// and the rest of the folder goes on.
pub fn to_filesystem(root: &Path, logical: &str) -> Result<PathBuf> {
    // First line of defence: the logical path's own grammar.
    itsanas_store::path::validate(logical)
        .map_err(|_| FolderError::Escapes(PathBuf::from(logical)))?;
    if !fits(logical, cfg!(windows)) {
        return Err(FolderError::NotOnThisSystem(logical.to_owned()));
    }

    let joined = root.join(logical);

    // Second line: whatever the join actually produced. `validate` already
    // rejects `..`, but this catches anything a future change to either side
    // lets through, and costs nothing.
    if joined
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(FolderError::Escapes(joined));
    }
    if !joined.starts_with(root) {
        return Err(FolderError::Escapes(joined));
    }

    Ok(joined)
}

/// Turn a real path under `root` into a logical path.
///
/// Returns `None` for anything that should not be synced: files outside the
/// root, ignored names, the staging directory, and any path whose components
/// are not valid UTF-8.
#[must_use]
pub fn to_logical(root: &Path, file: &Path) -> Option<String> {
    let relative = file.strip_prefix(root).ok()?;

    let mut parts = Vec::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            // Anything that is not a plain name — a prefix, a root, a `..` —
            // means this path does not describe a file inside the folder.
            return None;
        };

        parts.push(part.to_str()?);
    }

    let logical = parts.join("/");
    if logical.is_empty() || is_ignored(&logical) {
        return None;
    }

    // The store will reject it anyway; refusing here means a file with an
    // impossible name is skipped quietly rather than failing the whole scan.
    itsanas_store::path::validate(&logical).ok()?;
    Some(logical)
}

/// Walk `root` and report every syncable file.
///
/// Symlinks are skipped — see the module documentation for why that is a
/// security property rather than a limitation.
///
/// # Errors
///
/// When any directory cannot be read: this answer cannot say it is not whole.
pub fn scan(root: &Path) -> Result<BTreeMap<String, DiskFile>> {
    let mut scanned = scan_with_refused(root)?;
    match scanned.unread.pop() {
        Some((_, error)) => Err(error),
        None => Ok(scanned.found),
    }
}

/// What a scan found, and what it did not look at.
#[derive(Debug, Default)]
pub struct Scanned {
    pub found: BTreeMap<String, DiskFile>,
    /// The files whose names no machine of the account could hold, each with
    /// why: `(path, reason)`.
    pub refused: Vec<(String, String)>,
    /// What could not be read under the root, a directory most often.
    pub unread: Vec<(String, FolderError)>,
    /// The links, which are not followed.
    pub links: Vec<String>,
}

impl Scanned {
    /// What this scan says nothing of; `folds` when the disk takes two names
    /// that differ by case alone for one.
    pub(crate) fn unseen(self, folds: bool) -> Unseen {
        let mut roots: BTreeMap<String, Option<(String, String)>> = BTreeMap::new();
        let key = |path: &str| {
            if folds {
                path.to_lowercase()
            } else {
                path.to_owned()
            }
        };
        for path in self.links {
            let why = "is a link, which is not followed: the files the account has there are left as they are";
            roots.insert(key(&path), Some((path, why.to_owned())));
        }
        let mut said = Vec::new();
        for (path, error) in self.unread {
            let why = format!(
                "could not be looked into, so nothing in it is synced, or taken for deleted ({error})"
            );
            roots.insert(key(&path), None);
            said.push((path, why));
        }
        Unseen { roots, folds, said }
    }
}

/// What a pass leaves alone, not having looked at it: an absence there says
/// nothing.
#[derive(Debug)]
pub(crate) struct Unseen {
    /// Each with what is said of it once it hides a file, when it is not already.
    roots: BTreeMap<String, Option<(String, String)>>,
    folds: bool,
    said: Vec<(String, String)>,
}

impl Unseen {
    /// Whether `path` is one of them or under one.
    pub(crate) fn hides(&mut self, path: &str) -> bool {
        if self.roots.is_empty() {
            return false;
        }
        let folded = self.folds.then(|| path.to_lowercase());
        let path = folded.as_deref().unwrap_or(path);
        let ends = path.match_indices('/').map(|(at, _)| at);
        for end in ends.chain([path.len()]) {
            if let Some(why) = self.roots.get_mut(&path[..end]) {
                self.said.extend(why.take());
                return true;
            }
        }
        false
    }

    /// What to say of them: what could not be read, and the links in place of
    /// files of the account.
    pub(crate) fn said(self) -> Vec<(String, String)> {
        self.said
    }
}

/// [`scan`], also naming the files it leaves out for their names alone, and what
/// it could not read.
///
/// `notes.` and `CON.txt` written on Linux were left out of the account with
/// nothing said, on the fleet's Pi on 2026-12-01 (test N, whose pass asks that
/// a refusal be said, naming the file). Ignored names (`Thumbs.db`, `~$`
/// files) are not refusals: nobody meant them to sync.
///
/// # Errors
///
/// When `root` itself is not there or cannot be read.
pub fn scan_with_refused(root: &Path) -> Result<Scanned> {
    if !root.is_dir() {
        return Err(FolderError::NoFolder(root.to_owned()));
    }

    let mut scanned = Scanned::default();
    walk(root, root, &mut scanned)?;
    Ok(scanned)
}

/// Why `file` under `root` cannot be in the account, when its name is the
/// reason; `None` for a name that is ignored on purpose, or is fine.
fn refused_name(root: &Path, file: &Path) -> Option<(String, String)> {
    let relative = file.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        let Some(part) = part.to_str() else {
            let shown = relative.to_string_lossy().replace('\\', "/");
            return Some((shown, "its name is not valid UTF-8".to_owned()));
        };
        parts.push(part);
    }
    let logical = parts.join("/");
    if is_ignored(&logical) {
        return None;
    }
    match itsanas_store::path::validate(&logical) {
        Err(itsanas_store::StoreError::InvalidPath(_, reason)) => {
            Some((logical, reason.to_owned()))
        }
        _ => None,
    }
}

/// Read `directory`. Its own error is the caller's; one of a directory in it is
/// written down, and the rest goes on.
fn walk(root: &Path, directory: &Path, scanned: &mut Scanned) -> Result<()> {
    let entries = std::fs::read_dir(directory)
        .map_err(|error| FolderError::io(directory.to_owned(), error))?;
    let shown = |path: &Path| {
        let relative = path.strip_prefix(root).unwrap_or(path);
        let shown = relative.to_string_lossy().into_owned();
        if cfg!(windows) {
            shown.replace('\\', "/")
        } else {
            shown
        }
    };

    for entry in entries {
        let entry = entry.map_err(|error| FolderError::io(directory.to_owned(), error))?;
        let path = entry.path();

        // The entry's own does not follow a link, which is the whole point:
        // `is_symlink` on followed metadata would always be false. And
        // Windows gave it with the listing, where asking by path opens every
        // file and folder of the tree at every look. What decides whether a
        // file changed is asked of the file itself (`Seen::at`).
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            // Vanished between listing and stat. A folder people use is a
            // moving target; that is not an error.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                let unread = (shown(&path), FolderError::io(path, error));
                scanned.unread.push(unread);
                continue;
            }
        };

        if metadata.is_symlink() {
            scanned.links.push(shown(&path));
            continue;
        }

        if metadata.is_dir() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == STAGING_DIR || (directory == root && is_the_systems(&name)) {
                continue;
            }
            if let Err(error) = walk(root, &path, scanned) {
                scanned.unread.push((shown(&path), error));
            }
            continue;
        }

        let Some(logical) = to_logical(root, &path) else {
            scanned.refused.extend(refused_name(root, &path));
            continue;
        };

        let modified_unix = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_secs());

        scanned.found.insert(
            logical,
            DiskFile {
                size: metadata.len(),
                modified_unix,
            },
        );
    }

    Ok(())
}

/// Mark this folder's own directories hidden, as the dot does on every other
/// system: seen in the Explorer, the trash's empty markers read as the files
/// themselves. Best effort, and only when it is not done yet.
#[cfg(windows)]
pub(crate) fn hide(root: &Path) {
    use std::os::windows::{fs::MetadataExt, process::CommandExt};
    const HIDDEN: u32 = 0x2;
    const NO_WINDOW: u32 = 0x0800_0000;
    for name in [itsanas_store::deletion::RESERVED, STAGING_DIR] {
        let dir = root.join(name);
        if std::fs::metadata(&dir).is_ok_and(|meta| meta.file_attributes() & HIDDEN == 0) {
            let _ = std::process::Command::new("attrib")
                .arg("+h")
                .arg(&dir)
                .creation_flags(NO_WINDOW)
                .stdout(std::process::Stdio::null())
                .status();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name another system allows and Windows cannot hold is refused on
    /// Windows, not written: `12:30 notes.txt` would have gone into a hidden
    /// NTFS stream of a file `12`, unseen. Elsewhere it is an ordinary file.
    /// Sabotage: make `fits` answer true.
    #[test]
    fn red_team_a_name_windows_cannot_hold_is_never_written_into_a_hidden_stream() {
        for name in [
            "12:30 notes.txt",
            "work/a:b",
            "what?.txt",
            "a|b",
            "x/\"q\".md",
        ] {
            assert!(!fits(name, true), "{name} would be written on Windows");
            assert!(fits(name, false), "{name} refused where it is a valid name");
        }
        assert!(fits("ordinary/notes.txt", true));
        if cfg!(windows) {
            let root = folder();
            assert!(matches!(
                to_filesystem(root.path(), "12:30 notes.txt"),
                Err(FolderError::NotOnThisSystem(_))
            ));
        }
    }

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    fn write(root: &Path, relative: &str, content: &[u8]) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn a_flat_folder_scans() {
        let dir = folder();
        write(dir.path(), "a.txt", b"one");
        write(dir.path(), "b.txt", b"two");

        let found = scan(dir.path()).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found["a.txt"].size, 3);
    }

    #[test]
    fn nested_directories_become_slash_separated_logical_paths() {
        // Backslashes on Windows must not leak into logical paths, or the same
        // file would have two different names on two machines.
        let dir = folder();
        write(dir.path(), "work/reports/q3.txt", b"x");

        let found = scan(dir.path()).unwrap();
        assert!(
            found.contains_key("work/reports/q3.txt"),
            "got {:?}",
            found.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn operating_system_debris_is_ignored() {
        // Every machine writes its own .DS_Store or Thumbs.db, so syncing them
        // means they fight forever and generate constant conflicts.
        let dir = folder();
        write(dir.path(), "real.txt", b"x");
        for junk in [
            ".DS_Store",
            "THUMBS.DB",
            "desktop.ini",
            "~$report.docx",
            "film.partial",
            "SAVE.TMP",
        ] {
            write(dir.path(), junk, b"junk");
        }
        write(dir.path(), "half-downloaded.crdownload", b"junk");
        write(dir.path(), "editor.tmp", b"junk");

        let found = scan(dir.path()).unwrap();
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            vec!["real.txt"],
            "junk was not filtered: {:?}",
            found.keys().collect::<Vec<_>>()
        );
    }

    /// A folder is no save in progress: its files looked saved and were on one
    /// machine only, and naming a synced folder so read as deleting it.
    /// Sabotage: hold a folder to the rules of a file.
    #[test]
    fn red_team_a_folder_named_like_a_scratch_file_is_synced() {
        let dir = folder();
        for kept in ["photos.partial/a.jpg", "Old.TMP/b/c.txt", "~$x/d.txt"] {
            write(dir.path(), kept, b"x");
        }
        write(dir.path(), "photos.partial/film.part", b"junk");
        write(dir.path(), "Thumbs.db/e.txt", b"junk");
        assert_eq!(
            scan(dir.path()).unwrap().into_keys().collect::<Vec<_>>(),
            ["Old.TMP/b/c.txt", "photos.partial/a.jpg", "~$x/d.txt"]
        );
    }

    #[test]
    fn the_staging_directory_is_never_synced() {
        // Otherwise a half-written file is uploaded, and the folder syncs its
        // own scratch space back and forth forever.
        let dir = folder();
        write(dir.path(), "real.txt", b"x");
        write(dir.path(), &format!("{STAGING_DIR}/abc.tmp"), b"partial");

        let found = scan(dir.path()).unwrap();
        assert_eq!(found.keys().collect::<Vec<_>>(), vec!["real.txt"]);
    }

    /// A synced folder at the root of a disk: what the system keeps there is
    /// nobody's to sync, a recycle bin least of all, and is not even opened,
    /// most of it being closed to a daemon. Elsewhere the names are ordinary.
    /// Sabotage: look for these names nowhere.
    #[test]
    fn red_team_what_a_system_keeps_at_the_root_of_a_disk_is_not_synced() {
        let dir = folder();
        for kept in ["lost+found", "$Recycle.Bin", ".Trash-1000", ".Trashes"] {
            write(dir.path(), &format!("{kept}/x.txt"), b"x");
            assert!(is_ignored(&format!("{kept}/x.txt")), "{kept}");
        }
        write(dir.path(), "tools/lost+found/a.txt", b"a");
        assert_eq!(
            scan(dir.path()).unwrap().into_keys().collect::<Vec<_>>(),
            ["tools/lost+found/a.txt"]
        );
    }

    #[test]
    fn an_empty_folder_scans_to_nothing_rather_than_failing() {
        let dir = folder();
        assert!(scan(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn scanning_a_folder_that_does_not_exist_says_so() {
        let dir = folder();
        assert!(matches!(
            scan(&dir.path().join("nope")),
            Err(FolderError::NoFolder(_))
        ));
    }

    #[test]
    fn a_logical_path_can_never_escape_the_folder() {
        // These arrive in a peer's operation log. If one could resolve outside
        // the folder, a peer could write anywhere on the disk.
        let dir = folder();
        let root = dir.path();

        for hostile in [
            "../outside.txt",
            "../../etc/passwd",
            "a/../../b",
            "/etc/passwd",
            "C:/Windows/System32/config/SAM",
            "..\\..\\Windows",
            "nul",
            "",
        ] {
            let result = to_filesystem(root, hostile);
            assert!(
                result.is_err(),
                "{hostile:?} resolved to {:?}, which is outside the folder",
                result.ok()
            );
        }
    }

    #[test]
    fn ordinary_logical_paths_resolve_inside_the_folder() {
        let dir = folder();
        let root = dir.path();

        for ordinary in ["a.txt", "work/reports/q3.pdf", ".bashrc", "Ünïcode.txt"] {
            let resolved = to_filesystem(root, ordinary).expect("should resolve");
            assert!(
                resolved.starts_with(root),
                "{ordinary:?} resolved outside the folder"
            );
        }
    }

    #[test]
    fn round_tripping_a_path_through_the_filesystem_and_back_is_stable() {
        let dir = folder();
        let root = dir.path();

        for logical in ["a.txt", "work/q3.pdf", "deep/nested/path/file.bin"] {
            let real = to_filesystem(root, logical).unwrap();
            assert_eq!(
                to_logical(root, &real).as_deref(),
                Some(logical),
                "the mapping is not a round trip"
            );
        }
    }

    #[test]
    fn a_path_outside_the_root_has_no_logical_name() {
        let dir = folder();
        let outside = dir.path().parent().unwrap().join("elsewhere.txt");
        assert_eq!(to_logical(dir.path(), &outside), None);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_skipped_rather_than_followed() {
        // A symlink inside the folder pointing at ~/.ssh would otherwise
        // quietly upload a private key to the network, and the user would see
        // only a harmless-looking link.
        let dir = folder();
        write(dir.path(), "real.txt", b"x");

        let secret = dir.path().parent().unwrap().join("secret-key");
        std::fs::write(&secret, b"PRIVATE KEY").unwrap();
        std::os::unix::fs::symlink(&secret, dir.path().join("innocent.txt")).unwrap();

        let found = scan(dir.path()).unwrap();
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            vec!["real.txt"],
            "a symlink was followed; it could point anywhere on the disk"
        );
    }

    /// Test N on the fleet's Pi, 2026-12-01: `notes.` and `CON.txt` stayed out
    /// of the account and nothing said so. A refused name is named, with why;
    /// a name ignored on purpose is not. Sabotage: `refused_name` answers
    /// `None` for a store refusal (the files go quiet again).
    #[test]
    fn red_team_a_name_the_account_cannot_hold_is_said_not_dropped() {
        let root = Path::new("folder");
        let said = |name: &str| refused_name(root, &root.join(name)).map(|(path, _)| path);
        assert_eq!(said("notes."), Some("notes.".to_owned()));
        assert_eq!(said("N-test/CON.txt"), Some("N-test/CON.txt".to_owned()));
        assert_eq!(said("Thumbs.db"), None, "an ignored name was reported");
        assert_eq!(
            said("~$rapport.docx"),
            None,
            "an editor's lock was reported"
        );
        assert_eq!(said("fine.txt"), None);
        let (_, why) = refused_name(root, &root.join("notes.")).unwrap();
        assert!(
            why.contains("dot"),
            "the reason does not say what is wrong: {why}"
        );

        // Through a real scan, where such a name can be on the disk.
        #[cfg(unix)]
        {
            let dir = folder();
            write(dir.path(), "notes.", b"x");
            write(dir.path(), "fine.txt", b"y");
            let scanned = scan_with_refused(dir.path()).unwrap();
            assert_eq!(scanned.found.keys().collect::<Vec<_>>(), vec!["fine.txt"]);
            assert_eq!(
                scanned
                    .refused
                    .iter()
                    .map(|(path, _)| path.as_str())
                    .collect::<Vec<_>>(),
                vec!["notes."],
                "a name the account cannot hold was dropped in silence"
            );
        }
    }

    #[test]
    fn size_and_modification_time_are_reported() {
        let dir = folder();
        write(dir.path(), "sized.txt", &vec![0u8; 1234]);

        let found = scan(dir.path()).unwrap();
        assert_eq!(found["sized.txt"].size, 1234);
        assert!(
            found["sized.txt"].modified_unix > 1_600_000_000,
            "the modification time looks wrong: {}",
            found["sized.txt"].modified_unix
        );
    }
}
