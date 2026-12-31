use std::path::Path;

use itsanas_crypto::DeviceKeys;
use itsanas_node::Node;

use super::{export, export_summary, export_with, restore, restore_summary};

const PASSPHRASE: &str = "a passphrase";

/// A machine that met no other for a month, and its 24 words.
fn laptop(base: &Path) -> (Node, String) {
    let (laptop, phrase) =
        Node::create(&base.join("laptop"), PASSPHRASE, "camille").expect("create");
    writes(&laptop, "plan.txt", "the plan");
    writes(&laptop, "gone.txt", "deleted later");
    laptop.store.flush_segment().expect("flush");
    silent(&laptop);
    (laptop, phrase.as_str().to_owned())
}

/// `node` last met another machine a month ago.
fn silent(node: &Node) {
    let other = DeviceKeys::generate().expect("keys").device_id();
    let month_ago = itsanas_store::index::now_unix() - 30 * 86_400;
    node.store.note_seen_at(&other, month_ago).expect("seen");
}

fn writes(node: &Node, path: &str, holds: &str) {
    node.store
        .write_file(path, holds.as_bytes())
        .expect("write");
}

/// `node`, stopped and started: it seals nothing until it met another machine.
fn started_again(node: Node) -> Node {
    let home = node.home.clone();
    drop(node);
    let node = Node::open(&home, PASSPHRASE).expect("open");
    assert!(node.store.log_waits().expect("read"));
    node
}

fn rebuilt(base: &Path, name: &str, words: &str) -> Node {
    Node::restore(&base.join(name), PASSPHRASE, "camille", words).expect("recover")
}

fn reads(node: &Node, path: &str) -> Option<String> {
    let read = node.store.read_file(path).expect("read");
    read.map(|bytes| String::from_utf8(bytes).expect("text"))
}

/// The names of what the account has on `node`, and what each holds.
fn holds(node: &Node) -> Vec<(String, String)> {
    let names = node.store.list().expect("list").into_iter();
    names
        .map(|name| {
            let holds = reads(node, &name).expect("whole");
            (name, holds)
        })
        .collect()
}

fn said(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(name, holds): &(&str, &str)| ((*name).to_owned(), (*holds).to_owned());
    files.iter().map(owned).collect()
}

/// The one computer left of an account backs itself up to a drive, and dies. Its
/// log waits for a machine that never comes: what it wrote, edited and deleted
/// since it started is on the drive all the same, comes back, and is announced
/// to the account once. Sabotages: write the sealed log alone; or do not say what
/// came back in the log here.
#[test]
fn red_team_a_backup_holds_what_no_sealed_log_has_yet() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let copy = base.path().join("drawer");
    export(&laptop, &copy).expect("first copy");
    let laptop = started_again(laptop);
    writes(&laptop, "plan.txt", "the plan, edited");
    writes(&laptop, "new.txt", "added");
    laptop.store.remove_file("gone.txt").expect("remove");
    assert!(laptop.store.flush_segment().expect("flush").is_none());
    let other = base.path().join("another drawer");
    for copy in [&copy, &other] {
        export_with(&laptop, copy, true, &|_| false).expect("refresh");
    }
    drop(laptop);

    let all = said(&[("new.txt", "added"), ("plan.txt", "the plan, edited")]);
    for (n, copy) in [&copy, &other].into_iter().enumerate() {
        let node = rebuilt(base.path(), &format!("node{n}"), &words);
        restore(&node, copy).expect("restore");
        assert_eq!(holds(&node), all);
        // In its own log, for the machines the account will have.
        let mut announced = Vec::new();
        for segment in node.store.segments().expect("log") {
            let body = node.store.open_segment(&segment).expect("opens");
            let paths = body.entries.iter().map(|entry| entry.operation.path());
            announced.extend(paths.map(str::to_owned));
        }
        assert_eq!(announced, ["gone.txt", "new.txt", "plan.txt"]);
        let length = node.store.chain_length().expect("length");
        restore(&node, copy).expect("again");
        assert_eq!(holds(&node), all);
        assert_eq!(node.store.chain_length().expect("length"), length);
    }
}

