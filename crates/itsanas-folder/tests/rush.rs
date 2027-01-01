//! Many files changed at once: held, answered, or let through.

use std::path::Path;

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_folder::{Answer, CHANGES_ALWAYS_ALLOWED, Folder, Held, Undoing};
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

/// A folder of `count` files known to the account, and its `Folder` kept
/// between passes as the daemon keeps it.
fn full_folder(count: usize) -> Node {
    let node = node(1);
    for n in 0..count {
        write_disk(
            node.folder.root(),
            &format!("photos/{n}.jpg"),
            format!("photo {n}").as_bytes(),
        );
    }
    let pass = node.folder.reconcile(&node.store, false);
    pass.expect("first pass");
    node
}

/// A program that rewrites a folder is stopped before the account follows it,
/// even when each pass meets a few files, and nothing goes on until a person
/// answers. Sabotages: `recent` forgets the passes before; `hold` never
/// holds; a file held is taken in all the same.
#[test]
fn red_team_a_folder_rewritten_little_by_little_is_held() {
    let node = full_folder(60);
    let rewrite = |from: usize, to: usize| {
        for n in from..to {
            write_disk(
                node.folder.root(),
                &format!("photos/{n}.jpg"),
                format!("scrambled {n}").as_bytes(),
            );
        }
        node.folder.reconcile(&node.store, false).expect("pass")
    };
    let kept = |n: usize| {
        let content = node.store.read_file(&format!("photos/{n}.jpg"));
        content.expect("read").expect("there") == format!("photo {n}").as_bytes()
    };
    assert_eq!(rewrite(0, 9).held_changes, 0);
    assert_eq!(rewrite(9, 18).held_changes, 0);
    let third = rewrite(18, 27);
    assert_eq!((third.held_changes, third.imported.len()), (9, 0));
    rewrite(27, 40);
    assert!((18..60).all(kept), "sent all the same");
    let held = Held::read(node.store.root()).expect("said");
    assert_eq!((held.rewritten.len(), held.sent.len()), (22, 18));
    assert!(held.since <= itsanas_store::now_unix());

    // Started again, the program still waits for the answer.
    let again = Folder::open(node.folder.root()).expect("open");
    let pass = again.reconcile(&node.store, false).expect("pass");
    assert_eq!(pass.held_changes, 22);

    Held::answer(node.store.root(), Answer::Apply).expect("answer");
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!((pass.held_changes, pass.imported.len()), (0, 22));
    assert_eq!(Held::read(node.store.root()), None);
    // And what the person goes on doing is not asked about again.
    assert_eq!(rewrite(40, 60).imported.len(), 20);
}

/// Files replaced by others named after them are the same thing, and neither
/// the old name goes nor the new one comes. Sabotage: `made_from` finds none.
#[test]
fn red_team_files_replaced_under_a_longer_name_are_held() {
    let node = full_folder(60);
    for n in 0..25 {
        std::fs::remove_file(node.folder.root().join(format!("photos/{n}.jpg"))).expect("remove");
        write_disk(
            node.folder.root(),
            &format!("photos/{n}.jpg.id-7.locked"),
            b"scrambled",
        );
        // A second file beside each: only the name tells it was made too.
        write_disk(
            node.folder.root(),
            &format!("photos/{n}.jpg.id-7.key"),
            b"wrapped",
        );
    }
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!(pass.held_changes, 25);
    assert!(pass.imported.is_empty() && pass.removed_from_store.is_empty());
}

fn scramble(node: &Node, from: usize, to: usize) {
    for n in from..to {
        let content = format!("scrambled {n}");
        write_disk(
            node.folder.root(),
            &format!("photos/{n}.jpg"),
            content.as_bytes(),
        );
    }
}

fn replace(node: &Node, from: usize, to: usize, name: impl Fn(usize) -> String) {
    for n in from..to {
        std::fs::remove_file(node.folder.root().join(format!("photos/{n}.jpg"))).expect("remove");
        let content = format!("scrambled {n}");
        write_disk(
            node.folder.root(),
            &format!("photos/{}", name(n)),
            content.as_bytes(),
        );
    }
}

