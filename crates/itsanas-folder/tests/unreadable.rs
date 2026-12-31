//! What this machine cannot look into is not gone.

use std::path::Path;

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_folder::{Folder, ReconcileReport};
use itsanas_store::{ChunkerConfig, Store};

struct Node {
    dir: tempfile::TempDir,
    store: Store,
    folder: Folder,
}

fn node() -> Node {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
        ChunkerConfig::default(),
    )
    .expect("store");
    let folder = Folder::open(dir.path().join("folder")).expect("folder");
    Node { dir, store, folder }
}

impl Node {
    fn write(&self, path: &str, content: &str) {
        let real = self.folder.root().join(path);
        std::fs::create_dir_all(real.parent().expect("parent")).expect("folder");
        std::fs::write(real, content).expect("write");
    }

    fn pass(&self) -> ReconcileReport {
        self.folder.reconcile(&self.store, false).expect("pass")
    }

    fn holds(&self, path: &str) -> bool {
        self.store.stat(path).expect("stat").is_some()
            && !itsanas_store::deletion::shared_known_here(&self.store)
                .expect("trash")
                .contains_key(path)
    }
}

/// A directory nobody may list, until this is dropped.
struct Closed(std::path::PathBuf);

impl Closed {
    fn new(directory: &Path) -> Self {
        Self::set(directory, true);
        assert!(std::fs::read_dir(directory).is_err(), "still readable");
        Self(directory.to_owned())
    }

    #[cfg(unix)]
    fn set(directory: &Path, closed: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if closed { 0o000 } else { 0o700 };
        std::fs::set_permissions(directory, std::fs::Permissions::from_mode(mode)).expect("mode");
    }

    /// Everyone, by the number that is the same in every language.
    #[cfg(windows)]
    fn set(directory: &Path, closed: bool) {
        let rule: &[&str] = if closed {
            &["/deny", "*S-1-1-0:(RD)"]
        } else {
            &["/remove:d", "*S-1-1-0"]
        };
        let done = std::process::Command::new("icacls")
            .arg(directory)
            .args(rule)
            .output()
            .expect("icacls");
        assert!(done.status.success(), "{done:?}");
    }
}

impl Drop for Closed {
    fn drop(&mut self) {
        Self::set(&self.0, false);
    }
}

/// Third audit, 2026-12-27: one directory the daemon may not list, such as the
/// `lost+found` of a disk, stopped the whole folder, on every pass. The rest
/// syncs, the directory is named, and nothing under it is read as deleted, held
/// as a wave of deletions, or written to. Sabotage: `scan` keeps no word of a
/// directory it could not read.
#[test]
fn red_team_a_directory_that_cannot_be_read_stops_nothing_and_deletes_nothing() {
    let node = node();
    node.write("ok/a.txt", "a");
    for at in 0..20 {
        node.write(&format!("closed/deep/{at}.txt"), "b");
    }
    node.write("closed/b.txt", "b");
    node.pass();

    let closed = Closed::new(&node.folder.root().join("closed"));
    node.write("ok/a.txt", "a, edited");
    node.store.write_file("closed/new.txt", b"new").unwrap();
    for deep in [false, true] {
        let report = node
            .folder
            .reconcile(&node.store, deep)
            .expect("one directory stopped the whole folder");
        assert_eq!(report.held_deletions, 0, "{report:?}");
        assert!(report.removed_from_store.is_empty(), "{report:?}");
        let named: Vec<&str> = report
            .failed
            .iter()
            .map(|(path, _)| path.as_str())
            .collect();
        assert_eq!(named, ["closed"], "{report:?}");
    }
    assert_eq!(
        node.store.read_file("ok/a.txt").unwrap().as_deref(),
        Some(&b"a, edited"[..])
    );
    assert!(node.holds("closed/b.txt") && node.holds("closed/deep/7.txt"));

    drop(closed);
    let report = node.pass();
    assert_eq!(report.exported, ["closed/new.txt"]);
    assert!(report.failed.is_empty(), "{report:?}");
}