/// While something waits, the sealed log on the drive names the versions before
/// it: a program that knows of nothing else finds them whole, and `--prune`
/// deletes nothing. Once all of it is sealed there is nothing apart any more,
/// and what no file uses goes. Sabotages: prune all the same; or leave what
/// waited there once it is sealed.
#[test]
fn red_team_pruning_a_backup_leaves_what_a_sealed_log_and_a_waiting_change_need() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let copy = base.path().join("drawer");
    export(&laptop, &copy).expect("first copy");
    let laptop = started_again(laptop);
    writes(&laptop, "plan.txt", "the plan, edited");
    // What it was is on the drive alone.
    let collected = laptop.store.collect_garbage(std::time::Duration::ZERO);
    assert_eq!(collected.expect("collect").blobs_removed, 1);
    let prune = || export_with(&laptop, &copy, true, &|_| false).expect("refresh");
    let moved = prune();
    assert_eq!((moved.waiting, moved.pruned), (1, 0), "{moved:?}");
    let summary = export_summary(&moved, "the drawer");
    assert!(summary.contains("1 changes"), "{summary}");

    // As a version before this one reads it.
    let list = copy.join(super::WAITING);
    let aside = base.path().join("aside");
    std::fs::rename(&list, &aside).expect("aside");
    let older = rebuilt(base.path(), "older", &words);
    restore(&older, &copy).expect("restore");
    assert_eq!(reads(&older, "plan.txt").as_deref(), Some("the plan"));
    std::fs::rename(&aside, &list).expect("back");

    let nas = DeviceKeys::generate().expect("keys").device_id();
    laptop.store.note_log_compared(nas, true).expect("met");
    laptop
        .store
        .flush_segment()
        .expect("flush")
        .expect("sealed");
    let moved = prune();
    assert_eq!((moved.waiting, moved.pruned), (0, 1), "{moved:?}");
    assert!(!list.exists());
    let node = rebuilt(base.path(), "node", &words);
    restore(&node, &copy).expect("restore");
    assert_eq!(
        reads(&node, "plan.txt").as_deref(),
        Some("the plan, edited")
    );
}

/// The laptop wrote the drive and died before anybody heard its last changes.
/// Another machine of the account refreshes the same drive: they stay in it, and
/// come back beside what that machine wrote meanwhile. A file edited by both has
/// both versions, one deleted by the laptop and edited by the other stays.
/// Sabotages: list what waits here alone; or have a change that waited replace
/// one made apart.
#[test]
fn red_team_a_backup_keeps_what_waited_on_the_machine_that_wrote_it_first() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let copy = base.path().join("drawer");
    export(&laptop, &copy).expect("first copy");
    let desk = rebuilt(base.path(), "desk", &words);
    restore(&desk, &copy).expect("restore");

    let laptop = started_again(laptop);
    writes(&laptop, "plan.txt", "by the laptop");
    writes(&laptop, "new.txt", "added");
    laptop.store.remove_file("gone.txt").expect("remove");
    export(&laptop, &copy).expect("refresh");
    drop(laptop);

    writes(&desk, "plan.txt", "by the desk");
    writes(&desk, "gone.txt", "kept by the desk");
    desk.store.flush_segment().expect("flush").expect("sealed");
    for _ in 0..2 {
        let moved = export_with(&desk, &copy, true, &|_| false).expect("refresh");
        assert_eq!((moved.waiting, moved.pruned), (3, 0), "{moved:?}");
    }

    let node = rebuilt(base.path(), "node", &words);
    let mut before = Vec::new();
    for _ in 0..2 {
        restore(&node, &copy).expect("restore");
        let all = holds(&node);
        let mut contents: Vec<_> = all.iter().map(|(_, holds)| holds.as_str()).collect();
        contents.sort_unstable();
        assert_eq!(
            contents,
            ["added", "by the desk", "by the laptop", "kept by the desk"],
        );
        assert_eq!(
            reads(&node, "gone.txt").as_deref(),
            Some("kept by the desk")
        );
        assert!(before.is_empty() || before == all);
        before = all;
    }
    // Taken in there, they are on the drive in a log like the rest.
    let moved = export(&node, &copy).expect("refresh");
    assert_eq!(moved.waiting, 0, "{moved:?}");
}

