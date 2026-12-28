use itsanas_store::CausalOrder;
use itsanas_sync::conflict;

use super::{LAPTOP, PI, VM, swarm};

// ---------------------------------------------------------------------------
// Concurrent edits
// ---------------------------------------------------------------------------

/// Second audit, 2026-12-26: the copy of a file with a long name had a name no
/// machine takes. The next edit put it in the log, and from then on every round
/// of every other machine failed on it, with all the files of the account.
/// Sabotage: do not cut the name.
#[test]
fn red_team_a_conflict_on_a_long_name_stops_no_machine() {
    let mut swarm = swarm();
    let long = format!("notes/{}.txt", "字".repeat(80));
    swarm.device(LAPTOP).write(&long, b"base").unwrap();
    swarm.settle_and_check().unwrap();
    for (machine, text) in [(LAPTOP, "laptop"), (PI, "pi")] {
        swarm.set_online(LAPTOP, machine == LAPTOP);
        swarm.set_online(PI, machine == PI);
        swarm.device(machine).write(&long, text.as_bytes()).unwrap();
        swarm.device(machine).publish().unwrap();
    }
    swarm.set_online(LAPTOP, true);
    swarm.set_online(VM, false);
    swarm.settle().unwrap();
    assert_eq!(swarm.device(PI).list().unwrap().len(), 2);
    // Written over: the copy goes in the log under its own name.
    swarm.device(PI).write(&long, b"later").unwrap();
    swarm.device(PI).write("other.txt", b"other").unwrap();
    swarm.set_online(VM, true);
    swarm.settle_and_check().unwrap();
    let listing = swarm.agreed_listing().unwrap();
    assert_eq!(listing.len(), 3, "{listing:?}");
    let copy = listing.iter().find(|path| path.contains(".conflict-"));
    let copy = copy.expect("the copy").clone();
    itsanas_store::path::validate(&copy).expect("a name every machine takes");
    // The copy edited, then deleted, is settled for all.
    swarm.device(VM).write(&copy, b"merged").unwrap();
    swarm.settle_and_check().unwrap();
    swarm.device(LAPTOP).remove(&copy).unwrap();
    swarm.settle_and_check().unwrap();
    assert_eq!(swarm.agreed_listing().unwrap().len(), 2);
}

#[test]
fn concurrent_edits_produce_both_files_and_lose_neither() {
    let mut swarm = swarm();

    // Everyone starts from a shared base, so the divergence is genuine.
    swarm
        .device(LAPTOP)
        .write("notes.txt", b"shared base")
        .unwrap();
    swarm.settle_and_check().unwrap();

    // Partition: each device edits in isolation.
    swarm.set_online(PI, false);
    swarm
        .device(LAPTOP)
        .write("notes.txt", b"laptop version")
        .unwrap();
    swarm.device(LAPTOP).publish().unwrap();

    swarm.set_online(LAPTOP, false);
    swarm.set_online(PI, true);
    swarm.device(PI).write("notes.txt", b"pi version").unwrap();
    swarm.device(PI).publish().unwrap();

    // Heal.
    swarm.set_online(LAPTOP, true);
    swarm.settle_and_check().unwrap();

    let listing = swarm.agreed_listing().unwrap();
    assert_eq!(
        listing.len(),
        2,
        "expected the original path plus one conflict sibling, got {listing:?}"
    );

    // Both bodies survive somewhere, on every device.
    for device in [LAPTOP, PI, VM] {
        let mut bodies: Vec<Vec<u8>> = listing
            .iter()
            .map(|path| swarm.device(device).read(path).unwrap().unwrap())
            .collect();
        bodies.sort();

        assert_eq!(
            bodies,
            vec![b"laptop version".to_vec(), b"pi version".to_vec()],
            "device {device} lost one of two concurrent edits"
        );
    }

    assert!(
        listing
            .iter()
            .any(|p| p.contains(conflict::CONFLICT_MARKER)),
        "the losing version was not materialised as a conflict sibling: {listing:?}"
    );
}

