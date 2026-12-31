//! Convergence over the wire: concurrent edits meet, and one key image on
//! two disks stops writing instead of forking the log.

use super::*;

#[test]
fn concurrent_edits_on_two_machines_converge_over_a_socket() {
    // The same property the simulation proves, but through the real protocol,
    // so a bug in the transport that loses or reorders work would show up here.
    let laptop = node(&alice(), 22);
    let pi = node(&alice(), 23);

    // A shared starting point.
    laptop.store.write_file("doc.txt", b"base").unwrap();
    laptop.store.flush_segment().unwrap();

    with_server(&laptop, Pledge::gigabytes(1), |address| {
        let mut client = PeerClient::connect(address, &pi.device, pi.store.owner(), None).unwrap();
        session::round(&pi.store, &pi.vault, &mut client).unwrap();
    });
    assert_eq!(pi.store.read_file("doc.txt").unwrap().unwrap(), b"base");

    // Now both edit while apart.
    laptop.store.write_file("doc.txt", b"laptop edit").unwrap();
    laptop.store.flush_segment().unwrap();
    pi.store.write_file("doc.txt", b"pi edit").unwrap();
    pi.store.flush_segment().unwrap();

    // Two rounds: the first carries each side's work across, the second lets
    // the laptop see what the Pi pushed.
    with_server(&laptop, Pledge::gigabytes(1), |address| {
        let mut client = PeerClient::connect(address, &pi.device, pi.store.owner(), None).unwrap();
        session::round(&pi.store, &pi.vault, &mut client).unwrap();
        session::round(&pi.store, &pi.vault, &mut client).unwrap();
    });

    let pi_files = pi.store.list().unwrap();
    assert_eq!(
        pi_files.len(),
        2,
        "the Pi should hold both versions after a concurrent edit, got {pi_files:?}"
    );

    let mut bodies: Vec<Vec<u8>> = pi_files
        .iter()
        .map(|path| pi.store.read_file(path).unwrap().unwrap())
        .collect();
    bodies.sort();
    assert_eq!(
        bodies,
        vec![b"laptop edit".to_vec(), b"pi edit".to_vec()],
        "a concurrent edit lost one side's work across the wire"
    );
}

/// One USB key image copied onto two disks, both in use: two machines with one
/// identity, each writing its own changes. The account's log forks on that
/// key, every host refuses the second copy's segments for ever, and in
/// silence: what it writes never reaches anybody. The twin learns it from a
/// segment signed by its own key, at a position where its chain holds
/// another, writes nothing more, and deletes nothing. A copy that is only
/// behind (restored from an older image) is no twin (HANDOVER §8 0e step 6).
/// Sabotage: return `None` from `forked_segment`; or call any head the chain
/// lacks a fork.
#[test]
fn red_team_a_cloned_key_image_stops_writing_and_a_copy_behind_does_not() {
    let host = node(&alice(), 0x71);
    let original = node(&alice(), 0x72);
    original
        .store
        .write_file("from-the-original.txt", b"one")
        .unwrap();
    original.store.flush_segment().unwrap();

    with_server(&host, Pledge::gigabytes(1), |address| {
        let mut client =
            PeerClient::connect(address, &original.device, original.store.owner(), None).unwrap();
        session::round(&original.store, &original.vault, &mut client).unwrap();

        // The same key, nothing written: a copy restored from an older image.
        let behind = node(&alice(), 0x72);
        let mut client =
            PeerClient::connect(address, &behind.device, behind.store.owner(), None).unwrap();
        let report = session::round(&behind.store, &behind.vault, &mut client).unwrap();
        assert!(
            !report.push.twin,
            "a copy that is only behind was taken for a twin"
        );
        assert!(behind.store.twin().is_none());

        // The same key, its own write: the second disk of the image.
        let twin = node(&alice(), 0x72);
        twin.store.write_file("from-the-twin.txt", b"two").unwrap();
        twin.store.flush_segment().unwrap();
        let mut client =
            PeerClient::connect(address, &twin.device, twin.store.owner(), None).unwrap();
        let report = session::round(&twin.store, &twin.vault, &mut client).unwrap();
        assert!(
            report.push.twin,
            "the second disk of one key image went on writing a forked log"
        );
        assert!(twin.store.twin().is_some());
        assert!(
            twin.store.write_file("after.txt", b"three").is_err(),
            "a twin accepted a write that could never reach another machine"
        );
        assert_eq!(
            twin.store
                .read_file("from-the-twin.txt")
                .unwrap()
                .as_deref(),
            Some(&b"two"[..]),
            "stopping the twin deleted what it held"
        );
    });
}

