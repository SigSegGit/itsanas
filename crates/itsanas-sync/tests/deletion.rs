//! Deletes between machines with different rules (HANDOVER §8 13): the
//! account's trash, Protect, and rules that every machine reads alike.
//!
//! Deterministic, like `convergence/`: the same swarm, no clock but the
//! store's.

use itsanas_store::Operation;
use itsanas_store::deletion::{self, Mode, Receive, Rules};
use itsanas_sync::sim::Swarm;

const PHONE: usize = 0;
const PC: usize = 1;

fn swarm() -> Swarm {
    Swarm::new(3).expect("a three-device swarm")
}

fn now() -> u64 {
    itsanas_store::now_unix()
}

/// A file in the account's trash is on every machine's trash list, still a file
/// of the account, and a restore from the other machine brings it back for
/// both. Sabotage: drop the marker write in `deletion::trash_shared`.
#[test]
fn red_team_a_file_trashed_on_one_machine_is_restored_from_another() {
    let swarm = swarm();
    swarm.device(PHONE).write("photo.jpg", b"pixels").unwrap();
    swarm.settle_and_check().unwrap();

    deletion::trash_shared(swarm.device(PHONE).store(), "photo.jpg", now(), 30).unwrap();
    swarm.settle_and_check().unwrap();
    assert!(
        deletion::shared_known_here(swarm.device(PC).store())
            .unwrap()
            .contains_key("photo.jpg"),
        "the computer does not see the file the phone put in the account's trash"
    );
    assert_eq!(
        swarm.device(PC).read("photo.jpg").unwrap().as_deref(),
        Some(&b"pixels"[..]),
        "a trashed file left the account before anybody emptied the trash"
    );

    deletion::restore_shared_known(swarm.device(PC).store(), "photo.jpg").unwrap();
    swarm.device(PC).store().flush_segment().unwrap();
    swarm.settle_and_check().unwrap();
    assert!(
        deletion::shared_known_here(swarm.device(PHONE).store())
            .unwrap()
            .is_empty(),
        "a restore on the computer left the file in the phone's trash"
    );
}

/// Second audit, 2026-12-26: a machine off since before the file was put back
/// comes home after the day it was to leave the trash, and deletes what was due
/// before it hears of anything. The file stayed what it was, so that delete
/// came after it on every machine, weeks after the person had it back.
/// Sabotage: restore by taking the marker away alone.
#[test]
fn red_team_a_file_put_back_outlives_the_purge_of_a_machine_that_was_off() {
    let mut swarm = swarm();
    let off = 2;
    swarm.device(PHONE).write("photo.jpg", b"pixels").unwrap();
    swarm.settle_and_check().unwrap();
    deletion::trash_shared(swarm.device(PHONE).store(), "photo.jpg", now(), 30).unwrap();
    swarm.settle_and_check().unwrap();

    swarm.set_online(off, false);
    deletion::restore_shared_known(swarm.device(PC).store(), "photo.jpg").unwrap();
    swarm.settle().unwrap();
    // What `purge_many` writes, from what this machine knows.
    let late = swarm.device(off).store();
    late.remove_file("photo.jpg").unwrap();
    deletion::restore_shared_known(late, "photo.jpg").unwrap();
    late.flush_segment().unwrap();
    swarm.set_online(off, true);
    swarm.settle_and_check().unwrap();
    for machine in [PHONE, PC, off] {
        let read = swarm.device(machine).read("photo.jpg").unwrap();
        assert_eq!(read.as_deref(), Some(&b"pixels"[..]), "{machine}");
        let trash = deletion::shared_known_here(swarm.device(machine).store());
        assert!(trash.unwrap().is_empty(), "{machine}");
    }
}

