use super::{LAPTOP, PI, VM, swarm};

// ---------------------------------------------------------------------------
// Deletes
// ---------------------------------------------------------------------------

#[test]
fn a_delete_racing_an_edit_never_destroys_the_edit() {
    // Asymmetric on purpose. An unexpected resurrection costs the user one
    // second; a lost edit is unrecoverable.
    let mut swarm = swarm();

    swarm
        .device(LAPTOP)
        .write("contested.txt", b"original")
        .unwrap();
    swarm.settle_and_check().unwrap();

    swarm.set_online(PI, false);
    swarm.device(LAPTOP).remove("contested.txt").unwrap();
    swarm.device(LAPTOP).publish().unwrap();

    // The Pi, not having seen the delete, edits the file.
    swarm
        .device(PI)
        .write("contested.txt", b"edited while apart")
        .unwrap();

    swarm.set_online(PI, true);
    swarm.settle_and_check().unwrap();

    assert_eq!(
        swarm.device(LAPTOP).read("contested.txt").unwrap(),
        Some(b"edited while apart".to_vec()),
        "a delete concurrent with an edit destroyed the edit"
    );
    assert_eq!(
        swarm.device(PI).read("contested.txt").unwrap(),
        Some(b"edited while apart".to_vec())
    );
}

#[test]
fn a_delete_that_saw_the_edit_is_honoured() {
    // The counterpart to the rule above: a delete is only overridden when it
    // genuinely raced. A normal delete must actually delete, or the product is
    // useless.
    let swarm = swarm();

    swarm
        .device(LAPTOP)
        .write("doomed.txt", b"content")
        .unwrap();
    swarm.settle_and_check().unwrap();

    swarm.device(PI).write("doomed.txt", b"edited").unwrap();
    swarm.settle_and_check().unwrap();

    // The laptop has seen the Pi's edit, and now deletes.
    swarm.device(LAPTOP).remove("doomed.txt").unwrap();
    swarm.settle_and_check().unwrap();

    for device in [LAPTOP, PI, VM] {
        assert_eq!(
            swarm.device(device).read("doomed.txt").unwrap(),
            None,
            "device {device} still holds a file that was deliberately deleted"
        );
    }
    assert_eq!(swarm.agreed_listing().unwrap(), Vec::<String>::new());
}

#[test]
fn an_offline_device_does_not_resurrect_a_file_deleted_while_it_slept() {
    // Without tombstones the returning device re-announces the file it still
    // holds and it comes back from the dead on every machine.
    let mut swarm = swarm();

    swarm
        .device(LAPTOP)
        .write("temp.txt", b"delete me")
        .unwrap();
    swarm.settle_and_check().unwrap();

    // The VM goes to sleep still holding the file.
    swarm.set_online(VM, false);

    swarm.device(LAPTOP).remove("temp.txt").unwrap();
    swarm.settle().unwrap();

    // The VM returns, makes no edit, and simply syncs.
    swarm.set_online(VM, true);
    swarm.settle_and_check().unwrap();

    for device in [LAPTOP, PI, VM] {
        assert_eq!(
            swarm.device(device).read("temp.txt").unwrap(),
            None,
            "device {device} resurrected a deleted file"
        );
    }
}

#[test]
fn re_creating_a_deleted_file_works_and_converges() {
    let swarm = swarm();

    swarm
        .device(LAPTOP)
        .write("phoenix.txt", b"first life")
        .unwrap();
    swarm.settle_and_check().unwrap();
    swarm.device(LAPTOP).remove("phoenix.txt").unwrap();
    swarm.settle_and_check().unwrap();

    swarm
        .device(PI)
        .write("phoenix.txt", b"second life")
        .unwrap();
    swarm.settle_and_check().unwrap();

    for device in [LAPTOP, PI, VM] {
        assert_eq!(
            swarm.device(device).read("phoenix.txt").unwrap().unwrap(),
            b"second life",
            "device {device} did not accept the re-created file"
        );
    }
    assert_eq!(
        swarm.agreed_listing().unwrap(),
        vec!["phoenix.txt".to_owned()]
    );
}