/// The node whose files are in `dir`, opened.
fn node_in(dir: tempfile::TempDir, device_seed: u8) -> Node {
    let device = DeviceKeys::from_seed(&SecretBytes::new([device_seed; 32]));
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&alice()),
        DeviceKeys::from_seed(&device.seed()),
        ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    Node {
        dir,
        store,
        vault,
        device,
    }
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("directory");
    for entry in std::fs::read_dir(from).expect("read") {
        let entry = entry.expect("entry");
        let there = to.join(entry.file_name());
        if entry.file_type().expect("kind").is_dir() {
            copy(&entry.path(), &there);
        } else {
            std::fs::copy(entry.path(), there).expect("copy");
        }
    }
}

/// `vm` as it was at a snapshot, and as it is now on the host at `address`.
fn put_back(address: std::net::SocketAddr, seed: u8) -> (Node, Node) {
    put_back_with(address, seed, |_| {})
}

/// [`put_back`], with what `unsealed` writes in the snapshot, in no segment yet.
fn put_back_with(
    address: std::net::SocketAddr,
    seed: u8,
    unsealed: impl FnOnce(&Store),
) -> (Node, Node) {
    let round = |node: &Node| {
        let mut client =
            PeerClient::connect(address, &node.device, node.store.owner(), None).expect("dial");
        session::round(&node.store, &node.vault, &mut client).expect("round")
    };
    let vm = node(&alice(), seed);
    for name in ["edited", "deleted", "kept"] {
        vm.store.write_file(name, b"at the snapshot").unwrap();
    }
    vm.store.flush_segment().unwrap();
    round(&vm);
    unsealed(&vm.store);
    let Node {
        dir, store, vault, ..
    } = vm;
    drop((store, vault));
    let snapshot = tempfile::tempdir().expect("temp dir");
    copy(dir.path(), snapshot.path());

    let vm = node_in(dir, seed);
    vm.store.write_file("added", b"since").unwrap();
    vm.store.flush_segment().unwrap();
    vm.store.write_file("edited", b"since").unwrap();
    vm.store.remove_file("deleted").unwrap();
    vm.store.flush_segment().unwrap();
    round(&vm);
    (node_in(snapshot, seed), vm)
}