/// A file edited on another machine after it was trashed is that machine's
/// newer file: it leaves the trash rather than being purged with it, and an
/// untouched trashed file stays in. Sabotage: `deletion::edited` keeps nothing.
#[test]
fn red_team_an_edit_made_elsewhere_takes_a_trashed_file_out_of_the_trash() {
    let swarm = swarm();
    swarm
        .device(PHONE)
        .write("notes.txt", b"first draft")
        .unwrap();
    swarm
        .device(PHONE)
        .write("old.txt", b"nobody wants this")
        .unwrap();
    swarm.settle_and_check().unwrap();

    let phone = swarm.device(PHONE).store();
    deletion::trash_shared(phone, "notes.txt", now(), 30).unwrap();
    deletion::trash_shared(phone, "old.txt", now(), 30).unwrap();
    phone.flush_segment().unwrap();
    // The computer, not yet told, edits the note; then both learn of each other.
    swarm
        .device(PC)
        .write("notes.txt", b"second draft, much longer")
        .unwrap();
    swarm.settle_and_check().unwrap();

    let taken = deletion::untrash_edited_known(phone).unwrap();
    phone.flush_segment().unwrap();
    swarm.settle_and_check().unwrap();
    assert_eq!(
        taken,
        ["notes.txt"],
        "an edit made on the computer stayed in the phone's trash: the purge would delete it"
    );
    let left = deletion::shared_known_here(swarm.device(PC).store()).unwrap();
    assert!(
        !left.contains_key("notes.txt"),
        "the edited note is still in the account's trash on the computer"
    );
    assert!(
        left.contains_key("old.txt"),
        "a file nobody touched left the trash: deleting it did nothing"
    );
    assert_eq!(
        swarm.device(PHONE).read("notes.txt").unwrap().as_deref(),
        Some(&b"second draft, much longer"[..]),
        "the edit is not the file the account keeps"
    );
}

/// A machine that protects keeps, for its days, what another deleted outright,
/// and publishing it again brings it back on both. Sabotage: return early in
/// `deletion::protect`.
#[test]
fn red_team_a_direct_delete_elsewhere_is_kept_by_a_machine_that_protects() {
    let swarm = swarm();
    swarm
        .device(PHONE)
        .write("screenshot.png", b"kept by the pc")
        .unwrap();
    swarm.settle_and_check().unwrap();

    swarm.device(PHONE).remove("screenshot.png").unwrap();
    swarm.settle_and_check().unwrap();
    let pc = swarm.device(PC).store();
    assert!(
        deletion::protected(pc.root()).contains_key("screenshot.png"),
        "the computer kept nothing of a file the phone deleted outright"
    );

    assert!(deletion::restore_protected(pc, "screenshot.png").unwrap());
    swarm.settle_and_check().unwrap();
    assert_eq!(
        swarm
            .device(PHONE)
            .read("screenshot.png")
            .unwrap()
            .as_deref(),
        Some(&b"kept by the pc"[..]),
        "a protected file published again did not come back on the phone"
    );
}

/// Audit, 2026-12-23: a delete read again (a log replayed from its start) after
/// the file was written anew listed the live file as deleted, and put it in the
/// place of the copy kept. Sabotage: `deletion::protect` without the version.
#[test]
fn red_team_a_delete_read_again_leaves_the_copy_kept_as_it_was() {
    let swarm = swarm();
    let pc = swarm.device(PC).store();
    swarm.device(PHONE).write("letter.txt", b"first").unwrap();
    swarm.settle_and_check().unwrap();
    let first = pc.stat("letter.txt").unwrap().expect("here");
    swarm.device(PHONE).remove("letter.txt").unwrap();
    swarm.settle_and_check().unwrap();
    swarm.device(PHONE).write("letter.txt", b"second").unwrap();
    swarm.settle_and_check().unwrap();

    let phone = swarm.device(PHONE).store().device_id();
    let mut version = first.version.clone();
    version.observe(phone, first.version.get(&phone) + 1);
    let again = itsanas_store::Operation::Remove {
        path: "letter.txt".to_owned(),
        version,
    };
    let kept = || {
        let protected = deletion::protected(pc.root());
        protected
            .get("letter.txt")
            .map(|(_, entry)| entry.content_hash)
    };
    let before = kept();
    deletion::protect(pc, &phone, &again, itsanas_store::now_unix()).unwrap();
    assert_eq!(kept(), before, "what was kept changed");
    let live = pc.stat("letter.txt").unwrap().expect("written anew");
    assert_ne!(
        kept(),
        Some(live.content_hash),
        "a live file took the place of the copy kept"
    );
}

