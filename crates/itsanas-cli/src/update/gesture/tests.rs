//! The one press, against notes as a cut, a sleep or another version left
//! them.

use super::*;

const NOW: u64 = 1_800_000_000;

fn version(text: &str) -> Version {
    Version::parse(text).expect("a version")
}

fn noted(step: Step, at: u64) -> State {
    State {
        percent: Some(40),
        ..State::new(step, Some(version("9.0.0")), at)
    }
}

fn keep(home: &Path, state: State) {
    write(&[home.to_owned()], state);
}

/// Every step reads back as it was written, and what is not a note reads as
/// none. Sabotage: drop a step from `of_json`.
#[test]
fn every_step_reads_back_and_a_damaged_note_says_nothing() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    let steps = [
        Step::Looking,
        Step::Downloading,
        Step::Restarting,
        Step::Done,
        Step::Latest,
    ]
    .into_iter()
    .chain(Trouble::ALL.map(|(why, _)| Step::Failed(why)));
    for step in steps {
        keep(home, noted(step, NOW));
        assert_eq!(state(home, NOW + 1), Some(noted(step, NOW)));
    }
    for text in ["", "{", "[]", "{\"step\":\"dancing\",\"at\":1}"] {
        std::fs::write(home.join(STATE_FILE), text).expect("write");
        assert_eq!(state(home, NOW), None, "{text}");
    }
}

/// The update ended half way: a note nobody writes any more says so and
/// offers it again, unless the version it brought is the one reading it. An
/// ending is not said for ever, and a clock set back says nothing. Sabotage:
/// believe a note of any age.
#[test]
fn red_team_an_update_ended_half_way_is_said_and_never_shown_as_going_on() {
    let running = version("0.2.0");
    let late = NOW + LOST_AFTER + 1;
    for step in [Step::Looking, Step::Downloading, Step::Restarting] {
        let note = noted(step, NOW);
        let at = |now| note.settled(now, running).map(|state| state.step);
        assert_eq!(at(NOW + LOST_AFTER), Some(step));
        assert_eq!(at(late), Some(Step::Failed(Trouble::Lost)));
        assert_eq!(
            note.settled(late, version("9.0.0")).map(|state| state.step),
            Some(Step::Done),
            "the version it brought runs"
        );
        assert_eq!(at(NOW + 2 * FAILED_FOR), None);
        assert_eq!(at(NOW - 1), None, "from a clock ahead");
    }
    let failed = noted(Step::Failed(Trouble::Network), NOW);
    assert!(failed.settled(NOW + 3600, running).is_some());
    assert!(failed.settled(NOW + 3600, version("9.0.0")).is_none());
}

/// Each failure says that nothing was lost or changed, in each language, and
/// no word of the trade. Sabotage: say `curl`'s words.
#[test]
fn every_failure_says_that_nothing_was_lost_in_plain_words() {
    for (why, _) in Trouble::ALL {
        let [en, fr, zh] = noted(Step::Failed(why), NOW).said();
        assert!(
            en.contains("othing was lost") || en.contains("Nothing was changed"),
            "{en}"
        );
        assert!(
            fr.contains("ien n’est perdu") || fr.contains("Rien n’a changé"),
            "{fr}"
        );
        assert!(
            zh.contains("没有丢失") || zh.contains("没有任何改动"),
            "{zh}"
        );
        for text in [en, fr, zh] {
            for trade in ["curl", "daemon", "manifest", "itsanas ", "{"] {
                assert!(!text.contains(trade), "{text}");
            }
        }
    }
    let downloading = noted(Step::Downloading, NOW).said();
    assert!(downloading.iter().all(|text| text.ends_with(" 40 %")));
}

/// What `check` and `install` answer is told apart by what a person can do
/// about it. The words are read off the errors themselves, in
/// `update/tests.rs` (`an_update_cut_at_each_step_says_so_and_the_next_press_ends_it`).
#[test]
fn a_reason_is_what_a_person_can_act_on() {
    for (said, why) in [
        (
            "the network was cut during the download; nothing was changed (x: curl: (56) reset)",
            Trouble::Network,
        ),
        (
            "could not download x: curl: (23) Failure writing output to destination",
            Trouble::Room,
        ),
        (
            "could not download x: could not run curl (none); is it installed?",
            Trouble::Other,
        ),
        (
            "this program was not installed from a release (no release 0.1.0)",
            Trouble::Source,
        ),
        (
            "this release is not signed by the ITSaNAS release key: do not install it",
            Trouble::Other,
        ),
    ] {
        assert_eq!(Trouble::of(said), why, "{said}");
    }
}