/// Fourth audit, 2026-12-27: a virtual machine put back to last month's
/// snapshot never learnt what it had written since, said nothing, and at its
/// first new file was taken for a twin and wrote nothing ever again. It takes
/// the rest of its own log from a host, then its files as they were, and goes
/// on from there. Sabotages: leave a longer chain where it is; or take it and
/// never apply it.
#[test]
fn red_team_a_machine_put_back_to_an_older_image_takes_back_its_own_log() {
    let host = node(&alice(), 0x81);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, _) = put_back(address, 0x82);
        let round = |node: &Node| {
            let mut client =
                PeerClient::connect(address, &node.device, node.store.owner(), None).unwrap();
            session::round(&node.store, &node.vault, &mut client).unwrap()
        };
        let report = round(&vm);
        assert_eq!(report.push.taken_back, 2, "{report:?}");
        let read = |path: &str| vm.store.read_file(path).unwrap();
        assert_eq!(read("added").as_deref(), Some(&b"since"[..]));
        assert_eq!(read("edited").as_deref(), Some(&b"since"[..]));
        assert_eq!(read("deleted"), None, "a file deleted since is back");
        assert_eq!(read("kept").as_deref(), Some(&b"at the snapshot"[..]));
        assert!(!vm.store.own_log_unread().unwrap());

        vm.store.write_file("new", b"after the restore").unwrap();
        vm.store.flush_segment().unwrap();
        let report = round(&vm);
        assert!(!report.push.twin && vm.store.twin().is_none(), "{report:?}");
        assert_eq!(report.push.taken_back, 0, "taken again");
        let heads = host.vault.heads_for(vm.store.owner()).unwrap();
        let length = vm.store.chain_length().unwrap();
        assert!(heads.iter().any(|(device, head, there)| {
            *device == vm.store.device_id()
                && Some(*head) == vm.store.head_segment().unwrap()
                && *there == length
        }));
        itsanas_store::validate_chain(&vm.store.segments().unwrap()).unwrap();
    });
    let sibling = node(&alice(), 0x83);
    pull_all(&sibling, &host);
    let there = sibling.store.list().unwrap();
    assert_eq!(there, ["added", "edited", "kept", "new"]);
}

/// The same, over a line that costs money: the log comes at once, and the files
/// on the next connection that may carry them. And what this machine wrote but
/// has not sealed is not lost under it: it goes after. Sabotage: forget what is
/// left to apply; or take the log over what waits.
#[test]
fn red_team_a_log_taken_back_is_applied_later_and_never_over_what_waits() {
    let host = node(&alice(), 0x84);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, _) = put_back(address, 0x85);
        let dial = || PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
        let round =
            |scope| session::round_scoped(&vm.store, &vm.vault, &mut dial(), scope).unwrap();
        vm.store.write_file("waits", b"not sealed").unwrap();
        assert_eq!(round(session::Scope::Metadata).push.taken_back, 2);
        assert!(vm.store.twin().is_none());
        round(session::Scope::Everything);
        let listed = vm.store.list().unwrap();
        assert_eq!(listed, ["added", "edited", "kept", "waits"]);
        let sealed = vm.store.segments().unwrap();
        assert_eq!(sealed.len(), 4, "what waited is in none");
    });
    let host = node(&alice(), 0x87);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, _) = put_back(address, 0x86);
        let round = |scope| {
            let mut client =
                PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
            session::round_scoped(&vm.store, &vm.vault, &mut client, scope).unwrap()
        };
        assert_eq!(round(session::Scope::Metadata).push.taken_back, 2);
        assert!(vm.store.own_log_unread().unwrap());
        assert_eq!(vm.store.read_file("added").unwrap(), None);
        round(session::Scope::Everything);
        assert!(vm.store.read_file("added").unwrap().is_some());
        assert_eq!(vm.store.read_file("deleted").unwrap(), None);
    });
}

/// A machine put back to an older image writes before it meets anybody: a pass
/// of the folder, the trash. Sealed, that was a fork of its own log, and it wrote
/// nothing ever again. Nothing is sealed before the log was compared, over a
/// restart too, and then what was written goes on after what the host has: the
/// newer version of a file stays beside the one written here, and one written
/// the same is one file. Sabotages: seal at once; or number nothing again.
#[test]
fn red_team_what_a_machine_put_back_writes_first_goes_after_its_own_log() {
    let host = node(&alice(), 0x91);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, _) = put_back(address, 0x92);
        vm.store.hold_log();
        // First, so that its number is before that of the edit made since.
        vm.store.write_file("edited", b"on the old one").unwrap();
        vm.store.write_file("new", b"before any contact").unwrap();
        vm.store.write_file("added", b"since").unwrap();
        vm.store.remove_file("deleted").unwrap();
        assert!(vm.store.flush_segment().unwrap().is_none(), "sealed alone");
        let Node {
            dir, store, vault, ..
        } = vm;
        drop((store, vault));
        let vm = node_in(dir, 0x92);
        vm.store.hold_log();
        assert_eq!(vm.store.unsealed_entries().unwrap().len(), 4);

        for _ in 0..2 {
            let mut client =
                PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
            let report = session::round(&vm.store, &vm.vault, &mut client).unwrap();
            assert!(!report.push.twin, "{report:?}");
        }
        assert!(vm.store.twin().is_none());
        assert!(vm.store.unsealed_entries().unwrap().is_empty(), "waits");
        assert!(!vm.store.own_log_unread().unwrap());
        itsanas_store::validate_chain(&vm.store.segments().unwrap()).unwrap();
        written_beside(&vm.store, &["added", "edited", "kept", "new"]);
    });
    let sibling = node(&alice(), 0x93);
    pull_all(&sibling, &host);
    written_beside(&sibling.store, &["added", "edited", "kept", "new"]);
}

