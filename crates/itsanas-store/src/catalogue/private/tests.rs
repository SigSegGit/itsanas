use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

use super::*;
use crate::catalogue::activity::activity;
use crate::catalogue::rewind::changed_since;
use crate::{bring_back_version, now_unix, versions};

fn machine() -> (tempfile::TempDir, Store, Vault) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xE4; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
        crate::ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    (dir, store, vault)
}

const FOLDER: RandomId = [3; 16];

fn object(file: u8, name: &[u8]) -> String {
    object_path(&FOLDER, &[file; 16], name).expect("a path")
}

/// What is listed is what was put there, and an ordinary listing says nothing
/// of it. Sabotage: `known_under` without its prefix; or a lock that replaces
/// the old one before the new is written.
#[test]
fn red_team_a_private_folder_is_in_no_ordinary_listing() {
    let (_dir, store, vault) = machine();
    let shown = Title::Shown("Papiers".to_owned());
    set_lock(&store, &vault, &FOLDER, &shown, b"one").expect("lock");
    let long = [7; 400];
    put(&store, &object(1, &long), &b"sealed"[..], Some(9)).expect("put");
    let known = folders(&store, &vault).expect("folders");
    assert_eq!((known.len(), known[0].files, known[0].bytes), (1, 1, 6));
    assert_eq!(known[0].locks, [(shown, b"one".to_vec())]);
    let objects = objects(&store, &vault, &FOLDER).expect("objects");
    assert_eq!(
        (objects[0].name.as_slice(), objects[0].modified_unix),
        (long.as_slice(), 9)
    );
    let listed = crate::catalogue(&store, &vault).expect("catalogue");
    assert!(listed.files.is_empty(), "an ordinary listing shows it");

    // Hidden, no path has the title; and there is one lock, the new one.
    let hidden = Title::Hidden(b"sealed title".to_vec());
    set_lock(&store, &vault, &FOLDER, &hidden, b"two").expect("lock");
    let known = folders(&store, &vault).expect("folders");
    assert_eq!(known[0].locks, [(hidden, b"two".to_vec())]);
    let paths = store.paths_under(UNDER).expect("paths");
    assert!(
        !paths
            .iter()
            .any(|path| path.contains(&BASE64.encode("Papiers")))
    );

    assert!(!hides_new(&store, &vault).expect("read"));
    hide_new(&store, &vault, true).expect("chosen");
    assert!(hides_new(&store, &vault).expect("read"));
    hide_new(&store, &vault, false).expect("chosen");
    assert!(!hides_new(&store, &vault).expect("read"));
}

/// Deleted on one machine while another put a file in, a folder has files and
/// no lock: said to be there, or they would take room for ever and nobody would
/// know. Sabotage: list the folders by their locks alone.
#[test]
fn red_team_a_file_moved_in_while_its_folder_was_deleted_is_still_shown() {
    let (_dir, store, vault) = machine();
    let title = Title::Shown("a".to_owned());
    set_lock(&store, &vault, &FOLDER, &title, b"one").expect("lock");
    put(&store, &object(1, b"n"), &b"sealed"[..], None).expect("put");
    assert_eq!(delete_folder(&store, &vault, &FOLDER).expect("deleted"), 1);
    assert_eq!(folders(&store, &vault).expect("folders").len(), 0);
    put(&store, &object(2, b"n"), &b"sealed"[..], None).expect("put");
    let known = folders(&store, &vault).expect("folders");
    assert_eq!((known[0].files, known[0].locks.len()), (1, 0));
}

/// Sabotage: take any path of the account; or write over what is there.
#[test]
fn red_team_only_files_of_private_folders_are_touched_here() {
    let (_dir, store, vault) = machine();
    store.write_file("notes.txt", b"mine").expect("write");
    let mine = object(1, b"n");
    put(&store, &mine, &b"sealed"[..], None).expect("put");
    let stray = "notes.txt".to_owned();
    assert!(put(&store, "notes.txt", &b"x"[..], None).is_err());
    assert!(put(&store, &mine, &b"x"[..], None).is_err(), "written over");
    assert!(delete(&store, &vault, &[mine.clone(), stray.clone()]).is_err());
    assert!(rename(&store, &vault, &[(stray, object(1, b"m"))]).is_err());
    assert!(rename(&store, &vault, &[(mine.clone(), object(2, b"m"))]).is_err());
    assert!(object_path(&FOLDER, &[1; 16], &[0; 4000]).is_err());
    assert_eq!(objects(&store, &vault, &FOLDER).expect("read").len(), 1);
    let moved = [(mine, object(1, b"m"))];
    assert_eq!(rename(&store, &vault, &moved).expect("renamed"), 1);
    assert_eq!(
        objects(&store, &vault, &FOLDER).expect("read")[0].name,
        b"m"
    );
}

/// What a file was before it went into a private folder is not to be read off
/// its history, brought back or listed. Sabotage: leave out `Gone` in any of the
/// three.
#[test]
fn red_team_a_file_moved_in_cannot_be_brought_back() {
    let (_dir, store, vault) = machine();
    store.write_file("secret.txt", b"draft").expect("write");
    store.write_file("secret.txt", b"final").expect("write");
    store.write_file("other.txt", b"other").expect("write");
    let old = versions(&store, &vault, "secret.txt").expect("versions");
    assert_eq!(old.len(), 2);
    let before = now_unix();
    // Later than `before`, by a clock that counts seconds.
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    let entry = store.stat("secret.txt").expect("read").expect("there");
    assert!(went(&store, "secret.txt", &entry).expect("went"));
    let now = versions(&store, &vault, "secret.txt");
    assert_eq!(now.expect("versions").len(), 0);
    for old in old {
        assert!(!bring_back_version(&store, &vault, "secret.txt", &old.id()).expect("asked"));
    }
    let changed = changed_since(&store, &vault, before, |_| true).expect("read");
    assert!(changed.changed.iter().all(|one| one.path != "secret.txt"));
    let acts = activity(&store, &vault, 0).expect("read");
    assert!(acts.iter().all(|act| act.path == "other.txt"), "{acts:?}");
    assert!(store.stat("secret.txt").expect("read").is_none());
}

/// Sabotage: delete the file whatever version it is; or leave the record that
/// hides its history when it stays.
#[test]
fn red_team_an_edit_arriving_while_a_file_is_sealed_is_kept() {
    let (_dir, store, vault) = machine();
    store.write_file("a.txt", b"as sealed").expect("write");
    let sealed = store.stat("a.txt").expect("read").expect("there");
    store.write_file("a.txt", b"edited since").expect("write");
    assert!(!went(&store, "a.txt", &sealed).expect("asked"));
    assert_eq!(
        store.read_file("a.txt").expect("read").as_deref(),
        Some(&b"edited since"[..])
    );
    assert_eq!(
        versions(&store, &vault, "a.txt").expect("versions").len(),
        2
    );
    // One that went in before stays unsaid, whatever becomes of the next.
    let now = store.stat("a.txt").expect("read").expect("there");
    assert!(went(&store, "a.txt", &now).expect("asked"));
    store.write_file("a.txt", b"another").expect("write");
    assert!(!went(&store, "a.txt", &now).expect("asked"));
    let old = versions(&store, &vault, "a.txt").expect("versions");
    assert!(old.iter().all(|one| one.size == 7), "{old:?}");
}