/// The list of what waited is damaged on the drive, or the content of one of its
/// files is: the restore brings the rest back, keeps the version that opens, and
/// says so. Sabotages: refuse the whole copy; or put a file that does not open in
/// the place of one that does.
#[test]
fn red_team_a_damaged_list_of_what_waited_costs_what_was_in_it_alone() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let copy = base.path().join("drawer");
    export(&laptop, &copy).expect("first copy");
    let laptop = started_again(laptop);
    let entry = laptop.store.write_file("plan.txt", b"the plan, edited");
    let chunk = entry.expect("write").chunks[0].to_hex();
    export(&laptop, &copy).expect("refresh");

    std::fs::write(copy.join("chunks").join(chunk), b"spoilt").expect("damage");
    let node = rebuilt(base.path(), "spoilt", &words);
    let (moved, report) = restore(&node, &copy).expect("restore");
    assert_eq!((moved.waiting, moved.not_brought), (0, 1), "{moved:?}");
    assert_eq!(reads(&node, "plan.txt").as_deref(), Some("the plan"));
    let summary = restore_summary(&moved, &report, "the drawer");
    assert!(summary.contains("1 changes are not"), "{summary}");

    let list = copy.join(super::WAITING);
    let good = std::fs::read(&list).expect("the list");
    std::fs::write(&list, &good[..good.len() / 2]).expect("damage");
    let node = rebuilt(base.path(), "cut", &words);
    let (moved, report) = restore(&node, &copy).expect("restore");
    assert!(moved.waiting_unread, "{moved:?}");
    assert_eq!(reads(&node, "plan.txt").as_deref(), Some("the plan"));
    let summary = restore_summary(&moved, &report, "the drawer");
    assert!(summary.contains("is damaged"), "{summary}");
}

/// What is written is sealed at once: the log was compared.
fn compared(node: &Node) {
    let nas = DeviceKeys::generate().expect("keys").device_id();
    node.store.note_log_compared(nas, true).expect("met");
}

/// The one computer of an account is put back to an older image, edits files that
/// the part of its log the image lacks has too, under the same numbers, backs up
/// and dies. The drive has that log and what waited: each edit comes back beside
/// the version it never saw, one of a file deleted there comes back, one made
/// alike is one file. The same once a machine that has the whole log refreshed
/// the drive, and at a second restore. Sabotages: take what waited for known by
/// its numbers alone; or put it in the place of what it never saw.
#[test]
fn red_team_what_waited_on_a_disk_put_back_comes_back_beside_the_log_it_lacked() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    writes(&laptop, "late.txt", "at first");
    writes(&laptop, "same.txt", "at first");
    compared(&laptop);
    laptop.store.flush_segment().expect("flush");
    let (home, image) = (laptop.home.clone(), base.path().join("image"));
    drop(laptop);
    crate::drive_commands::copy_tree(&home, &image).expect("copy");

    let laptop = Node::open(&home, PASSPHRASE).expect("open");
    compared(&laptop);
    writes(&laptop, "late.txt", "late, in the log");
    writes(&laptop, "same.txt", "the same");
    writes(&laptop, "other.txt", "in the log alone");
    writes(&laptop, "plan.txt", "plan, in the log");
    laptop.store.remove_file("gone.txt").expect("remove");
    laptop.store.flush_segment().expect("flush").expect("log");
    let copy = base.path().join("drawer");
    export(&laptop, &copy).expect("copy");
    drop(laptop);
    let desk = rebuilt(base.path(), "desk", &words);
    restore(&desk, &copy).expect("restore");

    let laptop = Node::open(&image, PASSPHRASE).expect("open");
    assert!(laptop.store.log_waits().expect("read"));
    writes(&laptop, "plan.txt", "plan, on the image");
    writes(&laptop, "gone.txt", "gone, on the image");
    writes(&laptop, "same.txt", "the same");
    for draft in 0..4 {
        writes(&laptop, "draft.txt", &format!("draft {draft}"));
    }
    writes(&laptop, "late.txt", "late, on the image");
    let moved = export(&laptop, &copy).expect("refresh");
    assert_eq!(moved.waiting, 5, "{moved:?}");
    drop(laptop);

    let mut all = [
        "draft 3",
        "gone, on the image",
        "in the log alone",
        "late, in the log",
        "late, on the image",
        "plan, in the log",
        "plan, on the image",
        "the same",
    ];
    all.sort_unstable();
    for name in ["node", "after the desk"] {
        let node = rebuilt(base.path(), name, &words);
        for time in ["once", "again"] {
            restore(&node, &copy).expect("restore");
            let mut contents: Vec<_> = holds(&node).into_iter().map(|one| one.1).collect();
            contents.sort_unstable();
            assert_eq!(contents, all, "{name}, {time}");
        }
        assert_eq!(
            export(&node, &base.path().join(format!("of {name}")))
                .expect("copy")
                .waiting,
            0
        );
        for _ in 0..2 {
            let moved = export_with(&desk, &copy, true, &|_| false).expect("refresh");
            // One made alike in the same second is in the log.
            assert!(moved.waiting >= 4 && moved.pruned == 0, "{moved:?}");
        }
    }
}

