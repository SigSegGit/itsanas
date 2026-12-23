//! What another account wrote, in a synced folder whose disk has its own ideas.

use std::collections::BTreeSet;

use itsanas_folder::Folder as Synced;

use super::*;

fn contents(machine: &Machine, place: &str) -> BTreeSet<String> {
    machine.shows(place).into_values().collect()
}

/// Two files whose names differ by case only are one name on Windows and on a
/// Mac: the disk has one of them, the account both, and the other side loses
/// neither.
#[test]
fn red_team_two_names_that_differ_by_case_both_stay() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    alice.write("photos/IMG.JPG", b"one");
    alice.write("photos/img.jpg", b"two");
    let (_, taken) = shared(&alice, &bob, true);
    let disk = Synced::open(bob.dir.path().join("synced")).expect("folder");
    for _ in 0..3 {
        bob.takes_from(&alice);
        disk.reconcile(&bob.node.store, true).expect("reconcile");
        assert_eq!(bob.shows(&taken.folder), alice.shows(FOLDER));
        alice.takes_from(&bob);
        assert_eq!(alice.shows(FOLDER).len(), 2);
    }
    let first = "photos/IMG.JPG";
    let here = alice.node.store.read_file(first).expect("read");
    assert_eq!(here.as_deref(), Some(b"one".as_slice()));
}

/// A file edited in the synced folder and not read yet when the other side's
/// newer one comes: both are kept, on both sides.
#[test]
fn red_team_an_edit_on_the_disk_not_read_yet_survives_what_comes() {
    let (alice, bob) = (machine(1, 11), machine(2, 21));
    alice.write("photos/x.txt", b"first");
    let (_, taken) = shared(&alice, &bob, true);
    bob.takes_from(&alice);
    let disk = Synced::open(bob.dir.path().join("synced")).expect("folder");
    disk.reconcile(&bob.node.store, true).expect("reconcile");
    let there = bob.dir.path().join("synced").join(&taken.folder);
    std::fs::write(there.join("x.txt"), b"typed on the disk").expect("edit");
    alice.write("photos/x.txt", b"from alice");
    assert!(bob.takes_from(&alice).changed());
    let both = BTreeSet::from(["typed on the disk", "from alice"].map(str::to_owned));
    let began = Instant::now();
    // A file written a moment ago is left for the next pass.
    while contents(&bob, &taken.folder) != both {
        assert!(began.elapsed() < Duration::from_secs(30), "one is lost");
        disk.reconcile(&bob.node.store, true).expect("reconcile");
        std::thread::sleep(Duration::from_millis(200));
    }
    alice.takes_from(&bob);
    assert_eq!(contents(&alice, FOLDER), both);
}
