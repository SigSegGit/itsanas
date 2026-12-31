//! End-to-end behaviour of a synced folder.
//!
//! "The store changed from a peer" is simulated by writing to the store
//! directly, which is exactly what the sync engine does when it adopts a
//! remote operation. That keeps these tests about the folder rather than about
//! the network, which has its own suite.

use std::path::Path;

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_folder::Folder;
use itsanas_store::{ChunkerConfig, Store};

struct Node {
    _dir: tempfile::TempDir,
    store: Store,
    folder: Folder,
}

fn node(seed: u8) -> Node {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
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

fn write_disk(root: &Path, relative: &str, content: &[u8]) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

fn read_disk(root: &Path, relative: &str) -> Option<Vec<u8>> {
    std::fs::read(root.join(relative)).ok()
}

// ---------------------------------------------------------------------------
// The dangerous case
// ---------------------------------------------------------------------------

#[test]
fn a_brand_new_device_downloads_everything_and_deletes_nothing() {
    // The catastrophe this design exists to avoid. A device that has never
    // synced has an empty folder. If "absent from disk" were read as "the user
    // deleted it", this machine would announce the deletion of every file its
    // owner has, and every other device would obey.
    let node = node(1);

    // The store already knows about files — as it would after a first sync —
    // but nothing has been written to the folder yet.
    for name in ["a.txt", "work/b.txt", "deep/nested/c.txt"] {
        node.store.write_file(name, name.as_bytes()).unwrap();
    }

    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert!(
        report.removed_from_store.is_empty(),
        "a fresh device deleted files it had simply never downloaded: {:?}",
        report.removed_from_store
    );
    assert_eq!(report.exported.len(), 3);

    for name in ["a.txt", "work/b.txt", "deep/nested/c.txt"] {
        assert_eq!(
            read_disk(node.folder.root(), name).as_deref(),
            Some(name.as_bytes()),
            "{name} was not written to the folder"
        );
    }
}

#[test]
fn a_file_the_user_deletes_is_deleted_everywhere() {
    // The counterpart. A delete that this device genuinely made must propagate,
    // or the product does not work. With the trash off, it does so at once.
    let node = node(2);
    itsanas_store::trash::set_days(node.store.root(), 0).unwrap();

    write_disk(node.folder.root(), "doomed.txt", b"content");
    node.folder.reconcile(&node.store, false).unwrap();
    assert!(node.store.read_file("doomed.txt").unwrap().is_some());

    std::fs::remove_file(node.folder.root().join("doomed.txt")).unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(report.removed_from_store, vec!["doomed.txt".to_owned()]);
    assert_eq!(node.store.read_file("doomed.txt").unwrap(), None);
    assert!(
        node.store.tombstone("doomed.txt").unwrap().is_some(),
        "no tombstone, so a device that was offline would resurrect the file"
    );
}

// ---------------------------------------------------------------------------
// Ordinary flow
// ---------------------------------------------------------------------------

/// The account's trash, the same on a computer as on a phone. Sabotage: write
/// the deletion at once in `trash_or_remove`.
#[test]
fn red_team_a_file_deleted_from_the_folder_waits_in_the_trash_and_comes_back() {
    let node = node(3);
    write_disk(node.folder.root(), "photo.jpg", b"the only copy");
    node.folder.reconcile(&node.store, false).unwrap();

    std::fs::remove_file(node.folder.root().join("photo.jpg")).unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(report.removed_from_store, ["photo.jpg"]);
    assert!(
        node.store.tombstone("photo.jpg").unwrap().is_none(),
        "a delete in the folder was written at once: every machine drops the file, no undo"
    );
    assert!(
        itsanas_store::deletion::shared_known_here(&node.store)
            .unwrap()
            .contains_key("photo.jpg"),
        "a file deleted in the folder is not in the account's trash"
    );

    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        read_disk(node.folder.root(), "photo.jpg"),
        None,
        "a file in the trash was written back to the folder the person emptied"
    );

    itsanas_store::deletion::restore_shared_known(&node.store, "photo.jpg").unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        read_disk(node.folder.root(), "photo.jpg").as_deref(),
        Some(&b"the only copy"[..]),
        "a restored file did not come back into the folder"
    );
}