/// A computer that is put back to the same image twice wrote a drive each time,
/// under the same numbers, one drive or two: both edits come back, once each.
/// Sabotage: take what waited for known by a version that has its numbers from
/// the other time.
#[test]
fn red_team_what_waited_on_one_image_twice_comes_back_twice() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let (home, image) = (laptop.home.clone(), base.path().join("image"));
    let [both, first, second] = ["both", "first", "second"].map(|name| base.path().join(name));
    drop(laptop);
    crate::drive_commands::copy_tree(&home, &image).expect("copy");
    let times = [
        (&home, "the first time", &first),
        (&image, "the second time", &second),
    ];
    for (home, holds, alone) in times {
        let laptop = Node::open(home, PASSPHRASE).expect("open");
        writes(&laptop, "plan.txt", holds);
        export(&laptop, &both).expect("copy");
        export(&laptop, alone).expect("copy");
    }
    for (name, drives) in [("one", vec![&both]), ("two", vec![&first, &second])] {
        let node = rebuilt(base.path(), name, &words);
        for _ in 0..2 {
            for drive in &drives {
                restore(&node, drive).expect("restore");
            }
            let mut contents: Vec<_> = holds(&node).into_iter().map(|one| one.1).collect();
            contents.sort_unstable();
            assert_eq!(
                contents,
                ["deleted later", "the first time", "the second time"],
                "{name}"
            );
        }
    }
}

/// What waited on a disk put back is on the drive, and then goes on after the log
/// the disk lacked, under other numbers, and is edited again: it is the same
/// change, not one more to keep. Sabotage: look for it by its numbers alone.
#[test]
fn red_team_what_waited_and_was_numbered_again_is_not_listed_twice() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let (home, image) = (laptop.home.clone(), base.path().join("image"));
    let copy = base.path().join("drawer");
    drop(laptop);
    crate::drive_commands::copy_tree(&home, &image).expect("copy");
    let laptop = Node::open(&home, PASSPHRASE).expect("open");
    compared(&laptop);
    writes(&laptop, "plan.txt", "in the log");
    laptop.store.flush_segment().expect("flush").expect("log");
    export(&laptop, &copy).expect("copy");
    let log = laptop.store.segments().expect("log");
    drop(laptop);

    let laptop = Node::open(&image, PASSPHRASE).expect("open");
    writes(&laptop, "plan.txt", "on the image");
    assert_eq!(export(&laptop, &copy).expect("copy").waiting, 1);
    assert!(laptop.store.take_own_log(&log[1..]).expect("take"));
    writes(&laptop, "plan.txt", "on the image, edited");
    // The version of the log, beside, and the last one written here.
    assert_eq!(export(&laptop, &copy).expect("copy").waiting, 2);
    let node = rebuilt(base.path(), "node", &words);
    restore(&node, &copy).expect("restore");
    let mut contents: Vec<_> = holds(&node).into_iter().map(|one| one.1).collect();
    contents.sort_unstable();
    assert_eq!(
        contents,
        ["deleted later", "in the log", "on the image, edited"]
    );
}