#[test]
fn a_three_way_conflict_produces_three_distinct_files() {
    let mut swarm = swarm();

    swarm.device(LAPTOP).write("shared.txt", b"base").unwrap();
    swarm.settle_and_check().unwrap();

    // Full partition: all three edit alone.
    for device in [LAPTOP, PI, VM] {
        swarm.set_online(device, false);
    }
    swarm.device(LAPTOP).write("shared.txt", b"laptop").unwrap();
    swarm.device(PI).write("shared.txt", b"pi").unwrap();
    swarm.device(VM).write("shared.txt", b"vm").unwrap();

    // Heal all at once.
    for device in [LAPTOP, PI, VM] {
        swarm.set_online(device, true);
    }
    swarm.settle_and_check().unwrap();

    let listing = swarm.agreed_listing().unwrap();
    assert_eq!(
        listing.len(),
        3,
        "a three-way conflict should leave three files, got {listing:?}"
    );

    let mut bodies: Vec<Vec<u8>> = listing
        .iter()
        .map(|path| swarm.device(LAPTOP).read(path).unwrap().unwrap())
        .collect();
    bodies.sort();
    assert_eq!(
        bodies,
        vec![b"laptop".to_vec(), b"pi".to_vec(), b"vm".to_vec()],
        "a three-way conflict lost one of the three versions"
    );
}

#[test]
fn a_sequential_edit_is_not_treated_as_a_conflict() {
    // The common case must not produce conflict siblings, or every ordinary
    // edit would litter the user's folder.
    let swarm = swarm();

    swarm.device(LAPTOP).write("doc.txt", b"first").unwrap();
    swarm.settle_and_check().unwrap();

    swarm
        .device(PI)
        .write("doc.txt", b"second, having seen the first")
        .unwrap();
    swarm.settle_and_check().unwrap();

    let listing = swarm.agreed_listing().unwrap();
    assert_eq!(
        listing,
        vec!["doc.txt".to_owned()],
        "an ordinary sequential edit created a conflict sibling: {listing:?}"
    );
    assert_eq!(
        swarm.device(LAPTOP).read("doc.txt").unwrap().unwrap(),
        b"second, having seen the first"
    );
}

#[test]
fn version_vectors_order_sequential_writes_and_flag_concurrent_ones() {
    // A direct check on the primitive the rest of this file depends on, at the
    // level of a real store rather than in isolation.
    let mut swarm = swarm();

    swarm.device(LAPTOP).write("v.txt", b"one").unwrap();
    swarm.settle_and_check().unwrap();
    let base = swarm.device(LAPTOP).store().stat("v.txt").unwrap().unwrap();

    swarm.set_online(PI, false);
    swarm.device(LAPTOP).write("v.txt", b"laptop next").unwrap();
    let sequential = swarm.device(LAPTOP).store().stat("v.txt").unwrap().unwrap();
    swarm.device(PI).write("v.txt", b"pi next").unwrap();
    let concurrent = swarm.device(PI).store().stat("v.txt").unwrap().unwrap();

    assert_eq!(
        base.version.compare(&sequential.version),
        CausalOrder::Before
    );
    assert_eq!(
        sequential.version.compare(&concurrent.version),
        CausalOrder::Concurrent,
        "two edits made during a partition were not detected as concurrent, so \
         one of them is about to be silently discarded"
    );
}

/// Our version moves aside before the incoming one takes its path: at every
/// moment of the round it is at one or the other. The other way round, a power
/// cut between the two writes left only theirs here, and no replay looked
/// again. Watched from another thread, over enough files to catch the gap.
/// Sabotage: adopt `remote` at `path` first in `apply_conflict`.
#[test]
fn red_team_our_version_is_on_disk_at_every_moment_of_a_conflict() {
    let swarm = swarm();
    let ids = [LAPTOP, PI].map(|at| swarm.device(at).store().device_id());
    let (loser, winner) = if conflict::wins_original_path((ids[0], 1), (ids[1], 1)) {
        (PI, LAPTOP)
    } else {
        (LAPTOP, PI)
    };
    let names: Vec<String> = (0..20).map(|file| format!("{file:02}.txt")).collect();
    for name in &names {
        swarm.device(winner).write(name, b"theirs").unwrap();
        swarm.device(loser).write(name, b"ours").unwrap();
    }
    swarm.device(winner).publish().unwrap();

    let store = swarm.device(loser).store();
    let done = std::sync::atomic::AtomicBool::new(false);
    let ours: Vec<_> = names
        .iter()
        .map(|name| {
            let entry = store.stat(name).unwrap().unwrap();
            let (device, sequence) = entry.authorship();
            (name, conflict::sibling_path(name, device, sequence), entry)
        })
        .collect();
    let lost = std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut lost = std::collections::BTreeSet::new();
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                for (name, copy, entry) in &ours {
                    if store.stat(name).unwrap().as_ref() != Some(entry)
                        && store.stat(copy).unwrap().is_none()
                    {
                        lost.insert(*name);
                    }
                }
            }
            lost
        });
        let synced = swarm.device(loser).sync();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(synced.unwrap().conflicted, 20);
        watch.join().unwrap()
    });
    assert_eq!(lost, [].into());
}

