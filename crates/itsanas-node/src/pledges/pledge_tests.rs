/// The reserve file holds what is promised and not held, less a round's
/// intake, shrinks as chunks arrive, never grows into the space kept free
/// for the machine's owner, and goes when nothing is left to hold
/// (ROADMAP "Pledges are not reserved", step 2). Sabotage: drop the cap
/// by what is free.
#[test]
fn red_team_the_reserve_holds_the_pledge_and_never_the_owners_last_space() {
    let dir = tempfile::tempdir().expect("tempdir");
    let at = dir.path();
    let small = (10_000, 5_000);
    let len = || super::reserved(at);
    assert_eq!(
        super::reserve_with(at, 100_000, 20_000, u64::MAX, small).unwrap(),
        70_000
    );
    assert_eq!(len(), 70_000, "the file does not hold what it says");
    assert_eq!(
        super::reserve_with(at, 100_000, 50_000, u64::MAX, small).unwrap(),
        40_000
    );
    assert_eq!(
        len(),
        40_000,
        "the reserve did not shrink as chunks arrived"
    );
    assert_eq!(
        super::reserve_with(at, 1_000_000, 0, 5_000 + 3_000, small).unwrap(),
        43_000,
        "the reserve grew into the space kept free for the machine's owner"
    );
    assert_eq!(
        super::reserve_with(at, 1_000_000, 0, 1_000, small).unwrap(),
        39_000,
        "others took the last space, and the reserve gave none back"
    );
    assert_eq!(
        super::reserve_with(at, 100_000, 100_000, u64::MAX, small).unwrap(),
        0
    );
    assert!(
        !at.join(super::RESERVE_FILE).exists(),
        "a reserve with nothing left to hold stayed on the disk"
    );
}

use super::*;

#[test]
fn a_phones_slider_leaves_ten_gb_and_takes_the_others_value_only_if_it_fits() {
    assert_eq!(
        slider_max_gb(30 * GIB),
        20,
        "the slider left the system less than 10 GB"
    );
    assert_eq!(
        slider_max_gb(5 * GIB),
        0,
        "a nearly full phone was offered space it lacks"
    );
    assert_eq!(same_as_others_gb(20 * GIB, 30 * GIB), Some(20));
    assert_eq!(
        same_as_others_gb(21 * GIB, 30 * GIB),
        None,
        "the other machines' value would eat the room kept for the system"
    );
    assert_eq!(
        same_as_others_gb(0, 30 * GIB),
        None,
        "no other machine offers anything"
    );
}

/// ARCHITECTURE §7, "local free space below reserve": the host is about to
/// start failing writes. Sabotage: `<=` in the filter, or no filter.
#[test]
fn red_team_a_disk_below_the_reserve_says_how_little_is_left() {
    assert_eq!(
        below_reserve(Some(RESERVE - 1)),
        Some(RESERVE - 1),
        "a disk under the reserve went unsaid: its next write fails, unwarned"
    );
    assert_eq!(
        below_reserve(Some(RESERVE)),
        None,
        "a disk exactly at the reserve was called low: an alarm over nothing"
    );
    assert_eq!(
        below_reserve(None),
        None,
        "a disk nobody could measure was called full"
    );
}

fn home(base: &Path, name: &str) -> PathBuf {
    let home = base.join(name);
    std::fs::create_dir_all(&home).unwrap();
    // What `Node::exists` looks for.
    std::fs::write(home.join("keystore.bin"), b"x").unwrap();
    home
}

#[test]
fn the_suggested_pledge_is_a_fifth_in_whole_gib_and_capped() {
    assert_eq!(
        suggest_pledge(100 * GIB),
        20 * GIB,
        "a fifth of the free space"
    );
    assert_eq!(
        suggest_pledge(GIB * 7 + 123),
        GIB,
        "rounded down to whole GiB"
    );
    assert_eq!(
        suggest_pledge(GIB),
        0,
        "a nearly full disk is offered nothing"
    );
    assert_eq!(
        suggest_pledge(100_000 * GIB),
        500 * GIB,
        "a huge disk would be suggested more than anybody means to give"
    );
}