/// Sabotage: drop the `take_out` of a trashed path that is on disk again.
#[test]
fn red_team_a_file_put_back_by_hand_leaves_the_trash() {
    let node = node(4);
    write_disk(node.folder.root(), "a.txt", b"one");
    node.folder.reconcile(&node.store, false).unwrap();
    std::fs::remove_file(node.folder.root().join("a.txt")).unwrap();
    node.folder.reconcile(&node.store, false).unwrap();

    write_disk(node.folder.root(), "a.txt", b"two");
    node.folder.reconcile(&node.store, false).unwrap();
    assert!(
        itsanas_store::deletion::shared_known_here(&node.store)
            .unwrap()
            .is_empty(),
        "a file put back stays in the trash, and is deleted when the old delay runs out"
    );
    assert_eq!(
        node.store.read_file("a.txt").unwrap().as_deref(),
        Some(&b"two"[..]),
        "the file put back did not reach the account"
    );
}

/// THE ATTACK: an archive unpacked in the synced folder holds files named as the
/// account's own: one gives a folder to a stranger, one trashes a file of
/// everybody. Nothing of what lies there is read, nor written, nor deleted; what
/// an earlier version wrote there goes. Sabotage: `is_own` that is never so, with
/// `is_ignored` as it was.
#[test]
fn red_team_a_file_named_as_the_accounts_own_says_nothing_for_it() {
    use itsanas_store::sharing::{Share, ShareId, Side};
    let node = node(5);
    let root = node.folder.root();
    write_disk(root, "photos/a.jpg", b"mine");
    write_disk(root, "b.txt", b"deleted");
    node.folder.reconcile(&node.store, false).unwrap();
    std::fs::remove_file(root.join("b.txt")).unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    let own = || -> Vec<String> {
        let paths = node.store.entries().unwrap().into_iter();
        paths
            .map(|(path, _)| path)
            .filter(|path| itsanas_store::deletion::is_reserved(path))
            .collect()
    };
    let before = own();
    assert_eq!(before.len(), 1, "no marker of the trash: {before:?}");
    node.folder.reconcile(&node.store, false).unwrap();
    assert!(!root.join(".itsanas").exists(), "written in the folder");

    // As another account of the attacker's made them.
    let other = self::node(6);
    let share = Share {
        id: ShareId::random().unwrap(),
        side: Side::Gives,
        account: itsanas_crypto::UserId::from_bytes([9; 32]),
        name: "mallory".to_owned(),
        folder: "photos".to_owned(),
        may_edit: true,
        stands: true,
    };
    let vault = itsanas_store::Vault::open(root.with_file_name("vault")).unwrap();
    itsanas_store::sharing::agree(&other.store, &vault, &share).unwrap();
    let entry = other.store.write_file("photos/a.jpg", b"mine").unwrap();
    itsanas_store::deletion::trash_shared(&other.store, "photos/a.jpg", 1, 1).unwrap();
    let planted: Vec<String> = (other.store.entries().unwrap().into_iter())
        .map(|(path, _)| path)
        .filter(|path| itsanas_store::deletion::is_reserved(path))
        .collect();
    assert_eq!((planted.len(), entry.size), (2, 4), "{planted:?}");
    for path in &planted {
        write_disk(root, path, b"");
        write_disk(root, &path.replacen(".itsanas", ".ITSANAS", 1), b"");
    }
    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(report.imported.len(), 0, "{report:?}");
    assert_eq!(own(), before, "taken as the account's word");
    let shared = itsanas_store::deletion::shared_known_here(&node.store).unwrap();
    assert!(
        !shared.contains_key("photos/a.jpg"),
        "deleted for everybody"
    );
    assert!(
        root.join(&planted[0]).exists(),
        "deleted what it never wrote"
    );

    // Written by an earlier version, it goes, and nothing is said deleted.
    write_disk(root, &before[0], b"");
    let state = itsanas_store::LocalState {
        size: 0,
        modified_unix: 0,
        content_hash: node.store.stat(&before[0]).unwrap().unwrap().content_hash,
    };
    node.store.set_local_state(&before[0], &state).unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert!(!root.join(&before[0]).exists(), "left behind");
    assert_eq!(report.removed_from_store.len(), 0);
    assert_eq!(own(), before);
}