/// A conflict everybody saw is over: the next edit or delete of the file comes
/// after both versions, on every machine, and the copy stays. Before, it came
/// after the winning one alone: the losing version took the name back, over
/// the newest edit, or over a delete. Whoever acts, as which of two versions
/// is newer in the tie-break depends on the devices. The laptop that slept
/// through it all has the same files, the copy too. Sabotages: write over the
/// version kept at the name alone; do not put the copy in the log.
#[test]
fn red_team_a_conflict_everybody_saw_does_not_come_back_with_the_next_edit() {
    for (actor, deletes) in [(PI, false), (VM, false), (PI, true), (VM, true)] {
        let mut swarm = swarm();
        swarm.device(LAPTOP).write("notes.txt", b"first").unwrap();
        swarm.settle_and_check().unwrap();

        swarm.set_online(LAPTOP, false);
        swarm.set_online(VM, false);
        swarm.device(PI).write("notes.txt", b"from the pi").unwrap();
        swarm.set_online(PI, false);
        swarm.set_online(VM, true);
        swarm.device(VM).write("notes.txt", b"from the vm").unwrap();
        swarm.set_online(PI, true);
        swarm.settle().unwrap();
        let both = swarm.device(PI).list().unwrap();
        assert_eq!(both.len(), 2, "{both:?}");
        let copy = both.iter().find(|path| *path != "notes.txt").unwrap();
        let set_aside = swarm.device(PI).read(copy).unwrap();

        if deletes {
            assert!(swarm.device(actor).remove("notes.txt").unwrap());
        } else {
            swarm.device(actor).write("notes.txt", b"since").unwrap();
        }
        swarm.set_online(LAPTOP, true);
        swarm.settle_and_check().unwrap();

        for machine in [LAPTOP, PI, VM] {
            let device = swarm.device(machine);
            let now = device.read("notes.txt").unwrap();
            let must = (!deletes).then(|| b"since".to_vec());
            assert_eq!(now, must, "machine {machine}, after {actor}");
            assert_eq!(device.read(copy).unwrap(), set_aside, "machine {machine}");
            let files = device.list().unwrap();
            assert_eq!(files.len(), 1 + usize::from(!deletes), "{files:?}");
        }
    }
}

/// Two edits made one after the other, apart from a third: the first of the two
/// was seen by the second and is nobody's conflict, whether the two arrive
/// together, one round after the other, or on a machine that has none of it.
/// Met last, the first one was set aside next to the third, on the machines
/// where the third kept the name. Found by the ageing test. Sabotages: apply a
/// superseded version whatever is in place; keep the copy made of the first
/// when the second arrives.
#[test]
fn red_team_an_edit_followed_by_another_is_not_set_aside_beside_a_third() {
    for (twice, once) in [(PI, VM), (VM, PI)] {
        for together in [true, false] {
            for deletes in [true, false] {
                let mut swarm = swarm();
                swarm.set_online(LAPTOP, false);
                swarm.device(once).write("notes.txt", b"third").unwrap();
                swarm.set_online(once, together);
                swarm.device(twice).write("notes.txt", b"first").unwrap();
                swarm.device(twice).publish().unwrap();
                if !together {
                    // The first alone reaches the other machine.
                    swarm.set_online(twice, false);
                    swarm.set_online(once, true);
                    swarm.device(once).sync().unwrap();
                    swarm.set_online(once, false);
                    swarm.set_online(twice, true);
                }
                if deletes {
                    swarm.device(twice).remove("notes.txt").unwrap();
                } else {
                    swarm.device(twice).write("notes.txt", b"second").unwrap();
                }
                swarm.set_online(once, true);
                swarm.set_online(LAPTOP, true);
                swarm.settle_and_check().unwrap();

                let laptop = swarm.device(LAPTOP);
                let mut held: Vec<Vec<u8>> = laptop
                    .list()
                    .unwrap()
                    .iter()
                    .map(|path| laptop.read(path).unwrap().unwrap())
                    .collect();
                held.sort();
                let mut must = vec![b"third".to_vec()];
                if !deletes {
                    must.insert(0, b"second".to_vec());
                }
                assert_eq!(held, must, "{twice} twice, together {together}");
            }
        }
    }
}

