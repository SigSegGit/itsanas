//! Names that differ by case alone, on a disk that takes them for one.

#![cfg(any(windows, target_os = "macos"))]

use std::path::Path;

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_folder::{Folder, ReconcileReport};
use itsanas_store::{ChunkerConfig, Store};

struct Node {
    _dir: tempfile::TempDir,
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
    Node {
        _dir: dir,
        store,
        folder,
    }
}

impl Node {
    fn write(&self, path: &str, content: &str) {
        let real = self.folder.root().join(path);
        std::fs::create_dir_all(real.parent().expect("parent")).expect("folder");
        std::fs::write(real, content).expect("write");
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.folder.root().join(path)).ok()
    }

    fn rename(&self, from: &str, to: &str) {
        let root = self.folder.root();
        std::fs::rename(root.join(from), root.join(to)).expect("rename");
    }

    fn pass(&self) -> ReconcileReport {
        self.folder.reconcile(&self.store, false).expect("pass")
    }

    /// As a sync round leaves it.
    fn elsewhere(&self, path: &str, content: &str) {
        self.store
            .write_file(path, content.as_bytes())
            .expect("write");
    }

    /// Every file of the account with its content, by name.
    fn account(&self) -> Vec<(String, String)> {
        let of = |path: &String| self.store.read_file(path).expect("read").expect("here");
        let mut all: Vec<(String, String)> = self
            .store
            .list()
            .expect("list")
            .iter()
            .filter(|path| !itsanas_store::deletion::is_reserved(path))
            .map(|path| (path.clone(), String::from_utf8(of(path)).expect("text")))
            .collect();
        all.sort();
        all
    }
}

fn files(all: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = all
        .iter()
        .map(|(path, content)| ((*path).to_owned(), (*content).to_owned()))
        .collect();
    all.sort();
    all
}

/// The names in the directory `of`, as the disk spells them.
fn spelled(of: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(of)
        .expect("read")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("name")
        })
        .filter(|name| !name.starts_with(".itsanas"))
        .collect();
    names.sort();
    names
}

/// Third audit, 2026-12-27: `photos` renamed `Photos` on Windows put every file
/// of it in the account a second time, for every machine and for good. It is a
/// rename: one path each, its date kept, a save made at the same time taken
/// in, and hundreds of files gone from their old names are no accident to hold.
/// Sabotage: `one_spelling` finds no file renamed.
#[test]
fn red_team_a_name_changed_by_case_alone_doubles_nothing() {
    let node = node();
    node.write("img.jpg", "leaf");
    node.write("photos/x.jpg", "x");
    node.write("photos/2026/y.jpg", "y");
    for at in 0..300 {
        node.write(&format!("trip/{at}.txt"), &format!("trip {at}"));
    }
    node.pass();
    let made = node.store.stat("photos/2026/y.jpg").unwrap().unwrap();

    node.rename("img.jpg", "IMG.jpg");
    node.rename("photos", "Photos");
    node.write("Photos/x.jpg", "x, saved again");
    node.rename("trip", "Trip");
    let report = node.pass();

    let mut wanted = vec![
        ("IMG.jpg".to_owned(), "leaf".to_owned()),
        ("Photos/x.jpg".to_owned(), "x, saved again".to_owned()),
        ("Photos/2026/y.jpg".to_owned(), "y".to_owned()),
    ];
    wanted.extend((0..300).map(|at| (format!("Trip/{at}.txt"), format!("trip {at}"))));
    wanted.sort();
    assert_eq!(node.account(), wanted);
    assert_eq!(report.held_deletions + report.held_changes, 0);
    assert_eq!(report.renamed_here.len(), 303);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let moved = node.store.stat("Photos/2026/y.jpg").unwrap().unwrap();
    assert_eq!(moved.modified_unix, made.modified_unix, "its date changed");

    let report = node.pass();
    assert!(!report.changed_anything(), "{}", report.summary());
    assert_eq!(node.account(), wanted);
}