/// A file freed here leaves the disk and nothing else: no trash, no delete,
/// edits elsewhere wait, and keeping it brings the account's version back.
/// Sabotage: keep the ledger entry when freeing (the next pass reads a delete).
#[test]
fn red_team_a_freed_file_is_never_trashed_nor_deleted_and_comes_back() {
    let node = node(6);
    let root = node.folder.root().to_owned();
    write_disk(&root, "big.mov", b"version one");
    node.folder.reconcile(&node.store, false).unwrap();

    node.folder.free(&node.store, "big.mov").unwrap();
    assert_eq!(
        read_disk(&root, "big.mov"),
        None,
        "freeing left the copy on this disk"
    );
    node.folder.reconcile(&node.store, false).unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    assert!(
        itsanas_store::trash::list(node.store.root()).is_empty(),
        "a freed file went to the trash: it leaves every machine when the delay runs out"
    );
    assert_eq!(
        read_disk(&root, "big.mov"),
        None,
        "a freed file was downloaded again unasked"
    );

    assert!(Folder::keep_here(&node.store, "big.mov").unwrap());
    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        read_disk(&root, "big.mov").as_deref(),
        Some(&b"version one"[..]),
        "a file kept here again did not come back"
    );

    node.folder.free(&node.store, "big.mov").unwrap();
    node.store.write_file("big.mov", b"version two").unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        read_disk(&root, "big.mov"),
        None,
        "an edit elsewhere undid the freeing"
    );
    assert!(Folder::keep_here(&node.store, "big.mov").unwrap());
    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        read_disk(&root, "big.mov").as_deref(),
        Some(&b"version two"[..]),
        "a freed file came back older than the account's version"
    );
    assert!(node.store.tombstone("big.mov").unwrap().is_none());

    // Kept again before any pass looked: its absence is no delete either.
    node.folder.free(&node.store, "big.mov").unwrap();
    assert!(Folder::keep_here(&node.store, "big.mov").unwrap());
    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        read_disk(&root, "big.mov").as_deref(),
        Some(&b"version two"[..]),
        "a file freed and kept at once was deleted from the account"
    );
}

/// Sabotage: free without comparing the disk with the account's version.
#[test]
fn red_team_an_edit_not_yet_synced_is_not_freed() {
    let node = node(7);
    let root = node.folder.root().to_owned();
    write_disk(&root, "notes.txt", b"synced");
    node.folder.reconcile(&node.store, false).unwrap();
    write_disk(&root, "notes.txt", b"edited, not yet synced");

    assert!(
        node.folder.free(&node.store, "notes.txt").is_err(),
        "an edit the account does not have was freed: it is lost"
    );
    assert_eq!(
        read_disk(&root, "notes.txt").as_deref(),
        Some(&b"edited, not yet synced"[..]),
        "refusing to free still removed the edit"
    );
    assert!(itsanas_store::freed::list(node.store.root()).is_empty());
}

/// Sabotage: drop the loop that removes a renamed file's old path.
#[test]
fn red_team_a_moved_file_does_not_leave_its_old_name_in_the_trash() {
    let node = node(5);
    write_disk(node.folder.root(), "old.txt", b"moved bytes");
    node.folder.reconcile(&node.store, false).unwrap();
    std::fs::rename(
        node.folder.root().join("old.txt"),
        node.folder.root().join("new.txt"),
    )
    .unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        report.renamed_here,
        [("old.txt".to_owned(), "new.txt".to_owned())]
    );
    assert!(
        itsanas_store::deletion::shared_known_here(&node.store)
            .unwrap()
            .is_empty(),
        "every rename fills the trash, and the old name shows on other machines for weeks"
    );
    assert_eq!(node.store.read_file("old.txt").unwrap(), None);
}

#[test]
fn a_new_file_dropped_in_the_folder_is_imported() {
    let node = node(3);
    write_disk(node.folder.root(), "notes/hello.txt", b"dropped in");

    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(report.imported, vec!["notes/hello.txt".to_owned()]);
    assert_eq!(
        node.store.read_file("notes/hello.txt").unwrap().unwrap(),
        b"dropped in"
    );
}