/// The Space step's table, in GiB, nothing stored yet. `(capacity, free,
/// others, largest other)` to `(pledge, keep, same)`. A phone with room
/// takes its siblings' pledge; one without gets the formula, never more
/// than half of what it can use, and what it keeps never eats the headroom.
/// Sabotage: drop the `<= half` bound (a 100 GiB copy on a 12 GiB-free
/// phone); take the formula alone (the same value is never suggested);
/// keep without the pledge taken out (the suggestion overfills the disk).
#[test]
fn red_team_a_phone_is_suggested_its_machines_pledge_only_when_it_has_the_room() {
    let config = crate::config::Config::default();
    for ((total, free, others, largest), (pledge, keep, same)) in [
        ((32, 5, 0, 0), (0, 1, false)),
        ((32, 12, 0, 0), (2, 6, false)),
        ((32, 12, 100, 100), (2, 6, false)),
        ((64, 10, 0, 0), (1, 2, false)),
        ((64, 30, 0, 0), (6, 10, false)),
        ((64, 30, 100, 100), (6, 17, false)),
        ((128, 20, 0, 0), (3, 4, false)),
        ((128, 80, 0, 0), (16, 10, false)),
        ((128, 80, 100, 100), (16, 49, false)),
        ((128, 80, 20, 20), (20, 17, true)),
        ((256, 50, 0, 0), (10, 10, false)),
        ((256, 180, 0, 0), (36, 15, false)),
        ((256, 180, 500, 500), (36, 118, false)),
        ((256, 180, 77, 77), (77, 66, true)),
        ((512, 100, 0, 0), (20, 10, false)),
        ((512, 400, 0, 0), (80, 34, false)),
        ((512, 400, 100, 100), (100, 85, true)),
        ((512, 400, 500, 500), (80, 248, false)),
        // Two NAS at 50 each: the sum earns the room, the largest is what
        // "the same" means.
        ((512, 400, 100, 50), (50, 64, true)),
    ] {
        let got = suggest(
            &config,
            total * GIB,
            free * GIB,
            0,
            others * GIB,
            largest * GIB,
        );
        assert_eq!(
            (got.pledge / GIB, got.keep / GIB, got.same_as_other_machines),
            (pledge, keep, same),
            "{total} GiB phone, {free} free, others {others} (largest {largest})"
        );
        let usable = phone_usable(total * GIB, free * GIB, 0);
        assert!(
            got.pledge + got.keep <= usable,
            "the suggestion takes more than the phone can spare: {got:?} of {usable}"
        );
    }
}

/// Files already here count: a budget can release them, and leaving them out
/// reads a phone full of its own account as a phone with no room.
#[test]
fn what_a_phone_already_holds_counts_towards_what_it_can_use() {
    assert_eq!(phone_usable(100 * GIB, 15 * GIB, 0), 5 * GIB);
    assert_eq!(phone_usable(100 * GIB, 15 * GIB, 7 * GIB), 12 * GIB);
    assert_eq!(
        phone_usable(16 * GIB, 5 * GIB, 0),
        3 * GIB,
        "a small disk keeps the fixed headroom, not its tenth"
    );
    assert_eq!(
        phone_usable(32 * GIB, GIB, 0),
        0,
        "less free than the headroom is nothing, not a wrapped number"
    );
}

/// The disk's refusal as a value: fits, does not fit, and not known.
#[test]
fn a_promise_the_disk_cannot_keep_is_refused_with_its_figures() {
    assert_eq!(
        disk_refusal(10 * GIB, Some(20 * GIB), 0, vec![], vec![]),
        None
    );
    assert_eq!(disk_refusal(99 * GIB, None, 0, vec![], vec![]), None);
    let refused = disk_refusal(10 * GIB, Some(4 * GIB), GIB, vec![], vec![])
        .expect("10 GiB on 4 free and 1 held fits");
    assert_eq!(
        (refused.room, refused.free, refused.held),
        (5 * GIB, 4 * GIB, GIB)
    );
    assert_eq!(overcommitted(5, Some(5), Some(10), 0, 0), None);
    assert_eq!(overcommitted(6, Some(5), Some(10), 0, 0), Some(11));
    assert_eq!(overcommitted(6, Some(5), Some(9), 1, 1), None);
    assert_eq!(overcommitted(6, Some(5), None, 0, 0), None);
    assert_eq!(
        overcommitted(11, None, Some(10), 0, 0),
        Some(11),
        "no limit on keep still owes the pledge"
    );
}