/// The version that kept the name is edited by a machine that saw none of the
/// others: the name goes to whichever wins now, on every machine, those that
/// had applied the first conflict and the one that meets it all at once. The
/// machine that had set its own version aside kept it there, as it does not
/// replay its log. Found by the ageing test. Sabotage: contest nothing once
/// something is applied.
#[test]
fn red_team_the_name_is_contested_again_when_its_version_is_edited() {
    for (first, apart, editor) in [
        (LAPTOP, PI, VM),
        (LAPTOP, VM, PI),
        (PI, LAPTOP, VM),
        (PI, VM, LAPTOP),
        (VM, LAPTOP, PI),
        (VM, PI, LAPTOP),
    ] {
        let mut swarm = swarm();
        swarm.set_online(apart, false);
        swarm.device(first).write("notes.txt", b"first").unwrap();
        swarm.settle().unwrap();
        swarm.set_online(editor, false);
        swarm.set_online(apart, true);
        swarm.device(apart).write("notes.txt", b"apart").unwrap();
        swarm.settle().unwrap();
        swarm.device(editor).write("notes.txt", b"edited").unwrap();
        swarm.set_online(editor, true);
        swarm.settle_and_check().unwrap();

        let device = swarm.device(first);
        let mut held: Vec<Vec<u8>> = device
            .list()
            .unwrap()
            .iter()
            .map(|path| device.read(path).unwrap().unwrap())
            .collect();
        held.sort();
        assert_eq!(held, [b"apart".to_vec(), b"edited".to_vec()]);
    }
}

/// The version that keeps the name is not fetched, as on a machine that opens
/// one file, and the one it won over comes in as a copy. What that one had
/// itself come after is over: it took the name, being all there was for it.
/// Sabotage: apply a superseded version whatever is in place.
#[test]
fn red_team_an_edit_followed_by_another_does_not_take_a_name_left_empty() {
    use itsanas_sync::{ChunkSource, Replay, apply_replaying};

    struct Without<'a>(&'a dyn ChunkSource, Vec<itsanas_crypto::ChunkId>);
    impl ChunkSource for Without<'_> {
        fn fetch(
            &self,
            owner: itsanas_crypto::UserId,
            address: &itsanas_crypto::ChunkId,
        ) -> itsanas_sync::Result<Option<Vec<u8>>> {
            if self.1.contains(address) {
                return Ok(None);
            }
            self.0.fetch(owner, address)
        }
    }

    let swarm = swarm();
    let ids = [LAPTOP, PI].map(|at| swarm.device(at).store().device_id());
    let (winner, loser) = if conflict::wins_original_path((ids[0], 1), (ids[1], 1)) {
        (LAPTOP, PI)
    } else {
        (PI, LAPTOP)
    };
    swarm.device(winner).write("notes.txt", b"kept").unwrap();
    swarm.device(loser).write("notes.txt", b"first").unwrap();
    swarm.device(loser).write("notes.txt", b"edited").unwrap();
    for device in [winner, loser] {
        swarm.device(device).publish().unwrap();
    }
    let entry = |at: usize| swarm.device(at).store().stat("notes.txt").unwrap().unwrap();
    let (author, sequence) = entry(loser).authorship();
    let segments = swarm.cloud().with(|cloud| cloud.segments().to_vec());
    let source = Without(swarm.cloud(), entry(winner).chunks);
    let newcomer = swarm.device(VM);
    apply_replaying(newcomer.store(), segments, &source, Replay::IncludingOwn).unwrap();
    assert_eq!(
        newcomer.list().unwrap(),
        [conflict::sibling_path("notes.txt", author, sequence)]
    );
}