/// Third audit, 2026-12-27: `Photos/a.jpg` and `photos/b.jpg` from a machine
/// that keeps the two folders apart are in one here, which spells one of them
/// otherwise: read as a new name, `b.jpg` was doubled for the whole account.
/// What is done to it here is done to it under its own name. Sabotage: the
/// spelling of what is written out is not noted.
#[test]
fn red_team_a_folder_spelled_two_ways_elsewhere_doubles_nothing() {
    let node = node();
    node.elsewhere("Photos/a.jpg", "a");
    node.elsewhere("photos/b.jpg", "b");
    node.elsewhere("photos/c.jpg", "c");
    for _ in 0..3 {
        node.pass();
        let as_it_was = [
            ("Photos/a.jpg", "a"),
            ("photos/b.jpg", "b"),
            ("photos/c.jpg", "c"),
        ];
        assert_eq!(node.account(), files(&as_it_was));
    }
    assert_eq!(spelled(&node.folder.root().join("photos")).len(), 3);

    node.write("Photos/b.jpg", "b, edited here");
    std::fs::remove_file(node.folder.root().join("Photos/c.jpg")).unwrap();
    let report = Folder::open(node.folder.root())
        .expect("open")
        .reconcile(&node.store, false)
        .expect("pass");
    assert_eq!(report.imported, ["photos/b.jpg"]);
    assert_eq!(report.removed_from_store, ["photos/c.jpg"]);
}

/// A folder renamed by case on another machine is so here, its files never
/// leaving this disk, even with a file in it that is not synced: kept under the
/// old name for that, it read as renamed here, and two machines would have
/// named it back and forth for ever. Sabotage: the disk's folder is not renamed.
#[test]
fn red_team_a_name_changed_by_case_elsewhere_is_not_changed_back() {
    let node = node();
    node.write("photos/x.jpg", "x");
    node.write("photos/Thumbs.db", "not synced");
    node.write("notes.txt", "n");
    node.pass();

    node.elsewhere("Photos/x.jpg", "x");
    node.elsewhere("NOTES.txt", "n");
    for old in ["photos/x.jpg", "notes.txt"] {
        node.store.remove_file(old).expect("remove");
    }
    for _ in 0..3 {
        node.pass();
        assert_eq!(
            node.account(),
            files(&[("Photos/x.jpg", "x"), ("NOTES.txt", "n")])
        );
        assert_eq!(node.read("photos/x.jpg").as_deref(), Some("x"));
        assert_eq!(spelled(node.folder.root()), ["NOTES.txt", "Photos"]);
    }
}

/// Two files another machine keeps under `IMG.jpg` and `img.jpg` are two, and
/// this disk has one: naming it as the other, or making a new one under the
/// name of one not here, costs neither. Sabotage: take any other spelling for
/// the same file, whatever it holds.
#[test]
fn red_team_two_files_that_differ_by_case_alone_are_not_made_one() {
    let node = node();
    node.elsewhere("IMG.jpg", "large");
    node.elsewhere("img.jpg", "small");
    node.pass();
    node.rename("IMG.jpg", "img.jpg");
    for _ in 0..3 {
        node.pass();
        assert_eq!(
            node.account(),
            files(&[("IMG.jpg", "large"), ("img.jpg", "small")])
        );
        assert_eq!(node.read("img.jpg").as_deref(), Some("large"));
    }

    node.write("Report.txt", "written here");
    node.elsewhere("report.txt", "written there");
    for _ in 0..3 {
        node.pass();
    }
    let all = [
        ("IMG.jpg", "large"),
        ("Report.txt", "written here"),
        ("img.jpg", "small"),
        ("report.txt", "written there"),
    ];
    assert_eq!(node.account(), files(&all));
}

/// A machine joins with a folder it already has, spelled otherwise: the same
/// files, not a second time. Sabotage: import what the account has under
/// another case.
#[test]
fn red_team_a_folder_brought_in_another_case_is_the_accounts() {
    let node = node();
    node.write("Photos/a.jpg", "a");
    node.elsewhere("photos/a.jpg", "a");
    for _ in 0..3 {
        node.pass();
        assert_eq!(node.account(), files(&[("photos/a.jpg", "a")]));
    }
}

/// Deleted on another machine and renamed by case here before that was heard:
/// deleted, under both names. Sabotage: rename in the account what it no longer has.
#[test]
fn red_team_a_file_deleted_elsewhere_does_not_come_back_by_its_case() {
    let node = node();
    node.write("a.txt", "a");
    node.write("b.txt", "b");
    node.pass();
    node.store.remove_file("a.txt").expect("remove");
    node.rename("a.txt", "A.txt");
    let report = node.pass();
    assert_eq!(report.deleted_from_disk, ["a.txt"]);
    node.pass();
    assert_eq!(node.account(), files(&[("b.txt", "b")]));
    assert_eq!(node.read("a.txt"), None);
}