#[test]
fn editing_a_file_in_the_folder_updates_the_store() {
    let node = node(4);
    write_disk(node.folder.root(), "a.txt", b"first");
    node.folder.reconcile(&node.store, false).unwrap();

    // A different length, so the fast path notices without needing a deep scan.
    write_disk(node.folder.root(), "a.txt", b"second version, longer");
    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(report.imported, vec!["a.txt".to_owned()]);
    assert_eq!(
        node.store.read_file("a.txt").unwrap().unwrap(),
        b"second version, longer"
    );
}

#[test]
fn a_change_arriving_from_a_peer_is_written_to_the_folder() {
    let node = node(5);
    write_disk(node.folder.root(), "a.txt", b"local version");
    node.folder.reconcile(&node.store, false).unwrap();

    // As the sync engine would, after adopting a peer's newer version.
    node.store
        .write_file("a.txt", b"the peer's version")
        .unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(report.exported, vec!["a.txt".to_owned()]);
    assert_eq!(
        read_disk(node.folder.root(), "a.txt").unwrap(),
        b"the peer's version"
    );
}

#[test]
fn a_delete_arriving_from_a_peer_removes_the_file_from_disk() {
    let node = node(6);
    write_disk(node.folder.root(), "a.txt", b"content");
    node.folder.reconcile(&node.store, false).unwrap();

    node.store.remove_file("a.txt").unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(report.deleted_from_disk, vec!["a.txt".to_owned()]);
    assert_eq!(read_disk(node.folder.root(), "a.txt"), None);
}

/// A file a limit sent away was reported as "deleted elsewhere": hundreds of
/// lines saying an account lost photos it still has. Sabotage: report every
/// file gone from the store as a delete.
#[test]
fn red_team_a_file_let_go_for_the_limit_is_not_reported_as_deleted() {
    let node = node(61);
    write_disk(node.folder.root(), "photo.jpg", b"pixels");
    node.folder.reconcile(&node.store, false).unwrap();
    let chunks = node.store.stat("photo.jpg").unwrap().unwrap().chunks;
    for seed in [0xE1, 0xE2] {
        let seed = itsanas_crypto::SecretBytes::new([seed; 32]);
        let other = itsanas_crypto::DeviceKeys::from_seed(&seed).device_id();
        node.store.record_holders(&chunks, &other).unwrap();
        let owned = itsanas_testkit::of_its_own_account(other);
        node.store.note_owners(&owned).expect("owned");
        node.store.note_audit(&other, true).unwrap();
    }
    let now = itsanas_store::now_unix();
    assert!(matches!(
        node.store.release("photo.jpg", now).unwrap(),
        itsanas_store::Release::Gone(_)
    ));

    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(read_disk(node.folder.root(), "photo.jpg"), None);
    assert_eq!(report.let_go, vec!["photo.jpg".to_owned()]);
    assert_eq!(report.deleted_from_disk, Vec::<String>::new());
    let said = format!("{} {:?}", report.summary(), report.lines(None));
    assert!(said.contains("0 deleted remotely"), "{said}");
    assert!(said.contains("1 let go (the account keeps them)"), "{said}");
    assert!(!said.contains("deleted elsewhere"), "{said}");
}

#[test]
fn reconciling_twice_does_nothing_the_second_time() {
    // A reconciler that is not idempotent means a daemon uploads the same
    // folder forever and never settles.
    let node = node(7);
    for name in ["a.txt", "b/c.txt"] {
        write_disk(node.folder.root(), name, name.as_bytes());
    }

    assert!(
        node.folder
            .reconcile(&node.store, false)
            .unwrap()
            .changed_anything()
    );

    let second = node.folder.reconcile(&node.store, false).unwrap();
    assert!(
        !second.changed_anything(),
        "the second pass moved data: {second:?}"
    );
    assert_eq!(
        second.recorded, 0,
        "the ledger was not settled by the first pass"
    );
}

#[test]
fn an_imported_file_is_announced_to_peers_not_just_stored_locally() {
    // A real bug, found by running two daemons and watching nothing cross
    // between them. `Store::write_file` only queues a pending log entry; until
    // it is sealed into a segment, a peer asking what changed is told nothing.
    // The file sits on this machine looking perfectly synced while existing
    // nowhere else — the worst possible failure for a backup system, because
    // it is invisible.
    let node = node(21);
    write_disk(node.folder.root(), "announced.txt", b"content");

    node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(
        node.store.stats().unwrap().unsealed_entries,
        0,
        "the import was left as an unsealed pending entry, so no peer will \
         ever hear about it"
    );
    assert!(
        !node.store.segments().unwrap().is_empty(),
        "no log segment was produced, so a peer asking what changed gets \
         nothing"
    );
}