/// Files replaced a few at a time under another name, whatever it is, are
/// counted from one pass to the next, a restart between two included.
/// Sabotages: `replaced` pairs only names made from the old one; what was
/// counted is not read back from the disk.
#[test]
fn red_team_files_replaced_a_few_at_a_time_are_held() {
    let names: [fn(usize) -> String; 3] = [
        |n| format!("{n}.jpg.locked"),
        |n| format!("{n}.locked"),
        |n| format!("x{}", n * 7919),
    ];
    for name in names {
        let node = full_folder(60);
        let mut held = 0;
        for pass in 0..4 {
            replace(&node, pass * 8, pass * 8 + 8, name);
            let again = Folder::open(node.folder.root()).expect("open");
            let pass = again.reconcile(&node.store, false).expect("pass");
            held = pass.held_changes;
        }
        assert!(held >= 8, "{}: {held} held", name(1));
        let said = Held::read(node.store.root()).expect("said");
        assert_eq!((said.changed(), said.made.len()), (32, 32));
        assert!(node.store.stat("photos/30.jpg").expect("stat").is_some());
    }
}

/// What is held stays held whatever else comes: a folder that grows makes the
/// share of it smaller, and nobody answered. Sabotage: the share is looked at
/// again once something is held.
#[test]
fn red_team_files_added_do_not_let_go_of_what_is_held() {
    let node = full_folder(60);
    scramble(&node, 0, 25);
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!(pass.held_changes, 25);
    for n in 0..90 {
        write_disk(node.folder.root(), &format!("new/{n}"), b"new");
    }
    for _ in 0..2 {
        let pass = node.folder.reconcile(&node.store, false).expect("pass");
        assert_eq!(pass.held_changes, 25);
    }
}

/// A rewrite that keeps size and date is found by a deep pass alone, and held
/// there as any other. Sabotage: `differing` finds nothing.
#[test]
fn red_team_a_deep_pass_holds_a_rewrite_that_kept_its_dates() {
    let node = full_folder(60);
    for n in 0..30 {
        let path = node.folder.root().join(format!("photos/{n}.jpg"));
        let dated = std::fs::metadata(&path).expect("there").modified();
        std::fs::write(&path, format!("PHOTO {n}")).expect("write");
        let file = std::fs::File::options().write(true).open(&path);
        let file = file.expect("open");
        file.set_modified(dated.expect("date")).expect("date");
    }
    let pass = node.folder.reconcile(&node.store, true).expect("pass");
    assert_eq!((pass.held_changes, pass.imported.len()), (30, 0));
    let kept = node.store.read_file("photos/3.jpg").expect("read");
    assert_eq!(kept.as_deref(), Some(&b"photo 3"[..]));
}

/// Asked to put files back, a pass that did not write down when to go back to
/// takes nothing in, and the answer stays; one that did does, and what went is
/// on the disk again even where a delete frees the machine alone. Sabotages:
/// `covers` always says yes; `before_undo` leaves the files that went.
#[test]
fn red_team_an_undo_takes_nothing_in_before_its_time_is_written_down() {
    let node = full_folder(60);
    let rules = itsanas_store::deletion::Rules {
        mode: itsanas_store::deletion::Mode::Local,
        ..itsanas_store::deletion::Rules::default()
    };
    itsanas_store::deletion::set_rules_known(&node.store, Some(&rules)).expect("rules");
    scramble(&node, 0, 25);
    for n in 30..34 {
        std::fs::remove_file(node.folder.root().join(format!("photos/{n}.jpg"))).expect("remove");
    }
    let root = node.store.root();
    node.folder.reconcile(&node.store, false).expect("pass");
    assert!(Held::answer(root, Answer::Undo).expect("answer"));
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!((pass.held_changes, pass.imported.len()), (25, 0));
    let held = Held::read(root).expect("held");
    assert_eq!(held.answer, Some(Answer::Undo), "the answer was lost");

    let now = itsanas_store::now_unix();
    let undoing = Undoing::begin(root, now).expect("begin").expect("asked");
    assert_eq!(undoing.paths.len(), 29);
    // Asked again after a pass that did not end, the time stays the first.
    let later = Undoing::begin(root, now + 90)
        .expect("begin")
        .expect("asked");
    assert_eq!(later.paths, undoing.paths);
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!((pass.held_changes, pass.imported.len()), (0, 25));
    let back = read_disk(node.folder.root(), "photos/31.jpg");
    assert_eq!(back.as_deref(), Some(&b"photo 31"[..]));
}