/// `store` has `paths` and one copy more, of the version of `edited` that what
/// was written on the old one did not know.
fn written_beside(store: &Store, paths: &[&str]) {
    let listed = store.list().unwrap();
    let copies: Vec<_> = listed
        .iter()
        .filter(|path| itsanas_store::conflict::is_sibling(path))
        .collect();
    assert_eq!(copies.len(), 1, "{listed:?}");
    let rest: Vec<_> = listed.iter().filter(|path| *path != copies[0]).collect();
    assert_eq!(rest, paths);
    let read = |path: &str| store.read_file(path).unwrap().unwrap();
    assert_eq!(read(copies[0]), b"since", "the newer version is nowhere");
    assert_eq!(read("edited"), b"on the old one");
}

/// The snapshot was taken while writes waited to be sealed, and the machine sealed
/// them since: put back, it wrote them a second time after all the rest, and last
/// month's text took the name back while a deleted file returned, on every
/// machine. They are in the log it takes back, once. What this disk wrote after
/// them goes on, and knew them. Sabotages: number again what the log has; or say
/// that an edit did not know them.
#[test]
fn red_team_what_was_unsealed_in_the_image_and_sealed_since_is_not_written_twice() {
    let host = node(&alice(), 0xA4);
    let paths = ["added", "draft", "edited", "kept", "later"];
    let as_now = |store: &Store| {
        assert_eq!(store.list().unwrap(), paths, "a copy, or a file deleted");
        let read = |path: &str| store.read_file(path).unwrap().unwrap();
        assert_eq!(read("edited"), b"since", "the old text took the name");
        assert_eq!(read("draft"), b"after the restore");
    };
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, _) = put_back_with(address, 0xA5, |store| {
            store.write_file("edited", b"as it waited").unwrap();
            store.write_file("deleted", b"as it waited").unwrap();
            store.write_file("draft", b"as it waited").unwrap();
        });
        assert_eq!(vm.store.unsealed_entries().unwrap().len(), 3);
        vm.store.hold_log();
        vm.store.write_file("draft", b"after the restore").unwrap();
        vm.store.write_file("later", b"new").unwrap();
        for _ in 0..2 {
            let mut client =
                PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
            let report = session::round(&vm.store, &vm.vault, &mut client).unwrap();
            assert!(!report.push.twin, "{report:?}");
        }
        assert!(vm.store.unsealed_entries().unwrap().is_empty(), "waits");
        assert!(!vm.store.own_log_unread().unwrap());
        itsanas_store::validate_chain(&vm.store.segments().unwrap()).unwrap();
        as_now(&vm.store);
    });
    let sibling = node(&alice(), 0xA6);
    pull_all(&sibling, &host);
    as_now(&sibling.store);
}