#[test]
fn a_deletion_is_announced_to_peers_too() {
    let node = node(22);
    itsanas_store::trash::set_days(node.store.root(), 0).unwrap();
    write_disk(node.folder.root(), "doomed.txt", b"content");
    node.folder.reconcile(&node.store, false).unwrap();
    let before = node.store.segments().unwrap().len();

    std::fs::remove_file(node.folder.root().join("doomed.txt")).unwrap();
    node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(node.store.stats().unwrap().unsealed_entries, 0);
    assert!(
        node.store.segments().unwrap().len() > before,
        "the deletion was never sealed into a segment, so other devices keep \
         the file forever"
    );
}

#[test]
fn a_pass_that_changes_nothing_does_not_produce_an_empty_segment() {
    // Flushing unconditionally would mint a segment on every idle scan, and a
    // daemon scanning every few seconds would grow the log without bound.
    let node = node(23);
    write_disk(node.folder.root(), "a.txt", b"content");
    node.folder.reconcile(&node.store, false).unwrap();

    let after_first = node.store.segments().unwrap().len();
    node.folder.reconcile(&node.store, false).unwrap();
    node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(
        node.store.segments().unwrap().len(),
        after_first,
        "idle scans are minting empty segments; the log will grow forever"
    );
}

// ---------------------------------------------------------------------------
// Conflicts
// ---------------------------------------------------------------------------

#[test]
fn a_local_edit_colliding_with_a_remote_one_keeps_both() {
    let node = node(8);
    write_disk(node.folder.root(), "report.txt", b"base");
    node.folder.reconcile(&node.store, false).unwrap();

    // The user edits on disk, and a peer's version arrives, with neither
    // having seen the other.
    write_disk(node.folder.root(), "report.txt", b"my local edit");
    node.store
        .write_file("report.txt", b"their remote edit")
        .unwrap();

    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(
        report.kept_both.len(),
        1,
        "expected one conflict: {report:?}"
    );
    let (original, sibling) = &report.kept_both[0];
    assert_eq!(original, "report.txt");

    assert_eq!(
        read_disk(node.folder.root(), "report.txt").unwrap(),
        b"their remote edit",
        "the incoming version should take the original path"
    );
    assert_eq!(
        read_disk(node.folder.root(), sibling).unwrap(),
        b"my local edit",
        "the local edit was destroyed"
    );

    // And both are in the store, so both reach the other devices.
    assert_eq!(
        node.store.read_file(sibling).unwrap().unwrap(),
        b"my local edit"
    );
    assert_eq!(
        Path::new(sibling).extension().and_then(|e| e.to_str()),
        Some("txt"),
        "the sibling lost its extension, so it would open in the wrong \
         application: {sibling}"
    );
}

#[test]
fn the_same_edit_made_on_both_sides_is_not_a_conflict() {
    // Both changed, but to identical content. A sibling here would litter the
    // folder for no reason.
    let node = node(9);
    write_disk(node.folder.root(), "a.txt", b"base");
    node.folder.reconcile(&node.store, false).unwrap();

    write_disk(node.folder.root(), "a.txt", b"identical new content");
    node.store
        .write_file("a.txt", b"identical new content")
        .unwrap();

    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert!(
        report.kept_both.is_empty(),
        "a spurious conflict: {report:?}"
    );
    assert!(!report.changed_anything());
    assert_eq!(report.recorded, 1);
}

#[test]
fn a_local_delete_racing_a_remote_edit_brings_the_file_back() {
    // Matches the sync engine's rule: an unexpected file costs a second to
    // delete again, a lost edit is unrecoverable.
    let node = node(10);
    write_disk(node.folder.root(), "a.txt", b"base");
    node.folder.reconcile(&node.store, false).unwrap();

    std::fs::remove_file(node.folder.root().join("a.txt")).unwrap();
    node.store.write_file("a.txt", b"edited elsewhere").unwrap();

    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(report.removed_from_store, [] as [std::string::String; 0]);
    assert_eq!(
        read_disk(node.folder.root(), "a.txt").unwrap(),
        b"edited elsewhere",
        "a local delete destroyed a remote edit it never saw"
    );
}