/// Two machines delete the same file apart, and a third hears of both. Each
/// delete replaced the other's trace, so the third swapped between them every
/// round and the account never settled: every round sent the traces again
/// (found 2026-11-24 while writing the trace-keeping choice, whose two
/// machines replace one file apart). The two traces are now one, the union of
/// what both deletes saw. Sabotage: adopt the incoming trace when concurrent.
#[test]
fn red_team_two_machines_deleting_the_same_file_apart_still_settle() {
    let swarm = swarm();
    swarm.device(LAPTOP).write("same.txt", b"bytes").unwrap();
    swarm.settle_and_check().unwrap();
    swarm.device(PI).remove("same.txt").unwrap();
    swarm.device(LAPTOP).remove("same.txt").unwrap();
    swarm
        .settle_and_check()
        .expect("two deletes made apart left the account swapping traces for ever");
    for device in [LAPTOP, PI, VM] {
        assert!(
            swarm.device(device).read("same.txt").unwrap().is_none(),
            "a file both machines deleted came back on device {device}"
        );
    }
}

/// The traces of deletes go after the year an account keeps them, on every
/// machine; the logs that wrote the files stay, and are read whole by the next
/// pull that brings anything. The machine that had deleted a file replayed the
/// others' logs and not its own delete, and had the file again, alone. A file
/// written anew at such a name comes after nothing: the deleted content stood
/// beside it as a conflict, or took the name. Found by the ageing test.
/// Sabotages: look up no delete of this device's own; leave the versions a
/// delete saw in the replay.
#[test]
fn red_team_a_deleted_file_stays_deleted_once_its_trace_is_gone() {
    for (deleter, writer) in [(LAPTOP, PI), (PI, LAPTOP), (VM, VM)] {
        let mut swarm = swarm();
        swarm.device(PI).write("old.txt", b"deleted").unwrap();
        swarm.device(PI).write("name.txt", b"deleted too").unwrap();
        swarm.settle_and_check().unwrap();
        for path in ["old.txt", "name.txt"] {
            assert!(swarm.device(deleter).remove(path).unwrap());
        }
        // One machine sleeps until long after, and still has both files.
        let asleep = (0..3).find(|at| ![deleter, writer].contains(at)).unwrap();
        swarm.set_online(asleep, false);
        swarm.settle().unwrap();

        let later = itsanas_store::now_unix() + 400 * itsanas_store::trash::DAY;
        for machine in [deleter, writer] {
            let store = swarm.device(machine).store();
            store.forget_traces_before(later).unwrap();
        }
        swarm.device(writer).write("name.txt", b"anew").unwrap();
        swarm.set_online(asleep, true);
        swarm.settle_and_check().unwrap();

        for machine in [LAPTOP, PI, VM] {
            let device = swarm.device(machine);
            assert_eq!(
                (device.list().unwrap(), device.read("name.txt").unwrap()),
                (vec!["name.txt".to_owned()], Some(b"anew".to_vec())),
                "deleted by {deleter}, written anew by {writer}, on {machine}"
            );
        }
    }
}

/// The copy a conflict left, once deleted, is not made again from the logs of
/// the conflict when the trace of its delete is gone. Found by the ageing test.
/// Nor on a machine whose index is of a version that did not note it as over.
/// Sabotage: look up no delete of a copy in the replay.
#[test]
fn red_team_a_deleted_conflict_copy_is_not_made_again_once_its_trace_is_gone() {
    for deleter in [LAPTOP, PI, VM] {
        let mut swarm = swarm();
        swarm.set_online(PI, false);
        // Twice: the first version is not the one set aside in its place.
        for content in [b"first".as_slice(), b"laptop"] {
            swarm.device(LAPTOP).write("a.txt", content).unwrap();
        }
        swarm.settle().unwrap();
        swarm.set_online(LAPTOP, false);
        swarm.set_online(PI, true);
        for content in [b"one".as_slice(), b"pi"] {
            swarm.device(PI).write("a.txt", content).unwrap();
        }
        swarm.set_online(LAPTOP, true);
        swarm.settle_and_check().unwrap();
        let both = swarm.agreed_listing().unwrap();
        let copy = both.iter().find(|path| *path != "a.txt").unwrap();
        assert!(swarm.device(deleter).remove(copy).unwrap());
        swarm.settle_and_check().unwrap();

        let later = itsanas_store::now_unix() + 400 * itsanas_store::trash::DAY;
        for machine in [LAPTOP, PI, VM] {
            let store = swarm.device(machine).store();
            store.forget_traces_before(later).unwrap();
        }
        swarm.settle_and_check().unwrap();
        assert_eq!(swarm.agreed_listing().unwrap(), ["a.txt"], "by {deleter}");

        for machine in [LAPTOP, PI, VM] {
            let store = swarm.device(machine).store();
            store.forget_traces_before(later).unwrap();
            store.forget_set_aside_for_testing("a.txt").unwrap();
        }
        swarm.settle_and_check().unwrap();
        assert_eq!(swarm.agreed_listing().unwrap(), ["a.txt"], "by {deleter}");
    }
}