/// A protected record that exists but cannot be read stops garbage collection
/// and is not replaced by the next protect: the files it keeps stay
/// recoverable. Sabotage: `deletion::read_protected` answers an empty record
/// for any error.
#[test]
fn red_team_an_unreadable_protected_record_stops_gc_and_is_not_overwritten() {
    let swarm = swarm();
    let phone = swarm.device(PHONE);
    phone
        .write("report.pdf", b"kept for days by the pc")
        .unwrap();
    phone
        .write("later.txt", b"deleted after the record broke")
        .unwrap();
    swarm.settle_and_check().unwrap();
    phone.remove("report.pdf").unwrap();
    swarm.settle_and_check().unwrap();

    let pc = swarm.device(PC).store();
    let record = deletion::protected(pc.root());
    let chunks = record["report.pdf"].1.chunks.clone();
    assert!(
        !chunks.is_empty(),
        "the protected file holds no chunk to keep"
    );
    std::fs::write(pc.root().join("protected"), [0xFF; 7]).unwrap();

    assert!(
        pc.collect_garbage(std::time::Duration::ZERO).is_err(),
        "garbage collection ran on a protected record it could not read"
    );
    assert!(
        chunks.iter().all(|chunk| pc.has_chunk(chunk)),
        "garbage collection removed the chunks of a protected file"
    );
    let later = pc.stat("later.txt").unwrap().expect("a file here");
    let remove = Operation::Remove {
        path: "later.txt".to_owned(),
        version: later.version,
    };
    assert!(
        deletion::protect(pc, &phone.store().device_id(), &remove, now()).is_err(),
        "protect replaced a record it could not read, losing what it kept"
    );
    assert_eq!(
        std::fs::read(pc.root().join("protected")).unwrap(),
        [0xFF; 7],
        "the unreadable record was overwritten"
    );
}

/// A machine set to apply keeps nothing, and a file deleted out of the
/// account's trash is protected by nobody: it had its days already.
/// Sabotage: drop the `trashed` check in `deletion::protect`.
#[test]
fn red_team_nothing_is_protected_out_of_the_trash_or_on_a_machine_that_applies() {
    let swarm = swarm();
    for path in ["emptied.txt", "applied.txt"] {
        swarm.device(PHONE).write(path, b"bytes").unwrap();
    }
    swarm.settle_and_check().unwrap();

    let phone = swarm.device(PHONE).store();
    deletion::trash_shared(phone, "emptied.txt", now(), 30).unwrap();
    phone.flush_segment().unwrap();
    swarm.settle_and_check().unwrap();
    // Out of the trash for good: the tombstone first, then the marker.
    phone.remove_file("emptied.txt").unwrap();
    phone.flush_segment().unwrap();
    deletion::restore_shared_known(phone, "emptied.txt").unwrap();
    phone.flush_segment().unwrap();
    swarm.settle_and_check().unwrap();
    assert!(
        !deletion::protected(swarm.device(PC).store().root()).contains_key("emptied.txt"),
        "a file emptied from the trash was kept again: the trash never really empties"
    );

    deletion::set_rules_known(
        swarm.device(PC).store(),
        Some(&Rules {
            receive: Receive::Apply,
            ..Rules::default()
        }),
    )
    .unwrap();
    swarm.device(PHONE).remove("applied.txt").unwrap();
    swarm.settle_and_check().unwrap();
    assert!(
        !deletion::protected(swarm.device(PC).store().root()).contains_key("applied.txt"),
        "a machine set to apply still kept a deleted file"
    );
}

/// The daemon notes the trash at every look, every two seconds on a small
/// account: a note that says what it said is not written again, each write
/// being two syncs of the disk. One that changed, or went, is. Sabotage:
/// always write; never write once a note is there.
#[test]
fn red_team_the_noted_trash_is_written_only_when_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let note = |paths: &[&str]| {
        let shared = paths.iter().map(|path| ((*path).to_owned(), 7)).collect();
        deletion::note_shared(dir.path(), &shared).unwrap();
    };
    let file = dir.path().join("trash-shared");
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    note(&["a.txt"]);
    let open = std::fs::File::options().write(true).open(&file).unwrap();
    open.set_modified(long_ago).unwrap();
    drop(open);

    note(&["a.txt"]);
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(modified, long_ago, "the same trash was written again");

    note(&["a.txt", "b.txt"]);
    assert_eq!(
        deletion::noted_shared(dir.path()).len(),
        2,
        "a change waits"
    );
    note(&[]);
    assert!(deletion::noted_shared(dir.path()).is_empty());
    std::fs::remove_file(&file).unwrap();
    note(&[]);
    assert!(file.exists(), "a note that went was not written again");
}

/// A machine whose index holds no trash marker (a phone that downloads
/// nothing) still knows from its noted trash that a delete emptied the trash,
/// and keeps nothing. Sabotage: drop the noted trash from `deletion::protect`.
#[test]
fn red_team_a_machine_without_the_marker_still_keeps_nothing_emptied_from_the_trash() {
    let swarm = swarm();
    swarm.device(PHONE).write("emptied.txt", b"bytes").unwrap();
    swarm.settle_and_check().unwrap();
    let pc = swarm.device(PC).store();
    deletion::note_shared(
        pc.root(),
        &std::collections::BTreeMap::from([("emptied.txt".to_owned(), now())]),
    )
    .unwrap();
    swarm.device(PHONE).remove("emptied.txt").unwrap();
    swarm.settle_and_check().unwrap();
    assert!(
        !deletion::protected(pc.root()).contains_key("emptied.txt"),
        "a file emptied from the trash was kept for days by a machine that held no marker"
    );
}