/// A machine that backs up a program's data has all of it rewritten every
/// night, and nobody to ask. Sabotage: `hold_changes` is not looked at.
#[test]
fn a_program_s_folder_rewritten_whole_is_not_held() {
    let node = full_folder(60);
    node.folder.hold_changes(false);
    scramble(&node, 0, 60);
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!((pass.held_changes, pass.imported.len()), (0, 60));
}

/// Dates that changed alone, a few files edited, and many files moved are no
/// such thing. Sabotage: the files are not read before anybody is asked.
#[test]
fn red_team_ordinary_work_on_many_files_is_not_held() {
    let node = full_folder(60);
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for n in 0..60 {
        let path = node.folder.root().join(format!("photos/{n}.jpg"));
        let file = std::fs::File::options()
            .write(true)
            .open(path)
            .expect("open");
        file.set_modified(old).expect("date");
    }
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert!(!pass.held_anything(), "dates alone: {pass:?}");
    for n in 0..CHANGES_ALWAYS_ALLOWED {
        write_disk(
            node.folder.root(),
            &format!("photos/{n}.jpg"),
            b"edited by hand",
        );
    }
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!(pass.imported.len(), CHANGES_ALWAYS_ALLOWED);
    for n in 30..55 {
        let from = node.folder.root().join(format!("photos/{n}.jpg"));
        std::fs::rename(from, node.folder.root().join(format!("photos/new-{n}.jpg")))
            .expect("move");
    }
    let pass = node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!((pass.held_anything(), pass.renamed_here.len()), (false, 25));
}

/// Files the account has under a name a scan leaves out are not on the list
/// of what is on disk, and they are there: counted as gone, they held every
/// delete of the folder until somebody confirmed it. Sabotage: drop the
/// `is_ignored` filter in `hold`.
#[test]
fn names_a_scan_leaves_out_do_not_read_as_files_gone() {
    let node = node(0x62);
    for name in ["1", "2", "3", "4", "5", "6"] {
        let path = format!("down/{name}.partial");
        node.store.write_file(&path, b"kept before").unwrap();
    }
    node.store.write_file("gone.txt", b"x").unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    std::fs::remove_file(node.folder.root().join("gone.txt")).unwrap();

    let report = node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(report.held_deletions, 0, "{report:?}");
    assert_eq!(report.removed_from_store, vec!["gone.txt"]);
}