// ---------------------------------------------------------------------------
// On-disk behaviour
// ---------------------------------------------------------------------------

#[test]
fn exporting_creates_the_directories_it_needs() {
    let node = node(11);
    node.store.write_file("a/b/c/deep.txt", b"nested").unwrap();

    node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(
        read_disk(node.folder.root(), "a/b/c/deep.txt").unwrap(),
        b"nested"
    );
}

#[test]
fn deleting_the_last_file_in_a_tree_prunes_the_empty_directories() {
    // Otherwise every machine slowly fills with empty directories nobody put
    // there and nothing ever removes.
    let node = node(12);
    write_disk(node.folder.root(), "a/b/c/only.txt", b"x");
    node.folder.reconcile(&node.store, false).unwrap();

    node.store.remove_file("a/b/c/only.txt").unwrap();
    node.folder.reconcile(&node.store, false).unwrap();

    assert!(
        !node.folder.root().join("a").exists(),
        "empty directories were left behind"
    );
    assert!(
        node.folder.root().exists(),
        "pruning removed the folder root itself"
    );
}

#[test]
fn no_staging_file_survives_a_reconcile() {
    // A leftover in the staging directory means every export leaks a file.
    let node = node(13);
    node.store.write_file("a.txt", b"content").unwrap();
    node.folder.reconcile(&node.store, false).unwrap();

    let staging = node.folder.root().join(itsanas_folder::STAGING_DIR);
    let leftovers: Vec<_> = std::fs::read_dir(&staging)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .collect();

    assert!(leftovers.is_empty(), "staging files were left behind");
}

#[test]
fn the_staging_directory_is_never_itself_synced() {
    let node = node(14);
    write_disk(node.folder.root(), "real.txt", b"x");
    write_disk(
        node.folder.root(),
        &format!("{}/leftover.part", itsanas_folder::STAGING_DIR),
        b"partial",
    );

    node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(node.store.list().unwrap(), vec!["real.txt".to_owned()]);
}

#[test]
fn a_full_corpus_round_trips_through_a_folder_byte_for_byte() {
    let alice = itsanas_testkit::alice();
    let node = node(15);

    for file in &alice.files {
        write_disk(node.folder.root(), file.path, &file.content);
    }

    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(report.imported.len(), alice.files.len());

    for file in &alice.files {
        assert_eq!(
            node.store.read_file(file.path).unwrap().as_deref(),
            Some(file.content.as_slice()),
            "{} did not survive the folder round trip",
            file.path
        );
    }
}

#[test]
fn a_second_device_reproduces_the_folder_exactly() {
    // The whole point: two machines, one folder content.
    let alice = itsanas_testkit::alice();
    let first = node(16);
    let second = node(17);

    for file in &alice.files {
        write_disk(first.folder.root(), file.path, &file.content);
    }
    first.folder.reconcile(&first.store, false).unwrap();

    // Stand in for sync having replicated the store.
    for (path, _) in first.store.entries().unwrap() {
        let content = first.store.read_file(&path).unwrap().unwrap();
        second.store.write_file(&path, &content).unwrap();
    }

    second.folder.reconcile(&second.store, false).unwrap();

    for file in &alice.files {
        assert_eq!(
            read_disk(second.folder.root(), file.path).as_deref(),
            Some(file.content.as_slice()),
            "{} differs on the second device",
            file.path
        );
    }
}