/// A file restored from the account's trash and then deleted outright is a
/// delete like any other, and a machine that protects keeps it. A machine
/// that downloads nothing reads the trash it last noted: until its next note,
/// that note still named the restored file, and the outright delete read as
/// the trash being emptied, so nothing was kept (§8 13, "Left"). Sabotage:
/// leave the note alone when a marker goes while its file stays.
#[test]
fn red_team_a_file_restored_then_deleted_outright_is_protected_before_the_next_note() {
    let swarm = swarm();
    swarm.device(PHONE).write("lettre.txt", b"words").unwrap();
    swarm.settle_and_check().unwrap();
    let phone = swarm.device(PHONE).store();
    let due = now() + 30 * 24 * 3600;
    deletion::trash_shared(phone, "lettre.txt", now(), 30).unwrap();
    swarm.settle_and_check().unwrap();
    let pc = swarm.device(PC).store();
    deletion::note_shared(
        pc.root(),
        &std::collections::BTreeMap::from([("lettre.txt".to_owned(), due)]),
    )
    .unwrap();

    deletion::restore_shared_known(phone, "lettre.txt").unwrap();
    phone.flush_segment().unwrap();
    swarm.settle_and_check().unwrap();
    assert!(
        !deletion::noted_shared(pc.root()).contains_key("lettre.txt"),
        "a file restored elsewhere is still noted as in the trash here"
    );
    swarm.device(PHONE).remove("lettre.txt").unwrap();
    swarm.settle_and_check().unwrap();
    assert!(
        deletion::protected(pc.root()).contains_key("lettre.txt"),
        "a file restored and then deleted outright was let go: the stale note read it as emptied from the trash"
    );
}

/// How long traces are kept is the account's choice, not a machine's: one
/// machine forgetting earlier is enough for a machine that was off to bring a
/// deleted file back through it. Set on the phone, the computer reads it; two
/// choices made apart read as the one that keeps more, on both. Sabotage:
/// read the first choice instead of the most protective.
#[test]
fn red_team_how_long_traces_are_kept_is_one_choice_for_the_whole_account() {
    use itsanas_store::traces::{self, Keep};
    let swarm = swarm();
    let (phone, pc) = (swarm.device(PHONE).store(), swarm.device(PC).store());
    assert_eq!(
        traces::known_here(pc).unwrap(),
        Keep::For(365),
        "the default is not a year"
    );

    traces::set_known(phone, Keep::For(30)).unwrap();
    swarm.settle_and_check().unwrap();
    assert_eq!(
        traces::known_here(pc).unwrap(),
        Keep::For(30),
        "a choice made on the phone did not reach the computer"
    );

    traces::set_known(pc, Keep::Forever).unwrap();
    traces::set_known(phone, Keep::For(10)).unwrap();
    swarm.settle_and_check().unwrap();
    for (name, store) in [("phone", phone), ("computer", pc)] {
        assert_eq!(
            traces::known_here(store).unwrap(),
            Keep::Forever,
            "the {name} read a shorter choice made apart over keeping forever"
        );
    }
    assert!(
        swarm
            .device(PC)
            .store()
            .list()
            .unwrap()
            .iter()
            .all(|path| !path.starts_with(traces::PREFIX)
                || path.ends_with("never")
                || path.ends_with("10")),
        "a choice left a file nobody reads"
    );
}