/// The copy of a version that lost its name was edited, which settled that
/// version, and a machine hears of it last: once it gave the version its name
/// back, the winner being deleted; or before it heard of that version at all.
/// It showed for good a file no other machine had, and that came back wherever
/// it was deleted. Found by the year of the ageing test. Sabotages: look at the
/// first name no more once the copy moves on; take a settled version in.
#[test]
fn red_team_a_version_settled_as_a_copy_does_not_keep_or_take_its_first_name() {
    use super::hears_only;

    let mut swarm = itsanas_sync::sim::Swarm::new(4).unwrap();
    let late = 3;
    swarm.set_online(late, false);
    let ids = [LAPTOP, PI].map(|at| swarm.device(at).store().device_id());
    let (winner, loser) = if conflict::wins_original_path((ids[0], 1), (ids[1], 1)) {
        (LAPTOP, PI)
    } else {
        (PI, LAPTOP)
    };
    swarm.device(winner).write("notes.txt", b"kept").unwrap();
    swarm.device(loser).write("notes.txt", b"lost").unwrap();
    // The winner never hears of the other: its delete says nothing of it.
    for device in [winner, loser].map(|at| swarm.device(at)) {
        device.publish().unwrap();
    }
    swarm.device(loser).sync().unwrap();
    swarm.device(VM).sync().unwrap();
    let copy = conflict::sibling_path("notes.txt", ids[usize::from(loser == PI)], 1);
    swarm.device(VM).write(&copy, b"edited").unwrap();
    swarm.device(VM).publish().unwrap();
    swarm.device(winner).remove("notes.txt").unwrap();
    swarm.device(winner).publish().unwrap();

    hears_only(&swarm, loser, winner);
    let device = swarm.device(loser);
    assert_eq!(device.list().unwrap(), ["notes.txt"], "the case is gone");
    hears_only(&swarm, loser, VM);
    assert_eq!(device.list().unwrap(), std::slice::from_ref(&copy));

    hears_only(&swarm, late, VM);
    hears_only(&swarm, late, loser);
    assert_eq!(
        swarm.device(late).list().unwrap(),
        std::slice::from_ref(&copy)
    );

    swarm.set_online(late, true);
    swarm.settle_and_check().unwrap();
    assert_eq!(swarm.agreed_listing().unwrap(), [copy]);
}

/// The same on a machine with a limit, which leaves the copy out: it knows of
/// the edit from the log alone, and still has the losing content it began
/// with. Once the winner is deleted, that one does not come back. Found by the
/// year of the ageing test, on its last day. Sabotage: look the copy's version
/// up, as if it were here.
#[test]
fn red_team_a_copy_left_out_by_a_limit_is_settled_all_the_same() {
    use itsanas_sync::{ChunkSource, Replay, apply_replaying};

    struct Limited<'a>(&'a dyn ChunkSource);
    impl ChunkSource for Limited<'_> {
        fn fetch(
            &self,
            owner: itsanas_crypto::UserId,
            address: &itsanas_crypto::ChunkId,
        ) -> itsanas_sync::Result<Option<Vec<u8>>> {
            self.0.fetch(owner, address)
        }

        fn leaves_out(&self, path: &str) -> bool {
            path.contains("conflict")
        }
    }

    let mut swarm = itsanas_sync::sim::Swarm::new(4).unwrap();
    let limited = 3;
    swarm.set_online(limited, false);
    let ids = [LAPTOP, PI].map(|at| swarm.device(at).store().device_id());
    let (winner, loser) = if conflict::wins_original_path((ids[0], 1), (ids[1], 1)) {
        (LAPTOP, PI)
    } else {
        (PI, LAPTOP)
    };
    let store = swarm.device(limited).store();
    let hears_all = |store: &itsanas_store::Store| {
        let segments = swarm.cloud().with(|cloud| cloud.segments().to_vec());
        apply_replaying(store, segments, &Limited(swarm.cloud()), Replay::OthersOnly).unwrap();
    };
    let hears = |of: usize| {
        swarm.device(of).publish().unwrap();
        let from = swarm.device(of).store().device_id();
        let segments = swarm.cloud().with(|cloud| cloud.segments().to_vec());
        let segments = segments.into_iter().filter(|one| one.device == from);
        let source = Limited(swarm.cloud());
        apply_replaying(store, segments.collect(), &source, Replay::OthersOnly).unwrap();
    };
    let copy = conflict::sibling_path("notes.txt", ids[usize::from(loser == PI)], 1);

    // The same content under another name: it stays on this disk.
    store.write_file("mine.txt", b"lost").unwrap();
    swarm.device(loser).write("notes.txt", b"lost").unwrap();
    hears(loser);
    swarm.device(winner).write("notes.txt", b"kept").unwrap();
    hears(winner);
    let gone = store.release(&copy, itsanas_store::now_unix()).unwrap();
    assert!(matches!(gone, itsanas_store::Release::Gone(_)), "{gone:?}");

    swarm.device(VM).sync().unwrap();
    swarm.device(VM).write(&copy, b"edited").unwrap();
    hears(VM);
    swarm.device(winner).remove("notes.txt").unwrap();
    hears(winner);
    let listed = || swarm.device(limited).list().unwrap();
    assert_eq!(listed(), ["mine.txt"], "the settled version came back");
    hears_all(store);
    assert_eq!(listed(), ["mine.txt"], "it came back with a replay");
}