/// The same of an image taken while a machine put back once already was waiting:
/// what waited was sealed under other numbers. Nor does this disk then know what
/// the log says under its own numbers. Sabotages: know what is said by its
/// number alone; or call its own numbers known.
#[test]
fn red_team_an_image_taken_while_a_log_waited_writes_nothing_twice_either() {
    let host = node(&alice(), 0xAB);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, _) = put_back(address, 0xAC);
        let round = |vm: &Node| {
            let mut client =
                PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
            let report = session::round(&vm.store, &vm.vault, &mut client).unwrap();
            assert!(!report.push.twin, "{report:?}");
        };
        vm.store.hold_log();
        for name in ["one", "two", "three", "draft"] {
            vm.store.write_file(name, b"as it waited").unwrap();
        }
        let Node {
            dir, store, vault, ..
        } = vm;
        drop((store, vault));
        let image = tempfile::tempdir().unwrap();
        copy(dir.path(), image.path());
        let vm = node_in(dir, 0xAC);
        round(&vm);
        vm.store.write_file("draft", b"since").unwrap();
        vm.store.flush_segment().unwrap();
        round(&vm);

        let vm = node_in(image, 0xAC);
        vm.store.hold_log();
        vm.store.write_file("edited", b"on the old one").unwrap();
        round(&vm);
        round(&vm);
        let paths = ["added", "draft", "edited", "kept", "one", "three", "two"];
        written_beside(&vm.store, &paths);
        let draft = vm.store.read_file("draft").unwrap();
        assert_eq!(draft.as_deref(), Some(&b"since"[..]));
    });
}

/// While the log waits for a machine that is off, the contents still go to those
/// that are met. Two that prove them name them nowhere: with this disk lost, no
/// machine could list the file, and it had let its own copy go. It stays until
/// the log that names it is sealed. Sabotage: ask for proofs alone.
#[test]
fn red_team_a_file_no_sealed_log_names_is_not_let_go_of() {
    let (one, two) = (node(&alice(), 0xA7), node(&alice(), 0xA8));
    with_server(&one, Pledge::gigabytes(1), |first| {
        with_server(&two, Pledge::gigabytes(1), |second| {
            let (vm, _) = put_back(first, 0xA9);
            let off = node(&alice(), 0xAA).store.device_id();
            vm.store.admit_member(&off, false).unwrap();
            for host in [&one, &two] {
                let host = host.store.device_id();
                vm.store.admit_member(&host, false).unwrap();
            }
            let round = |address| {
                let mut client =
                    PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
                session::round(&vm.store, &vm.vault, &mut client).unwrap();
                session::audit(&vm.store, &mut client, session::CHALLENGES_PER_ROUND).unwrap();
            };
            round(first);
            vm.store.write_file("new", b"only here").unwrap();
            for address in [first, second, first, second] {
                round(address);
            }
            assert_eq!(vm.store.unsealed_entries().unwrap().len(), 1);
            let now = itsanas_store::now_unix();
            let chunk = vm.store.stat("new").unwrap().unwrap().chunks[0];
            let evidence = vm.store.holder_evidence(&chunk, now).unwrap();
            assert_eq!(evidence.proved, 2, "{evidence:?}");
            let let_go = || vm.store.release("new", now).unwrap();
            let kept = let_go();
            assert!(
                matches!(kept, itsanas_store::Release::NotSafeYet { .. }),
                "{kept:?}"
            );

            vm.store.note_log_compared(off, false).unwrap();
            vm.store.flush_segment().unwrap().expect("sealed");
            assert!(matches!(let_go(), itsanas_store::Release::Gone(_)));
        });
    });
}

/// Between a log taken back and its files, an edit was made on last month's file
/// and replaced the newer one on every machine, with no copy. The newer one is
/// kept beside, here and elsewhere, and a file saved as it already is makes no
/// copy. Sabotage: write after the version that is here alone.
#[test]
fn red_team_an_edit_on_an_old_file_never_replaces_the_newer_one_unread() {
    let host = node(&alice(), 0x94);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, _) = put_back(address, 0x95);
        let round = |scope| {
            let mut client =
                PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
            session::round_scoped(&vm.store, &vm.vault, &mut client, scope).unwrap()
        };
        assert_eq!(round(session::Scope::Metadata).push.taken_back, 2);
        vm.store.write_file("edited", b"on the old one").unwrap();
        vm.store.write_file("added", b"since").unwrap();
        // Still in no segment when the files come.
        round(session::Scope::Everything);
        vm.store.flush_segment().unwrap();
        round(session::Scope::Everything);
        assert!(!vm.store.own_log_unread().unwrap());
        written_beside(&vm.store, &["added", "edited", "kept"]);
    });
    let sibling = node(&alice(), 0x96);
    pull_all(&sibling, &host);
    written_beside(&sibling.store, &["added", "edited", "kept"]);
}