/// A folder moved to another disk and a link left in its place: the link is not
/// followed, and its files are neither gone when that disk is away, nor written
/// through it, outside the folder, when another machine adds one. Sabotage:
/// links left out of what a scan says it did not look into.
#[test]
fn red_team_a_link_in_place_of_a_folder_deletes_nothing_and_leads_nowhere() {
    let node = node();
    node.write("photos/a.jpg", "a");
    node.write("b.txt", "b");
    node.pass();
    let (there, here) = (
        node.dir.path().join("other"),
        node.folder.root().join("photos"),
    );
    std::fs::rename(&here, &there).expect("move");
    link(&there, &here);

    node.store.write_file("photos/new.jpg", b"new").unwrap();
    node.pass();
    assert!(
        !there.join("new.jpg").exists(),
        "written outside the folder"
    );

    std::fs::rename(&there, node.dir.path().join("unplugged")).expect("unplug");
    let report = node.pass();
    assert!(
        node.holds("photos/a.jpg"),
        "a disk away read as a delete: {report:?}"
    );
    assert_eq!(report.failed.len(), 1, "{report:?}");
}

#[cfg(unix)]
fn link(to: &Path, at: &Path) {
    std::os::unix::fs::symlink(to, at).expect("link");
}

#[cfg(windows)]
fn link(to: &Path, at: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(at)
        .arg(to)
        .output()
        .expect("mklink");
    assert!(made.status.success(), "{made:?}");
}

/// A folder replaced by a file of its name, then the other way round, each time
/// the old ones go and the new ones come: off Windows, a file under what is now
/// a file is "not a directory" rather than "not found", and stayed in the
/// account for good. Sabotage: only "not found" is an absence.
#[test]
fn red_team_a_folder_replaced_by_a_file_and_back_is_followed() {
    let node = node();
    let root = node.folder.root();
    node.write("a/b.txt", "b");
    node.write("other.txt", "o");
    node.pass();

    std::fs::remove_dir_all(root.join("a")).unwrap();
    node.write("a", "a file now");
    let report = node.pass();
    assert!(report.failed.is_empty(), "{report:?}");
    assert!(node.holds("a") && !node.holds("a/b.txt"));

    std::fs::remove_file(root.join("a")).unwrap();
    node.write("a/c.txt", "c");
    let report = node.pass();
    assert!(report.failed.is_empty(), "{report:?}");
    assert!(node.holds("a/c.txt") && !node.holds("a"));
}

/// A folder this disk spells otherwise, closed for one pass: what was noted of
/// its spelling was forgotten, and once readable its file was renamed in the
/// account though nobody did. Sabotage: forget what was not looked at.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn red_team_a_spelling_is_not_forgotten_while_its_folder_cannot_be_read() {
    let node = node();
    for path in ["Photos/a.jpg", "photos/b.jpg"] {
        node.store.write_file(path, path.as_bytes()).unwrap();
    }
    node.pass();
    let closed = Closed::new(&node.folder.root().join("Photos"));
    node.pass();
    drop(closed);
    node.pass();
    let kept = node.store.list().unwrap();
    assert_eq!(kept, ["Photos/a.jpg", "photos/b.jpg"]);
}

/// THE LOSS: an edit of the same size within the same second, which a pass
/// that does not read every file misses, with a change of another machine arriving before
/// the deep pass: it was written over, or deleted with the file, and nobody had
/// it any more. Sabotage: decide on the hash of the ledger; or delete what the
/// trash names without reading it.
#[test]
fn red_team_an_edit_the_fast_path_misses_is_not_written_over_nor_deleted() {
    let hidden_edit = |node: &Node| {
        let path = node.folder.root().join("a.txt");
        node.write("a.txt", "aaaa");
        node.pass();
        let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, b"mine").unwrap();
        let file = std::fs::OpenOptions::new().write(true).open(&path);
        file.unwrap().set_modified(stamp).unwrap();
        path
    };
    // Changed elsewhere.
    let changed = node();
    let path = hidden_edit(&changed);
    changed.store.write_file("a.txt", b"theirs").unwrap();
    let report = changed.folder.reconcile(&changed.store, false).unwrap();
    let (_, copy) = &report.kept_both[0];
    let copy = changed.folder.root().join(copy);
    assert_eq!(std::fs::read(copy).unwrap(), b"mine");
    assert_eq!(std::fs::read(path).unwrap(), b"theirs");
    // Deleted elsewhere: an edit wins over a delete.
    let deleted = node();
    let path = hidden_edit(&deleted);
    deleted.store.remove_file("a.txt").unwrap();
    deleted.folder.reconcile(&deleted.store, false).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"mine");
    // Put in this machine's trash, by a command.
    let trashed = node();
    let path = hidden_edit(&trashed);
    itsanas_store::trash::put(&trashed.store, "a.txt", itsanas_store::now_unix(), 30).unwrap();
    trashed.folder.reconcile(&trashed.store, false).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"mine");
}