/// Audit, 2026-12-23: a delete from the page or a command, on a machine that
/// deletes everywhere and asks first, waits for a yes; the pass that follows
/// found the plain copy still there, took it for one put back by hand, and the
/// delete was gone from the list. Sabotage: `still_to_go` answers false.
#[test]
fn red_team_a_delete_waiting_for_a_yes_is_not_undone_by_the_next_pass() {
    use itsanas_store::{Vault, deletion, trash};
    let node = node(0x62);
    let root = node.folder.root();
    let vault = Vault::open(root.with_file_name("vault")).unwrap();
    let rules = deletion::Rules {
        mode: deletion::Mode::Direct,
        ask_auth: true,
        ..deletion::Rules::default()
    };
    deletion::set_rules_known(&node.store, Some(&rules)).unwrap();
    for name in ["gone.txt", "edited.txt", "by-hand.txt"] {
        write_disk(root, name, b"here");
    }
    node.folder.reconcile(&node.store, false).unwrap();
    let named = ["gone.txt", "edited.txt"].map(str::to_owned);
    let became = trash::delete_many(&node.store, &vault, &named, 1_000).unwrap();
    assert_eq!(became, vec![trash::Deleted::Waiting; 2]);
    write_disk(root, "edited.txt", b"edited before the pass");
    std::fs::remove_file(root.join("by-hand.txt")).unwrap();
    for _ in 0..2 {
        node.folder.reconcile(&node.store, false).unwrap();
    }
    assert_eq!(read_disk(root, "gone.txt"), None, "the delete was undone");
    let waiting = || {
        trash::list(node.store.root())
            .into_keys()
            .collect::<Vec<_>>()
    };
    assert_eq!(waiting(), ["by-hand.txt", "gone.txt"]);
    assert!(node.store.stat("gone.txt").unwrap().is_some());

    // Deleted in the folder, then the same file put back there: kept again.
    write_disk(root, "by-hand.txt", b"here");
    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(
        read_disk(root, "by-hand.txt").as_deref(),
        Some(&b"here"[..])
    );
    assert_eq!(waiting(), ["gone.txt"]);
}

/// Second audit, 2026-12-26: a delete waiting for a yes was kept by name alone.
/// Another file written at that name since showed nowhere on this machine, and
/// the yes, said of the old one, deleted the new one everywhere. Sabotage:
/// `take_out_changed` takes nothing out.
#[test]
fn red_team_a_new_file_is_not_hidden_by_the_delete_of_the_one_before() {
    use itsanas_store::{deletion, trash};
    let node = node(0x63);
    let root = node.folder.root();
    let rules = deletion::Rules {
        mode: deletion::Mode::Direct,
        ask_auth: true,
        ..deletion::Rules::default()
    };
    deletion::set_rules_known(&node.store, Some(&rules)).unwrap();
    for name in ["report.docx", "same.txt"] {
        write_disk(root, name, b"the first");
    }
    node.folder.reconcile(&node.store, false).unwrap();
    for name in ["report.docx", "same.txt"] {
        std::fs::remove_file(root.join(name)).unwrap();
    }
    node.folder.reconcile(&node.store, false).unwrap();
    assert_eq!(trash::list(node.store.root()).len(), 2);

    // As a round leaves it: another machine's file, at the same name.
    node.store.write_file("report.docx", b"another").unwrap();
    node.folder.reconcile(&node.store, false).unwrap();
    let waiting: Vec<String> = trash::list(node.store.root()).into_keys().collect();
    assert_eq!(waiting, ["same.txt"]);
    assert_eq!(
        read_disk(root, "report.docx").as_deref(),
        Some(&b"another"[..])
    );
}

/// A folder emptied to make room on this computer: once the person says so, no
/// file leaves the account, none comes back here, and the next passes ask
/// nothing. What is always kept here is written back, and a file deleted after
/// the answer is an ordinary delete. Sabotages: read the files gone as deletes;
/// clear the ledger without the record.
#[test]
fn red_team_files_taken_off_this_machine_alone_stay_in_the_account() {
    let node = full_folder(60);
    let root = node.store.root().to_owned();
    let all: Vec<String> = (0..60).map(|n| format!("photos/{n}.jpg")).collect();
    itsanas_store::always::add(&root, &all[0]).expect("always");
    for path in &all[..50] {
        std::fs::remove_file(node.folder.root().join(path)).expect("remove");
    }
    let pass = || node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!(pass().held_deletions, 50);
    assert!(Held::answer(&root, Answer::OnlyHere).expect("answer"));
    assert_eq!(
        Held::read(&root).expect("held").answer,
        Some(Answer::OnlyHere)
    );
    // An older version started again on this does not take it for another answer.
    let written = std::fs::read_to_string(root.join("held-changes")).expect("read");
    assert!(!written.contains("answer "), "{written}");
    // One more goes between the answer and the pass.
    std::fs::remove_file(node.folder.root().join(&all[50])).expect("remove");

    for _ in 0..2 {
        let pass = pass();
        assert_eq!(pass.held_deletions, 0);
        assert!(pass.removed_from_store.is_empty(), "{pass:?}");
    }
    assert_eq!(Held::read(&root), None);
    for path in &all {
        assert!(node.store.stat(path).expect("stat").is_some(), "{path}");
    }
    let here = |n: usize| node.folder.root().join(&all[n]).exists();
    assert!(here(0), "always kept here, and not written back");
    assert!(!(1..=50).any(here), "written back into the folder");
    assert!((51..60).all(here));
    assert_eq!(itsanas_store::freed::list(&root).len(), 50);

    std::fs::remove_file(node.folder.root().join(&all[55])).expect("remove");
    assert_eq!(pass().removed_from_store, [all[55].clone()]);
}