/// A trace goes once it is older than the account keeps, at most once a day,
/// and never while the account keeps them for ever. Sabotage: sweep whatever
/// the date of the last sweep; or sweep under `Forever`.
#[test]
fn red_team_traces_go_after_their_days_once_a_day_and_never_when_kept_for_ever() {
    use itsanas_store::traces::{self, Keep};
    let swarm = swarm();
    let dir = tempfile::tempdir().expect("vault dir");
    let vault = itsanas_store::Vault::open(dir.path().join("vault")).expect("vault");
    let phone = swarm.device(PHONE).store();
    swarm.device(PHONE).write("old.txt", b"bytes").unwrap();
    swarm.device(PHONE).remove("old.txt").unwrap();
    phone.flush_segment().unwrap();
    let day = 24 * 3600;

    traces::set_known(phone, Keep::Forever).unwrap();
    let later = now() + 2000 * day;
    assert_eq!(
        traces::sweep(phone, &vault, later).unwrap(),
        0,
        "a trace went while the account keeps them for ever"
    );

    traces::set_known(phone, Keep::For(10)).unwrap();
    // Two traces: the file's, and the choice `never` the new choice replaced.
    assert_eq!(
        traces::sweep(phone, &vault, later + day).unwrap(),
        2,
        "a trace older than the account keeps stayed"
    );
    swarm.device(PHONE).write("old2.txt", b"bytes").unwrap();
    swarm.device(PHONE).remove("old2.txt").unwrap();
    phone.flush_segment().unwrap();
    assert_eq!(
        traces::sweep(phone, &vault, later + day + 3600).unwrap(),
        0,
        "a second sweep the same day ran: every round would walk every trace"
    );
}

/// Each machine's rules are read the same everywhere, two changes made apart
/// settle on the one that keeps more, and "apply to all" leaves one set.
/// Sabotage: make `rules_under` take the first record instead of the most
/// protective.
#[test]
fn red_team_rules_are_read_alike_everywhere_and_a_tie_keeps_more() {
    let swarm = swarm();
    let phone = swarm.device(PHONE).store();
    let local = Rules {
        mode: Mode::Local,
        ..Rules::default()
    };
    deletion::set_rules_known(phone, Some(&local)).unwrap();
    swarm.settle_and_check().unwrap();
    let pc = swarm.device(PC).store();
    let phone_id = phone.device_id().to_hex();
    assert_eq!(
        deletion::rules_known_here(pc).unwrap(),
        Rules::default(),
        "the phone's own rules changed the computer's"
    );
    let reserved: Vec<String> = pc
        .list()
        .unwrap()
        .into_iter()
        .filter(|path| path.contains(&phone_id))
        .collect();
    assert_eq!(
        reserved,
        [format!(".itsanas/machines/{phone_id}/{}", local.to_word())],
        "the computer does not know the phone's rules"
    );

    // Two account defaults written apart: both machines read the one that keeps more.
    let loose = Rules {
        mode: Mode::Direct,
        receive: Receive::Apply,
        ..Rules::default()
    };
    phone
        .write_file(&format!(".itsanas/account/{}", loose.to_word()), b"")
        .unwrap();
    pc.write_file(
        &format!(".itsanas/account/{}", Rules::default().to_word()),
        b"",
    )
    .unwrap();
    swarm.settle_and_check().unwrap();
    deletion::set_rules_known(phone, None).unwrap();
    swarm.settle_and_check().unwrap();
    for device in [PHONE, PC] {
        assert_eq!(
            deletion::rules_known_here(swarm.device(device).store()).unwrap(),
            Rules::default(),
            "device {device} read the looser of two defaults written apart"
        );
    }
}

/// A machine that protects what another deletes would list by its name, for
/// thirty days, a file that went into a private folder; and keeps a file made
/// since under that name. Sabotage: drop the look at `private::was_moved_in` in
/// `deletion::protect`; or have it look at the name alone.
#[test]
fn red_team_a_file_gone_into_a_private_folder_is_not_kept_in_clear_elsewhere() {
    let swarm = swarm();
    swarm.device(PHONE).write("secret.jpg", b"pixels").unwrap();
    swarm.device(PHONE).write("plain.jpg", b"others").unwrap();
    swarm.settle_and_check().unwrap();
    let phone = swarm.device(PHONE).store();
    let sealed = phone.stat("secret.jpg").unwrap().expect("there");
    assert!(itsanas_store::private::went(phone, "secret.jpg", &sealed).unwrap());
    phone.flush_segment().unwrap();
    swarm.device(PHONE).remove("plain.jpg").unwrap();
    swarm.settle_and_check().unwrap();
    let pc = swarm.device(PC).store();
    assert!(pc.stat("secret.jpg").unwrap().is_none());
    let kept: Vec<String> = deletion::protected(pc.root()).into_keys().collect();
    assert_eq!(kept, ["plain.jpg"], "what this machine lists as deleted");

    // Another file of that name is one like any other.
    let phone = swarm.device(PHONE);
    phone.write("secret.jpg", b"another").unwrap();
    swarm.settle_and_check().unwrap();
    swarm.device(PHONE).remove("secret.jpg").unwrap();
    swarm.settle_and_check().unwrap();
    let kept = deletion::protected(pc.root());
    assert!(kept.contains_key("secret.jpg"), "deleted for good at once");
}