/// The copies a version before 0.1.34 left in two machines and in no log, once
/// each settled its own at the same moment: every machine ends with the same
/// files through the whole engine, a log read again brings none back, and what
/// only a copy held is everywhere. Sabotage: name a copy without its version.
#[test]
fn red_team_leftover_copies_settled_on_two_machines_at_once_converge() {
    let mut swarm = swarm();
    swarm.set_online(VM, false);
    let mut copies = Vec::new();
    for (path, texts) in [
        ("alike.txt", ["the same", "the same"]),
        ("apart.txt", ["laptop", "pi"]),
        ("deleted.txt", ["laptop's", "pi's"]),
    ] {
        let mut wrote: Vec<_> = [LAPTOP, PI]
            .into_iter()
            .zip(texts)
            .map(|(machine, text)| {
                let store = swarm.device(machine).store();
                store.write_file(path, text.as_bytes()).unwrap()
            })
            .collect();
        // The one that wins the path first.
        wrote.sort_by_key(|entry| std::cmp::Reverse(entry.author));
        copies.push((path, wrote));
    }
    swarm.publish_all().unwrap();
    // Each has the other's content, then what the old version made of the two.
    let loser = usize::from(copies[0].1[1].author == swarm.device(PI).store().device_id());
    for machine in [LAPTOP, PI] {
        swarm.device(machine).sync().unwrap();
        let store = swarm.device(machine).store();
        for (path, wrote) in &copies {
            let (author, sequence) = wrote[1].authorship();
            let copy = conflict::sibling_path(path, author, sequence);
            for (at, entry) in [(*path, &wrote[0]), (copy.as_str(), &wrote[1])] {
                let seen = store.version_at(at).unwrap();
                store.adopt(&[(at, &seen, entry)]).unwrap();
            }
            store.forget_set_aside_for_testing(path).unwrap();
        }
    }
    // Deleted over the version at the path alone, by the one whose own lost.
    let losing = swarm.device(loser);
    losing.remove("deleted.txt").unwrap();
    swarm.publish_all().unwrap();

    let directory = tempfile::tempdir().unwrap();
    let vault = itsanas_store::Vault::open(directory.path()).unwrap();
    swarm.cloud().with(|cloud| {
        for segment in cloud.segments() {
            vault.put_segment(segment).unwrap();
        }
    });
    let now = itsanas_store::now_unix();
    for machine in [LAPTOP, PI] {
        let store = swarm.device(machine).store();
        let done = itsanas_store::settle_leftovers(store, &vault, now).unwrap();
        assert_eq!((done.let_go, done.named), (1, 1), "machine {machine}");
    }
    swarm.set_online(VM, true);
    swarm.settle_and_check().unwrap();
    let listing = swarm.agreed_listing().unwrap();
    assert_eq!(listing.len(), 4, "{listing:?}");
    let held = listing
        .iter()
        .find(|path| path.starts_with("deleted.conflict-"));
    let held = swarm.device(VM).read(held.expect("the copy")).unwrap();
    let texts = [b"laptop's".as_slice(), b"pi's"];
    assert_eq!(held.as_deref(), Some(texts[loser]));
}