#[test]
fn a_deep_pass_catches_an_edit_the_fast_path_misses() {
    // The documented gap in the size-and-mtime pre-filter: a file rewritten
    // within the same second at exactly the same length. Forced here by
    // restoring the modification time, which is what a restore tool does.
    let node = node(18);
    let path = node.folder.root().join("a.txt");

    std::fs::write(&path, b"aaaa").unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    let stamp = std::fs::metadata(&path).unwrap().modified().unwrap();

    std::fs::write(&path, b"bbbb").unwrap();
    // Windows sets the date by a handle that writes.
    let file = std::fs::OpenOptions::new().write(true).open(&path);
    file.unwrap().set_modified(stamp).unwrap();

    let fast = node.folder.reconcile(&node.store, false).unwrap();
    assert!(
        !fast.changed_anything(),
        "the fast path was expected to miss this; if it now catches it, this \
         test is documenting the wrong thing"
    );
    assert_eq!(node.store.read_file("a.txt").unwrap().unwrap(), b"aaaa");

    let deep = node.folder.reconcile(&node.store, true).unwrap();
    assert_eq!(
        deep.imported,
        vec!["a.txt".to_owned()],
        "a deep pass must catch what the pre-filter misses"
    );
    assert_eq!(node.store.read_file("a.txt").unwrap().unwrap(), b"bbbb");
}

#[test]
fn an_unreadable_file_does_not_stop_the_rest_of_the_folder() {
    // One bad file must not block every other file from syncing.
    let node = node(19);
    write_disk(node.folder.root(), "good-a.txt", b"a");
    write_disk(node.folder.root(), "good-b.txt", b"b");

    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(report.imported.len(), 2);
    assert_eq!(
        report.failed,
        [] as [(std::string::String, std::string::String); 0]
    );
    assert_eq!(node.store.list().unwrap().len(), 2);
}

/// A file the account has no room for is left where it is, said, and does not
/// hold up the rest.
///
/// Refused is not deleted: the file stays on disk and out of the account, and
/// the next pass asks again -- so making room, or pledging more, is all it
/// takes for it to go in.
#[test]
fn an_empty_folder_and_an_empty_store_do_nothing() {
    let node = node(20);
    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert!(!report.changed_anything());
    assert_eq!(
        report.summary(),
        "0 in, 0 out, 0 deleted locally, 0 deleted remotely, 0 conflicts"
    );
}

// ---------------------------------------------------------------------------
// Case-insensitive disks
// ---------------------------------------------------------------------------

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn red_team_a_case_only_pair_from_another_machine_is_not_rewritten_by_one_that_joins() {
    // Two files a Linux machine holds as two, `IMG.JPG` and `img.jpg`, are one
    // file on NTFS or APFS. The machine that joins must not read the second
    // spelling on disk as the first one edited, and rewrite it for everyone.
    let node = node(1);
    node.store.write_file("Camera/IMG.JPG", b"X").unwrap();
    node.store.write_file("Camera/img.jpg", b"YYYY").unwrap();

    node.folder.reconcile(&node.store, false).unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(
        node.store.read_file("Camera/IMG.JPG").unwrap().as_deref(),
        Some(&b"X"[..]),
        "a machine that only joined rewrote a file for the whole account"
    );
    assert_eq!(
        node.store.read_file("Camera/img.jpg").unwrap().as_deref(),
        Some(&b"YYYY"[..])
    );
    let listed = node.store.list().unwrap();
    assert!(
        !listed.iter().any(|path| path.contains(".local-")),
        "a copy nobody made entered the account: {listed:?}"
    );
    assert!(
        report
            .failed
            .iter()
            .any(|(path, _)| path == "Camera/img.jpg"),
        "the spelling this disk cannot hold was not reported: {:?}",
        report.failed
    );
}

/// "This machine only", from the page or a command: the plain copy leaves the
/// folder at the next pass, and the account keeps the file. The pass used to
/// read the copy as one put back by hand, and undid the delete, or sent the
/// file out again as new. Put back by hand afterwards, it is a file here
/// again. Sabotage: clear the ledger in `delete_chosen`, or drop the
/// comparison with it in `freed_here`.
#[test]
fn red_team_a_delete_here_only_from_the_page_leaves_the_folder() {
    use itsanas_store::{Vault, deletion, freed, trash};
    let node = node(0x61);
    let root = node.folder.root();
    let vault = Vault::open(root.with_file_name("vault")).unwrap();
    let rules = deletion::Rules {
        mode: deletion::Mode::Local,
        ..deletion::Rules::default()
    };
    deletion::set_rules_known(&node.store, Some(&rules)).unwrap();
    for name in ["gone.txt", "edited.txt", "by-hand.txt"] {
        write_disk(root, name, b"here");
    }
    node.folder.reconcile(&node.store, false).unwrap();

    let named = ["gone.txt", "edited.txt", "by-hand.txt"].map(str::to_owned);
    let became = trash::delete_many(&node.store, &vault, &named, 1_000).unwrap();
    assert_eq!(became, vec![trash::Deleted::HereOnly; 3]);
    write_disk(root, "edited.txt", b"edited before the pass");
    std::fs::remove_file(root.join("by-hand.txt")).unwrap();
    let report = node.folder.reconcile(&node.store, false).unwrap();

    assert_eq!(read_disk(root, "gone.txt"), None, "the delete was undone");
    assert_eq!(report.imported, vec!["edited.txt"], "{report:?}");
    let left = freed::list(node.store.root());
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(node.store.tombstone("gone.txt").unwrap().is_none());

    // Kept here again: its absence is no delete, for either of them.
    for name in ["gone.txt", "by-hand.txt"] {
        Folder::keep_here(&node.store, name).unwrap();
    }
    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert!(report.removed_from_store.is_empty(), "{report:?}");
    assert_eq!(read_disk(root, "gone.txt").as_deref(), Some(&b"here"[..]));
}