/// The first host met has only the start of the log, having been off since: what
/// was written here waits for the other one, known to hold some of this account,
/// and goes after its longer log. Sabotage: seal once one of them agrees.
#[test]
fn red_team_a_host_with_the_start_of_the_log_does_not_have_the_rest_forked() {
    let (whole, early) = (node(&alice(), 0x97), node(&alice(), 0x98));
    with_server(&whole, Pledge::gigabytes(1), |address| {
        let (vm, since) = put_back(address, 0x99);
        // It has the first of the two segments written since.
        for segment in &since.store.segments().unwrap()[..2] {
            early.vault.put_segment(segment).unwrap();
        }
        vm.store.hold_log();
        let round = |address| {
            let mut client =
                PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
            session::round(&vm.store, &vm.vault, &mut client).unwrap()
        };
        with_server(&early, Pledge::gigabytes(1), |early| {
            assert_eq!(round(early).push.taken_back, 1);
            vm.store.write_file("new", b"after the start").unwrap();
            round(early);
            assert!(vm.store.flush_segment().unwrap().is_none(), "sealed");
        });
        let report = round(address);
        assert_eq!((report.push.taken_back, report.push.twin), (1, false));
        assert_eq!(vm.store.unsealed_entries().unwrap().len(), 0);
        let listed = vm.store.list().unwrap();
        assert_eq!(listed, ["added", "edited", "kept", "new"]);
    });
}

/// Two disks with one key, both in use: holding the log until it was compared
/// does not hide them from each other. Each goes on after what the host has when
/// it starts, and the second to seal apart is the twin. Sabotage: go on after
/// what a fork holds.
#[test]
fn red_team_two_live_copies_that_compared_their_logs_are_still_caught() {
    let host = node(&alice(), 0x9A);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (one, other) = put_back(address, 0x9B);
        let round = |node: &Node| {
            let mut client =
                PeerClient::connect(address, &node.device, node.store.owner(), None).unwrap();
            session::round(&node.store, &node.vault, &mut client).unwrap()
        };
        one.store.hold_log();
        assert!(!round(&one).push.twin && !round(&one).push.twin);
        for (node, path) in [(&one, "one"), (&other, "other")] {
            node.store.write_file(path, b"apart").unwrap();
            assert!(node.store.flush_segment().unwrap().is_some());
        }
        assert!(!round(&one).push.twin);
        assert!(round(&other).push.twin && other.store.twin().is_some());
    });
}

/// With nobody to compare with, everything goes on: what is written stays, over a
/// restart, and in order. The first machine met that has none of this log, when no
/// other is known, has it sealed and sent. Sabotage: wait for one that holds it.
#[test]
fn red_team_a_machine_that_met_nobody_yet_works_and_keeps_all_it_writes() {
    let mut vm = node(&alice(), 0x9C);
    let names: Vec<String> = (0..40).map(|at| format!("file-{at:02}")).collect();
    for name in &names {
        vm.store.hold_log();
        vm.store.write_file(name, name.as_bytes()).unwrap();
        assert!(vm.store.flush_segment().unwrap().is_none());
        if name.ends_with('9') {
            let Node {
                dir, store, vault, ..
            } = vm;
            drop((store, vault));
            vm = node_in(dir, 0x9C);
        }
    }
    vm.store.hold_log();
    assert_eq!(vm.store.list().unwrap(), names);
    let host = node(&alice(), 0x9D);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let mut client = PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
        session::round(&vm.store, &vm.vault, &mut client).unwrap();
    });
    assert_eq!(vm.store.unsealed_entries().unwrap().len(), 0);
    let sibling = node(&alice(), 0x9E);
    pull_all(&sibling, &host);
    assert_eq!(sibling.store.list().unwrap(), names);
}