/// A program that starts on the files left, once the person has answered about
/// those gone, is held like any other. Sabotage: hold nothing in that pass.
#[test]
fn red_team_a_rush_that_follows_that_answer_is_held() {
    let node = full_folder(100);
    for n in 0..60 {
        let path = node.folder.root().join(format!("photos/{n}.jpg"));
        std::fs::remove_file(path).expect("remove");
    }
    let pass = || node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!(pass().held_deletions, 60);
    assert!(Held::answer(node.store.root(), Answer::OnlyHere).expect("answer"));
    scramble(&node, 60, 90);
    let pass = pass();
    assert_eq!((pass.held_changes, pass.held_deletions), (30, 0));
    assert!(pass.imported.is_empty() && pass.removed_from_store.is_empty());
}

/// Files rewritten are not "taken off this machine": that answer is refused
/// while any waits, and the hold stands. Sabotage: take it.
#[test]
fn red_team_rewritten_files_are_not_answered_as_taken_off_this_machine() {
    let node = full_folder(60);
    scramble(&node, 0, 30);
    for n in 30..50 {
        let path = node.folder.root().join(format!("photos/{n}.jpg"));
        std::fs::remove_file(path).expect("remove");
    }
    let pass = || node.folder.reconcile(&node.store, false).expect("pass");
    assert_eq!(pass().held_changes, 30);
    assert!(!Held::answer(node.store.root(), Answer::OnlyHere).expect("answer"));
    // Nor are they deleted files: somebody asked about those alone.
    assert!(!Held::delete_gone(node.store.root()).expect("answer"));
    assert_eq!(pass().held_changes, 30);
    assert!(itsanas_store::freed::list(node.store.root()).is_empty());
}

/// The folder was emptied with everything in it, the marker too: an ordinary
/// pass takes it for a disk that is not mounted, and the command and the
/// answer that say otherwise get past that without a delete. Sabotage: refuse
/// them as any other pass.
#[test]
fn red_team_a_folder_emptied_whole_can_be_said_to_be_so_here_alone() {
    for answered in [false, true] {
        let node = full_folder(60);
        let root = node.store.root().to_owned();
        if answered {
            std::fs::remove_dir_all(node.folder.root().join("photos")).expect("remove");
            node.folder.reconcile(&node.store, false).expect("pass");
            assert!(Held::answer(&root, Answer::OnlyHere).expect("answer"));
        }
        std::fs::remove_dir_all(node.folder.root()).expect("remove");
        std::fs::create_dir(node.folder.root()).expect("an empty one");
        let pass = if answered {
            node.folder.reconcile(&node.store, false)
        } else {
            let refused = node.folder.reconcile(&node.store, false);
            let refused = refused.expect_err("taken for the folder").to_string();
            assert!(refused.contains("--only-here"), "{refused}");
            node.folder.reconcile_only_here(&node.store)
        };
        let pass = pass.expect("pass");
        assert!(pass.removed_from_store.is_empty(), "{pass:?}");
        assert_eq!(itsanas_store::freed::list(&root).len(), 60);
        assert_eq!(node.store.list().expect("list").len(), 60);
        let pass = node.folder.reconcile(&node.store, false).expect("pass");
        assert!(pass.removed_from_store.is_empty() && pass.held_deletions == 0);
    }
}