/// The three things a tray draws, one at a time, in the order a person meets
/// them. Sabotage: tell the news before the update that is ready.
#[test]
fn a_tray_is_told_what_is_ready_then_at_work_then_new() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    let kind = |text: &str| {
        text.split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    news::note(home, Version::running(), false);
    assert_eq!(brief(home, NOW, 0), "", "nothing to say");

    std::fs::write(home.join(super::super::NOTICE_FILE), "99.1.0\n").expect("notice");
    let ready = brief(home, NOW, 1);
    let lines: Vec<&str> = ready.lines().collect();
    assert_eq!(lines.len(), 4, "{ready}");
    assert_eq!(lines[0], "ready 99.1.0");
    assert_eq!(lines[1], "ITSaNAS 99.1.0 est prêt : l’installer");

    keep(home, noted(Step::Downloading, NOW));
    let busy = brief(home, NOW + 1, 0);
    assert_eq!(
        busy,
        "busy\nDownloading ITSaNAS 9.0.0… You can go on working. 40 %\n"
    );
    keep(home, noted(Step::Failed(Trouble::Network), NOW));
    let again = brief(home, NOW + 1, 0);
    assert!(again.starts_with("ready 99.1.0\nTry again: "), "{again}");
    // The daily look has not found it, and the press that failed knows it.
    std::fs::remove_file(home.join(super::super::NOTICE_FILE)).expect("remove");
    assert!(brief(home, NOW + 1, 0).starts_with("ready 9.0.0\n"));
    assert_eq!(kind(&brief(home, NOW + 2 * FAILED_FOR, 0)), "");
}

/// The language chosen in the page is the tray's; a system's is a hint and
/// one ITSaNAS does not speak is English.
#[test]
fn a_tray_speaks_the_language_chosen_in_the_page() {
    let home = tempfile::tempdir().expect("home");
    let of = |asked| language(Some(home.path()), asked);
    assert_eq!(of(None), 0);
    assert_eq!(of(Some("fr_FR.UTF-8")), 1);
    assert_eq!(of(Some("zh-Hans")), 2);
    assert_eq!(of(Some("de")), 0);
    assert_eq!(of(Some("é")), 0);
    std::fs::write(home.path().join("language"), "fr\n").expect("write");
    assert_eq!(of(Some("en-US")), 1);
}

/// While it works the note is written again with what has arrived, in every
/// home; once ended it stays. Sabotage: note the first home only.
#[test]
fn the_note_follows_the_download_in_every_home() {
    let dir = tempfile::tempdir().expect("dir");
    let homes: Vec<PathBuf> = ["a", "b"].map(|name| dir.path().join(name)).into();
    for home in &homes {
        std::fs::create_dir(home).expect("home");
    }
    let file = dir.path().join("arriving");
    std::fs::write(&file, [0; 50]).expect("half");
    let progress = Progress::start(homes.clone());
    progress.downloading(version("9.0.0"), file, 100);
    let now = itsanas_discover::now_unix;
    let mut seen = None;
    for _ in 0..200 {
        seen = state(&homes[1], now()).and_then(|state| state.percent);
        if seen.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(seen, Some(50));
    progress.end(Step::Failed(Trouble::Network));
    for home in &homes {
        let last = state(home, now()).expect("a note");
        assert_eq!(last.step, Step::Failed(Trouble::Network));
        assert_eq!(last.version, Some(version("9.0.0")));
        assert_eq!(to_json(home, now())["again"], true);
    }
}

/// Two presses, or a press beside the daily install: one works. Sabotage:
/// let the second in.
#[test]
fn red_team_two_updates_never_write_one_download() {
    let home = tempfile::tempdir().expect("home");
    let homes = [home.path().to_owned()];
    let first = alone(&homes).expect("nobody else");
    assert!(alone(&homes).is_err(), "two at once");
    drop(first);
    assert!(alone(&homes).is_ok(), "held after its end");
}

/// Audit, 2026-12-23: a start that took longer than the wait was said not to
/// have come back, for a day, on a machine that ran the new version. Sabotage:
/// `awake` does nothing.
#[test]
fn red_team_a_daemon_that_starts_ends_the_note_saying_it_did_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path();
    let mut state = noted(Step::Failed(Trouble::Asleep), NOW);
    state.version = Some(Version::running());
    write(&[home.to_owned()], state);
    assert!(super::state(home, NOW + 1).is_some());
    awake(home);
    assert_eq!(super::state(home, NOW + 1), None);
    // One that says something else stays.
    state.step = Step::Failed(Trouble::Network);
    state.version = Some(version("9.0.0"));
    write(&[home.to_owned()], state);
    awake(home);
    assert!(super::state(home, NOW + 1).is_some());
}