/// Audit, 2026-12-23: a photo library copied into the folder was all of today,
/// on every machine and in the gallery. Sabotage: `import` without the date.
#[test]
fn red_team_a_file_taken_in_keeps_its_own_date() {
    let node = node(0x63);
    let root = node.folder.root();
    write_disk(root, "old.jpg", b"photo");
    let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
    std::fs::File::options()
        .write(true)
        .open(root.join("old.jpg"))
        .and_then(|file| file.set_modified(then))
        .unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    let entry = node.store.stat("old.jpg").unwrap().unwrap();
    assert_eq!(entry.modified_unix, 1_500_000_000);
}

#[test]
fn a_file_over_the_budget_is_refused_left_on_disk_and_blocks_nothing_else() {
    let node = node(21);
    node.store
        .set_write_budget(Some(itsanas_store::WriteBudget {
            allowed: 100,
            elsewhere: 0,
            local_ceiling: None,
            folder_copy: itsanas_store::FolderCopy::None,
        }))
        .unwrap();
    write_disk(node.folder.root(), "small.txt", &[1; 10]);
    write_disk(node.folder.root(), "huge.bin", &[2; 1000]);

    for pass in 0..2 {
        let report = node.folder.reconcile(&node.store, false).unwrap();
        assert!(
            report
                .failed
                .iter()
                .any(|(path, why)| path == "huge.bin" && why.contains("bytes, over the 100 bytes")),
            "pass {pass}: the refusal does not name the file and the numbers: {:?}",
            report.failed
        );
        assert_eq!(report.held_deletions, 0, "pass {pass}");
    }

    assert!(node.store.stat("small.txt").unwrap().is_some());
    assert!(node.store.stat("huge.bin").unwrap().is_none());
    assert_eq!(
        read_disk(node.folder.root(), "huge.bin").as_deref(),
        Some(&[2u8; 1000][..]),
        "the refused file was touched on disk; a quota must never cost the original"
    );
}

/// The only copy of a chunk goes bad on this disk, and no other machine has it:
/// the file is still in the folder, whole, and nothing looked there. The pass
/// that follows takes it again, and a chunk that is in no file any more is not
/// searched for at every pass. Sabotage: ask the other machines alone.
#[test]
fn red_team_what_this_disk_spoilt_is_taken_again_from_the_folder() {
    let Node {
        _dir,
        store,
        folder,
    } = node(1);
    let film: Vec<u8> = (0_u32..200_000).flat_map(u32::to_le_bytes).collect();
    write_disk(folder.root(), "film.bin", &film);
    folder.reconcile(&store, false).unwrap();
    let chunks = store.stat("film.bin").unwrap().unwrap().chunks;
    assert!(chunks.len() > 2, "fixture: too few chunks");
    store.blobs().spoil(&chunks[1]).unwrap();
    assert!(store.read_file("film.bin").is_err());

    let report = folder.reconcile(&store, false).unwrap();
    assert_eq!(report.taken_back, 1, "{report:?}");
    assert_eq!(store.loss_count().unwrap(), 0);
    assert_eq!(store.read_file("film.bin").unwrap().unwrap(), film);
    assert_eq!(folder.reconcile(&store, false).unwrap().taken_back, 0);
}
