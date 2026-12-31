//! What a person asked to have here always, whatever the limit.

use itsanas_policy::keeping::Keeping;

use super::{machine, note_a_second_holder, sync, tight};
use itsanas_crypto::MasterSecret;

/// A folder asked for on a train is there, over the limit and against its
/// order, and what comes into it later too; no longer asked for, it goes as
/// the limit says. Sabotage: rank it with the other files.
#[test]
fn a_folder_always_here_comes_whatever_the_limit_and_leaves_with_it() {
    let master = MasterSecret::from_bytes([0x71; 32]);
    let big = machine(&master, 90);
    let small = machine(&master, 91);
    let write = |path: &str, size: usize, byte: u8| {
        big.store
            .write_file(path, &vec![byte; size])
            .expect("write");
        big.store.flush_segment().expect("flush");
    };
    let here = |path: &str| small.store.read_file(path).expect("read").is_some();
    write("Trip/film.bin", 400 * 1024, 1);
    write("small.bin", 100 * 1024, 2);

    sync(&small, &big, &tight());
    assert!(here("small.bin") && !here("Trip/film.bin"));

    itsanas_store::always::add(small.store.root(), "Trip").expect("always");
    write("Trip/ticket.bin", 1024, 3);
    sync(&small, &big, &tight());
    assert!(
        here("Trip/film.bin") && here("Trip/ticket.bin"),
        "a folder kept for the train is not on this machine"
    );
}

/// With no limit too, what was freed here before its folder was asked for
/// comes back. Sabotage: leave it on the list of what was freed.
#[test]
fn a_file_freed_before_its_folder_was_always_here_comes_back() {
    let master = MasterSecret::from_bytes([0x72; 32]);
    let big = machine(&master, 92);
    let small = machine(&master, 93);
    big.store
        .write_file("Trip/map.bin", &[7; 4096])
        .expect("write");
    big.store.flush_segment().expect("flush");
    let here = || {
        small
            .store
            .read_file("Trip/map.bin")
            .expect("read")
            .is_some()
    };
    sync(&small, &big, &Keeping::everything());
    assert!(here(), "it never came");
    itsanas_store::freed::add(small.store.root(), "Trip/map.bin").expect("freed");
    note_a_second_holder(&small, &big);
    assert_eq!(sync(&small, &big, &Keeping::everything()).released, 1);
    sync(&small, &big, &Keeping::everything());
    assert!(!here(), "a file freed by hand came back by itself");

    itsanas_store::always::add(small.store.root(), "Trip").expect("always");
    sync(&small, &big, &Keeping::everything());
    assert!(here(), "a file of a folder always here never came");
}

/// A folder kept always and renamed on another machine, twice before this one
/// hears of it, is kept under its new name whatever the limit; one that was
/// taken apart is kept nowhere else. Sabotage: do not follow; follow the first
/// file wherever it went.
#[test]
fn a_folder_always_here_is_still_here_when_another_machine_renames_it() {
    let master = MasterSecret::from_bytes([0x73; 32]);
    let big = machine(&master, 94);
    let small = machine(&master, 95);
    for (path, byte) in [
        ("Trip/film.bin", 1),
        ("Apart/one.bin", 2),
        ("Apart/two.bin", 3),
    ] {
        let bytes = vec![byte; 400 * 1024];
        big.store.write_file(path, &bytes).expect("write");
    }
    big.store.flush_segment().expect("flush");
    for folder in ["Trip", "Apart"] {
        itsanas_store::always::add(small.store.root(), folder).expect("always");
    }
    let here = |path: &str| small.store.read_file(path).expect("read").is_some();
    sync(&small, &big, &tight());
    assert!(here("Trip/film.bin") && here("Apart/one.bin"));

    let rename = |from: &str, to: &str| {
        itsanas_store::rename_known(&big.store, &big.vault, from, to).expect("rename");
        big.store.flush_segment().expect("flush");
    };
    rename("Trip", "Rome");
    rename("Rome", "Oslo");
    rename("Apart/one.bin", "here/one.bin");
    rename("Apart/two.bin", "there/two.bin");
    sync(&small, &big, &tight());
    note_a_second_holder(&small, &big);
    sync(&small, &big, &tight());
    let always = itsanas_store::always::list(small.store.root());
    assert_eq!(always.iter().collect::<Vec<_>>(), ["Apart", "Oslo"]);
    assert!(
        here("Oslo/film.bin"),
        "renamed elsewhere, it left this machine"
    );
}

/// Only the move that emptied a folder is followed, and only to a folder that
/// move made: its files sorted into one that had others do not bring those
/// here, a file renamed in it before or waiting in the trash hides nothing.
/// Sabotage: follow wherever it went; read the whole history; count the trash.
#[test]
fn a_folder_always_here_never_brings_what_it_was_sorted_into() {
    let master = MasterSecret::from_bytes([0x74; 32]);
    let big = machine(&master, 96);
    let small = machine(&master, 97);
    let paths = [
        "Photos/1.bin",
        "Trip/a.bin",
        "Used/a.bin",
        "Used/bad.bin",
        "Used/c.bin",
    ];
    for (path, byte) in paths.into_iter().zip(1_u8..) {
        let bytes = vec![byte; 400 * 1024];
        big.store.write_file(path, &bytes).expect("write");
    }
    for folder in ["Trip", "Used"] {
        itsanas_store::always::add(small.store.root(), folder).expect("always");
    }
    let renames = |from: &str, to: &str| {
        itsanas_store::rename_known(&big.store, &big.vault, from, to).expect("rename");
        big.store.flush_segment().expect("flush");
    };
    for (from, to) in [("a", "d"), ("d", "e"), ("e", "b")] {
        renames(&format!("Used/{from}.bin"), &format!("Used/{to}.bin"));
    }
    sync(&small, &big, &tight());

    let out = ["Trip/a.bin".to_owned()];
    itsanas_store::move_into(&big.store, &big.vault, &out, "Photos").expect("sort");
    let now = itsanas_store::now_unix();
    itsanas_store::deletion::trash_shared(&big.store, "Used/bad.bin", now, 30).expect("trash");
    // As the drive does: what waits in the trash stays where it was.
    let moves = ["b.bin", "c.bin"].map(|name| (format!("Used/{name}"), format!("Oslo/{name}")));
    itsanas_store::rename_over(&big.store, &big.vault, &moves).expect("rename");
    big.store.flush_segment().expect("flush");
    sync(&small, &big, &tight());
    note_a_second_holder(&small, &big);
    sync(&small, &big, &tight());

    let always = itsanas_store::always::list(small.store.root());
    assert_eq!(always.iter().collect::<Vec<_>>(), ["Oslo", "Trip"]);
    let here = |path: &str| small.store.read_file(path).expect("read").is_some();
    assert!(!here("Photos/1.bin"), "a folder nobody asked for came");
    assert!(
        here("Oslo/b.bin") && here("Oslo/c.bin"),
        "it left with its name"
    );

    // Renamed here into one that has files, each file is kept by itself.
    let root = big.store.root();
    itsanas_store::always::add(root, "Oslo").expect("always");
    renames("Oslo", "Photos");
    let always = itsanas_store::always::list(root);
    let kept: Vec<_> = always.iter().collect();
    assert_eq!(kept, ["Photos/b.bin", "Photos/c.bin"]);
}