/// A machine that is only ever dialled compares its log by what its own machines
/// ask of it. One that holds some of it lets it go on; one whose copy ends where
/// nothing here does shows that this disk was put back, a virtual machine under a
/// program that never stopped among them: nothing is sealed over that, and the
/// log is taken back at the first contact. Sabotage: serve the log and learn
/// nothing.
#[test]
fn red_team_a_machine_only_dialled_learns_of_its_log_from_who_asks() {
    let host = node(&alice(), 0xA0);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let (vm, since) = put_back(address, 0xA2);
        let laptop = node(&alice(), 0xA1);
        vm.store
            .admit_member(&laptop.store.device_id(), false)
            .unwrap();
        pull_all(&laptop, &vm);
        vm.store.hold_log();
        vm.store.write_file("one", b"held").unwrap();
        assert!(vm.store.flush_segment().unwrap().is_none());
        // Its copy ends in this log, with more after it.
        let first = vm.store.segments().unwrap()[0].segment_id;
        let service = PeerService::new(&vm.store, &vm.vault, Pledge::gigabytes(1))
            .with_owners(&itsanas_net::Unscoped);
        let ask = |after| {
            let request = Request::Segments {
                owner: vm.store.owner(),
                device: vm.store.device_id(),
                after: Some(after),
                limit: 8,
            };
            service.handle(&request, laptop.store.device_id()).unwrap()
        };
        let stranger = node(&MasterSecret::from_bytes([0xB2; 32]), 0xA3);
        let request = Request::Segments {
            owner: vm.store.owner(),
            device: vm.store.device_id(),
            after: Some(first),
            limit: 8,
        };
        service
            .handle(&request, stranger.store.device_id())
            .unwrap();
        assert!(vm.store.log_waits().unwrap(), "on a stranger's word");
        ask(first);
        assert!(!vm.store.log_waits().unwrap());

        // The laptop has met the machine as it was before.
        let after = since.store.head_segment().unwrap().unwrap();
        ask(after);
        assert!(vm.store.flush_segment().unwrap().is_none(), "sealed over");
        for _ in 0..2 {
            let mut client =
                PeerClient::connect(address, &vm.device, vm.store.owner(), None).unwrap();
            assert!(
                !session::round(&vm.store, &vm.vault, &mut client)
                    .unwrap()
                    .push
                    .twin
            );
        }
        assert!(vm.store.read_file("one").unwrap().is_some());
        assert!(vm.store.read_file("added").unwrap().is_some());
        assert!(vm.store.twin().is_none());
    });
}

/// A computer that reaches nobody itself starts again, and the phone that dials
/// it is up to date with its log: it says so, and what is written there goes out
/// at the next contact, not an hour later. Sabotage: ask for the end of the log
/// and say nothing of having it.
#[test]
fn red_team_who_is_up_to_date_with_a_machine_only_dialled_lets_its_log_go_on() {
    let pc = node(&alice(), 0xA4);
    let phone = node(&alice(), 0xA5);
    pc.store
        .admit_member(&phone.store.device_id(), false)
        .unwrap();
    pc.store.write_file("a", b"a").unwrap();
    pc.store.flush_segment().unwrap();
    pull_all(&phone, &pc);
    let Node {
        dir, store, vault, ..
    } = pc;
    drop((store, vault));

    let pc = node_in(dir, 0xA4);
    pc.store.hold_log();
    pc.store.write_file("b", b"b").unwrap();
    assert!(pc.store.flush_segment().unwrap().is_none());
    pull_all(&phone, &pc);
    assert!(pc.store.flush_segment().unwrap().is_some(), "still waits");
    pull_all(&phone, &pc);
    assert_eq!(phone.store.list().unwrap(), ["a", "b"]);
}