/// The daemon publishes its promise several times a round; the same
/// promise inside `PUBLISH_STEP` is not rewritten (a file rewritten for
/// nothing is disk wear), a changed one is at once, and an unchanged one
/// again once the step has passed, so it never reads as stale. Sabotaged
/// (always write): red.
#[test]
fn the_same_promise_is_written_once_a_step_and_a_new_one_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let a = home(dir.path(), ".itsanas-a");
    let shared = dir.path().join("shared");
    publish(&a, Some(&shared), "aa", 30, 0, 100).unwrap();
    publish(&a, Some(&shared), "aa", 30, 0, 100 + PUBLISH_STEP - 1).unwrap();
    assert_eq!(
        own(&a).unwrap().updated,
        100,
        "an unchanged promise was rewritten"
    );
    publish(&a, Some(&shared), "aa", 30, 5, 101).unwrap();
    assert_eq!(
        own(&a).unwrap().held,
        5,
        "a changed promise was not written"
    );
    publish(&a, Some(&shared), "aa", 30, 5, 101 + PUBLISH_STEP).unwrap();
    assert_eq!(
        own(&a).unwrap().updated,
        101 + PUBLISH_STEP,
        "the stamp never moves"
    );
    std::fs::remove_file(shared.join("aa.state")).unwrap();
    publish(&a, Some(&shared), "aa", 30, 5, 102 + PUBLISH_STEP).unwrap();
    assert!(
        shared.join("aa.state").is_file(),
        "a lost shared entry was not written back"
    );
}

#[test]
fn red_team_a_sibling_promise_on_the_same_disk_is_counted() {
    let dir = tempfile::tempdir().unwrap();
    let a = home(dir.path(), ".itsanas-a");
    let b = home(dir.path(), ".itsanas-b");
    publish(&a, None, "aa", 30, 0, 100).unwrap();
    let (found, _) = others(&b, None, "bb", 100);
    assert_eq!(
        room(40, 0, &found),
        10,
        "a second account on one disk saw the first one's 30 as free: both promised the \
         same space, and one of them fails once the chunks arrive"
    );
}

#[test]
fn red_team_a_shared_entry_from_another_container_is_counted_and_a_stale_one_named() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("pledges");
    let a = home(dir.path(), "a-home");
    let b = home(dir.path(), "b-home");
    publish(&a, Some(&shared), "aa", 30, 5, 100).unwrap();
    let (found, stale) = others(&b, Some(&shared), "bb", 100);
    assert_eq!(
        room(40, 0, &found),
        15,
        "a Docker client could not see its neighbour's promise: containers do not share homes"
    );
    assert_eq!(stale, Vec::<String>::new());

    let (found, stale) = others(&b, Some(&shared), "bb", 100 + STALE_AFTER_SECS + 1);
    assert!(
        found.is_empty() && stale.len() == 1,
        "an entry left by a removed container held the disk for ever, or vanished unsaid"
    );
}

#[test]
fn red_team_a_disk_that_filled_up_stops_taking_chunks_before_the_last_byte() {
    let gb = 1024 * 1024 * 1024;
    assert_eq!(
        keepable(30 * gb, 10 * gb, Some(5 * gb)),
        15 * gb - RESERVE,
        "a host kept accepting chunks its disk could not hold, up to the pledge"
    );
    assert_eq!(keepable(30 * gb, 0, Some(100 * gb)), 30 * gb);
    assert_eq!(keepable(30 * gb, 0, None), 30 * gb);
}