/// The list of what waited on a machine that died cannot be read the one time
/// another refreshes the drive: it stays, whatever that machine puts in its
/// place, nothing is pruned, and it is said. Read again, it is in the copy like
/// before, and what it names comes back. Sabotages: leave nothing of it; or
/// prune all the same.
#[test]
fn red_team_a_list_of_what_waited_that_cannot_be_read_stays_on_the_drive() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let copy = base.path().join("drawer");
    export(&laptop, &copy).expect("first copy");
    let desk = rebuilt(base.path(), "desk", &words);
    restore(&desk, &copy).expect("restore");
    let laptop = started_again(laptop);
    writes(&laptop, "new.txt", "by the laptop");
    export(&laptop, &copy).expect("refresh");
    drop(laptop);

    let list = copy.join(super::WAITING);
    let good = std::fs::read(&list).expect("the list");
    let cut = &good[..good.len() / 2];
    std::fs::write(&list, cut).expect("cut");
    silent(&desk);
    let desk = started_again(desk);
    let refresh = || export_with(&desk, &copy, true, &|_| false).expect("refresh");
    // With nothing of its own to list, then with something.
    for own in 0..2 {
        let moved = refresh();
        assert_eq!((moved.waiting, moved.pruned), (own, 0), "{moved:?}");
        let summary = export_summary(&moved, "the drawer");
        assert!(summary.contains("cannot be read"), "{summary}");
        writes(&desk, "desk.txt", "by the desk");
    }
    let aside = copy.join("waiting.damaged");
    assert_eq!(std::fs::read(&aside).expect("the list"), cut);
    let node = rebuilt(base.path(), "early", &words);
    assert!(restore(&node, &copy).expect("restore").0.waiting_unread);

    std::fs::write(&aside, &good).expect("read again");
    let node = rebuilt(base.path(), "node", &words);
    restore(&node, &copy).expect("restore");
    assert_eq!(reads(&node, "new.txt").as_deref(), Some("by the laptop"));
    let moved = refresh();
    assert_eq!((moved.waiting, moved.waiting_unread), (2, false));
    assert!(!aside.exists());
    let node = rebuilt(base.path(), "late", &words);
    restore(&node, &copy).expect("restore");
    assert_eq!(reads(&node, "new.txt").as_deref(), Some("by the laptop"));
    assert_eq!(reads(&node, "desk.txt").as_deref(), Some("by the desk"));
}

/// THE LOSS: a machine that let go of a file refreshes the drive that has it:
/// not a word said it was missing, and `--prune` took the drive's copy, of a
/// file the account still has. Sabotage: `write_chunks` without
/// `chunks_not_held`; or without reading the drive's.
#[test]
fn red_team_a_backup_from_a_machine_that_freed_a_file_keeps_the_drives_copy() {
    let base = tempfile::tempdir().expect("temp dir");
    let (laptop, words) = laptop(base.path());
    let copy = base.path().join("drawer");
    export(&laptop, &copy).expect("first copy");
    let chunks = laptop.store.stat("plan.txt").expect("read").expect("there");
    let chunks = chunks.chunks;
    for _ in 0..2 {
        let other = DeviceKeys::generate().expect("keys").device_id();
        laptop.store.admit_member(&other, false).expect("member");
        laptop.store.record_holders(&chunks, &other).expect("holds");
        laptop.store.note_audit(&other, true).expect("proved");
        let now = itsanas_store::index::now_unix();
        laptop.store.note_seen_at(&other, now).expect("seen");
    }
    let now = itsanas_store::index::now_unix();
    let released = laptop.store.release("plan.txt", now).expect("release");
    assert!(
        matches!(released, itsanas_store::Release::Gone(_)),
        "{released:?}"
    );
    laptop
        .store
        .collect_garbage(std::time::Duration::ZERO)
        .expect("collect");
    let moved = export_with(&laptop, &copy, true, &|_| false).expect("refresh");
    assert_eq!((moved.pruned, moved.left_out), (0, 0), "{moved:?}");
    let node = rebuilt(base.path(), "node", &words);
    restore(&node, &copy).expect("restore");
    assert_eq!(reads(&node, "plan.txt").as_deref(), Some("the plan"));

    // A new drive has none of it, and says so.
    let new = base.path().join("new");
    let moved = export(&laptop, &new).expect("second copy");
    assert_eq!(moved.left_out, chunks.len(), "{moved:?}");

    // Nor is one spoilt on the drive said to be there.
    let spoilt = copy.join("chunks").join(chunks[0].to_hex());
    std::fs::write(&spoilt, b"").expect("spoilt");
    let moved = export(&laptop, &copy).expect("refresh");
    assert_eq!(moved.left_out, 1, "{moved:?}");
}