/// A vault remounted read-only after disk errors keeps its free space:
/// `keepable` sees room, and only a write finds out. Sabotage: the probe
/// returns Ok without writing.
#[cfg(unix)]
#[test]
fn red_team_a_vault_that_takes_no_write_fails_the_probe() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    probe_write(&vault).expect("a writable vault failed the probe: every host would read red");
    assert_eq!(
        std::fs::read_dir(&vault).unwrap().count(),
        0,
        "the probe left its file in the vault, once a round"
    );

    let set = |mode| std::fs::set_permissions(&vault, std::fs::Permissions::from_mode(mode));
    set(0o555).unwrap();
    // Root writes through 0o555, so there is nothing to refuse it (CI
    // does not run as root).
    let root = std::fs::write(vault.join("as-root"), b"x").is_ok();
    let refused = probe_write(&vault);
    set(0o755).unwrap();
    if root {
        return;
    }
    assert!(
        refused.is_err(),
        "a vault that takes no write passed the probe: its host goes on promising room \
         every push to it fails on"
    );
}

/// A disk that opens the file and refuses what follows: the full quota
/// the doc comment names, here `/dev/full` behind the probe's own name,
/// which takes the `open` and fails the write with ENOSPC (and the flush
/// too). The two tests around this one are refused at the `open`, and
/// would pass a probe that only opened. Sabotage: drop `write_all` and
/// `sync_all`. Dropping one alone stays green -- `/dev/full` refuses
/// both -- so which step catches a real full disk is not tested apart.
#[cfg(target_os = "linux")]
#[test]
fn red_team_a_vault_that_opens_the_file_and_refuses_what_follows_fails_the_probe() {
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/dev/full", dir.path().join(PROBE_FILE)).unwrap();
    assert!(
        probe_write(dir.path()).is_err(),
        "a vault that opens the file and takes none of its bytes passed the probe: a \
         host whose quota is full goes on promising room"
    );
}

/// The write went through and only the removal was refused: on Windows,
/// an indexer or `OneDrive` holding the file open as it closes. That
/// vault keeps every chunk sent to it and must not read CANNOT KEEP.
/// Sabotage: return the removal's error.
#[test]
fn red_team_a_probe_whose_file_could_not_be_removed_still_passes() {
    let dir = tempfile::tempdir().unwrap();
    let refused = probe_write_then(dir.path(), |_| {
        Err(std::io::Error::other("sharing violation (os error 32)"))
    });
    assert!(
        refused.is_ok(),
        "a vault that took the write read unwritable because its probe file stayed open \
         elsewhere: {refused:?}"
    );
}

/// The same on every platform: a vault path that is no directory.
#[test]
fn a_vault_path_that_is_no_directory_fails_the_probe() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    std::fs::write(&vault, b"not a directory").unwrap();
    assert!(
        probe_write(&vault).is_err(),
        "a vault that is a plain file passed the probe: its host reads green"
    );
}

#[test]
fn its_own_entries_are_not_counted_against_itself() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("pledges");
    let a = home(dir.path(), ".itsanas");
    publish(&a, Some(&shared), "aa", 30, 0, 100).unwrap();
    let (found, _) = others(&a, Some(&shared), "aa", 100);
    assert!(
        found.is_empty(),
        "a node counted its own pledge twice and could not keep it"
    );
}

/// The reserve file holds the pledge, so it is free to it: with the reserve on
/// by default, a machine whose reserve took the space it promised read as short
/// of its pledge, in the tray, `status` and the phone (red team 2026-12-06).
#[test]
fn red_team_the_reserve_is_free_to_the_pledge_it_holds() {
    let home = tempfile::tempdir().expect("tempdir");
    let vault = home.path().join("vault");
    std::fs::create_dir_all(&vault).expect("vault");
    let reserve = 1u64 << 30;
    std::fs::File::create(vault.join(RESERVE_FILE))
        .and_then(|file| file.set_len(reserve))
        .expect("reserve");
    let free = fs4::available_space(&vault).expect("free");
    // Promised: what is free now and most of what the reserve holds.
    let pledge = free + reserve - (RESERVE * 2);
    std::fs::write(
        home.path().join(STATE_FILE),
        format!("pledge={pledge}\nheld=0\nupdated=1\n"),
    )
    .expect("state");
    assert_eq!(
        pledge_that_fits(home.path()),
        None,
        "the reserve holding the pledge read as a broken promise"
    );
}
