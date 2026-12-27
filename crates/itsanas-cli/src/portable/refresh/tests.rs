use super::*;
use crate::portable::{CMD, make_with};

const NAMES: [&str; 5] = [
    "itsanas-x86_64-pc-windows-msvc.exe",
    "itsanas-aarch64-apple-darwin",
    "itsanas-x86_64-apple-darwin",
    "itsanas-x86_64-unknown-linux-gnu",
    "itsanas-aarch64-unknown-linux-gnu",
];

fn version(text: &str) -> Version {
    Version::parse(text).expect("version")
}

/// Programs that hold `text`, as a release's.
fn programs(text: &'static str) -> impl Fn(&Path) -> Result<Vec<String>> {
    move |to| {
        std::fs::create_dir_all(to).expect("dir");
        for name in NAMES {
            std::fs::write(to.join(name), text).expect("program");
        }
        Ok(NAMES.map(str::to_owned).to_vec())
    }
}

/// A copy in `place`, its programs from `old`.
fn copy(place: &Path, old: &str) -> PathBuf {
    std::fs::create_dir_all(place).expect("place");
    make_with(place, programs("old")).expect("made");
    let root = place.join(DIR);
    assert_eq!(version_of(&root), Some(Version::running()), "not written");
    mark(&root, Some(version(old))).expect("marked");
    root
}

fn program(root: &Path) -> String {
    std::fs::read_to_string(root.join("bin").join(NAMES[1])).expect("program")
}

fn in_bin(root: &Path) -> usize {
    std::fs::read_dir(root.join("bin")).expect("bin").count()
}

/// Two accounts on one drive, one from before the version was written down,
/// and one folder the person renamed: one call finds them all, fetches once,
/// and changes programs and launchers only. Again, it fetches nothing.
#[test]
fn every_copy_on_the_drives_is_brought_to_this_version_and_keeps_its_home() {
    let drive = tempfile::tempdir().expect("drive");
    let first = copy(drive.path(), "0.1.1");
    let second = copy(&drive.path().join("ITSaNAS-camille"), "0.1.1");
    mark(&second, None).expect("as 0.1.23 wrote it");
    let third = drive.path().join("My files on a key");
    std::fs::rename(copy(&drive.path().join("x"), "0.1.1"), &third).expect("renamed");
    std::fs::write(first.join("ITSaNAS.cmd"), "an older launcher").expect("old launcher");
    std::fs::write(first.join("home").join("keystore.bin"), "sealed").expect("keys");
    std::fs::create_dir_all(first.join("Fichiers")).expect("files");
    std::fs::write(first.join("Fichiers").join("a.txt"), "mine").expect("file");

    let fetched = std::cell::Cell::new(0);
    let places = [drive.path().to_owned(), drive.path().to_owned()];
    let update = |to: &str| {
        update_at(&places, version(to), |dir| {
            fetched.set(fetched.get() + 1);
            programs("new")(dir)
        })
        .expect("updated")
    };
    let said = update("0.2.0");
    assert_eq!(said.matches("Updated.").count(), 3, "{said}");
    assert!(said.contains("(0.1.1 → 0.2.0)"), "{said}");
    assert_eq!(fetched.get(), 1, "downloaded once per copy");
    for root in [&first, &second, &third] {
        assert_eq!(program(root), "new", "{}", root.display());
        assert_eq!(version_of(root), Some(version("0.2.0")));
        assert!(launchers_current(root, None));
        assert_eq!(in_bin(root), NAMES.len() + 1, "something was left in bin/");
    }
    let keys = std::fs::read_to_string(first.join("home").join("keystore.bin"));
    assert_eq!(keys.expect("keys"), "sealed");
    let mine = std::fs::read_to_string(first.join("Fichiers").join("a.txt"));
    assert_eq!(mine.expect("file"), "mine");

    let again = update("0.2.0");
    assert_eq!(again.matches("Already up to date.").count(), 3, "{again}");
    assert_eq!(fetched.get(), 1, "fetched for nothing");

    let empty = tempfile::tempdir().expect("drive");
    let none = update_at(&[empty.path().to_owned()], version("0.2.0"), |_| {
        panic!("fetched for no copy")
    });
    assert_eq!(none.expect("said"), NONE_FOUND);
}

/// No network, or a drive that cannot take them: the drive still starts on
/// what it had, says it is behind, and nothing half written stays.
#[test]
fn red_team_an_update_that_fails_leaves_the_drive_as_it_was() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.1.1");
    let places = [drive.path().to_owned()];
    let said = update_at(&places, version("0.2.0"), |_| {
        Err(CliError::Usage("offline".to_owned()))
    })
    .expect("said");
    assert!(
        said.contains(NOT_UPDATED) && said.contains("offline"),
        "{said}"
    );

    // The second program cannot be read: the first is not swapped alone.
    let said = update_at(&places, version("0.2.0"), |to| {
        let names = programs("new")(to)?;
        std::fs::remove_file(to.join(NAMES[1])).expect("removed");
        Ok(names)
    })
    .expect("said");
    assert!(said.contains(NOT_UPDATED), "{said}");
    for name in NAMES {
        let on = std::fs::read_to_string(root.join("bin").join(name)).expect("program");
        assert_eq!(on, "old", "{name} was replaced alone");
    }
    assert_eq!(version_of(&root), Some(version("0.1.1")));
    assert_eq!(in_bin(&root), NAMES.len() + 1, "something was left in bin/");
}

/// A drive updated elsewhere is not taken back to an older program, which may
/// not read the home the newer one wrote.
#[test]
fn red_team_a_drive_newer_than_the_computer_is_never_taken_back() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.3.0");
    let said = update_at(&[drive.path().to_owned()], version("0.2.0"), |_| {
        panic!("fetched")
    })
    .expect("said");
    assert!(said.contains("Newer than this computer"), "{said}");
    assert_eq!(program(&root), "old");
}

/// A copy whose window is open is left alone, and the others are done.
#[test]
fn a_copy_in_use_is_said_and_left() {
    let drive = tempfile::tempdir().expect("drive");
    let used = copy(&drive.path().join("a"), "0.1.1");
    let free = copy(&drive.path().join("b"), "0.1.1");
    let home = used.join("home");
    crate::node::Node::create(&home, "a passphrase", "camille").expect("account");
    let running = crate::node::Node::open(&home, "a passphrase").expect("open");
    let places = [drive.path().to_owned()];
    let said = update_at(&places, version("0.2.0"), programs("new")).expect("said");
    assert!(said.contains("In use: close its window"), "{said}");
    assert!(not_in_use(&used).is_err() && not_in_use(&free).is_ok());
    assert_eq!(program(&used), "old");
    assert_eq!(program(&free), "new");
    drop(running);

    // Waiting at the passphrase, a window holds no store yet: the system says
    // its program runs. A handle that lets nobody write stands in for that.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        let window = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(used.join("bin").join(NAMES[0]))
            .expect("program");
        let state = || state_of(&used, version("0.2.0"), None);
        assert_eq!(state(), State::InUse, "replaced under a waiting window");
        drop(window);
        assert_eq!(state(), State::Behind(Some(version("0.1.1"))));
    }

    // Linux refuses to write a program that runs: a real one stands in here.
    #[cfg(target_os = "linux")]
    if let Some(target) = crate::update::this_target() {
        let program = used.join("bin").join(format!("itsanas-{target}"));
        std::fs::copy("/bin/sleep", &program).expect("a program");
        // Another test's child may still hold the copy open for writing.
        let mut window = (0..50)
            .find_map(|_| {
                let started = std::process::Command::new(&program).arg("60").spawn();
                if started.is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                started.ok()
            })
            .expect("started");
        let state = || state_of(&used, version("0.2.0"), None);
        let waiting = state();
        window.kill().expect("stopped");
        window.wait().expect("ended");
        assert_eq!(waiting, State::InUse, "replaced under a waiting window");
        assert_eq!(state(), State::Behind(Some(version("0.1.1"))));
    }
}

/// A HOSTILE KEY again: a link where the update writes or reads is refused,
/// and what it points at is left as it was.
#[cfg(unix)]
#[test]
fn red_team_an_update_never_writes_through_a_link_on_the_drive() {
    for planted in [
        "bin/VERSION",
        "bin/itsanas-aarch64-apple-darwin",
        "itsanas.sh",
        "README.txt",
    ] {
        let drive = tempfile::tempdir().expect("drive");
        let root = copy(drive.path(), "0.1.1");
        let victim = drive.path().join("victim");
        std::fs::write(&victim, "the victim's own").expect("victim");
        std::fs::remove_file(root.join(planted)).expect("removed");
        std::os::unix::fs::symlink(&victim, root.join(planted)).expect("link");
        let said = update_at(
            &[drive.path().to_owned()],
            version("0.2.0"),
            programs("new"),
        )
        .expect("said");
        assert!(said.contains(NOT_UPDATED), "{planted}: {said}");
        let left = std::fs::read_to_string(&victim).expect("victim");
        assert_eq!(left, "the victim's own", "{planted}");
    }
    // A whole copy behind a link is not one of this drive's.
    let drive = tempfile::tempdir().expect("drive");
    let elsewhere = tempfile::tempdir().expect("elsewhere");
    let root = copy(elsewhere.path(), "0.1.1");
    std::os::unix::fs::symlink(&root, drive.path().join("ITSaNAS")).expect("link");
    assert_eq!(copies_at(drive.path()), Vec::<PathBuf>::new());
}

/// What a hostile drive calls its launcher may be of any size, or a pipe that
/// blocks whoever opens it: it is not read, and the copy is behind.
#[test]
fn red_team_a_drive_file_of_any_size_is_not_read() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.2.0");
    let state = || state_of(&root, version("0.2.0"), None);
    assert_eq!(state(), State::Current);
    let path = root.join("ITSaNAS.cmd");
    let huge = std::fs::OpenOptions::new().write(true).open(&path);
    huge.expect("launcher").set_len(1 << 20).expect("grown");
    assert_eq!(small(&path, 64 * 1024), None, "read whole");
    assert_eq!(state(), State::Behind(Some(version("0.2.0"))));
    std::fs::remove_file(&path).expect("removed");
    std::fs::create_dir(&path).expect("not a file");
    assert_eq!(small(&path, u64::MAX), None);
}

/// A key pulled out before its programs were written holds a right VERSION and
/// an empty program: "Already up to date." was said, for ever. Sabotage:
/// believe VERSION alone.
#[test]
fn red_team_a_drive_with_an_empty_or_missing_program_is_repaired() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.2.0");
    let places = [drive.path().to_owned()];
    let state = || state_of(&root, version("0.2.0"), None);
    let mac = root.join("bin").join(NAMES[1]);
    std::fs::write(&mac, "").expect("emptied");
    assert_eq!(state(), State::Behind(Some(version("0.2.0"))));
    std::fs::remove_file(&mac).expect("removed");
    assert_eq!(state(), State::Behind(Some(version("0.2.0"))));
    let said = update_at(&places, version("0.2.0"), programs("new")).expect("said");
    assert!(said.contains("Updated."), "{said}");
    assert_eq!(program(&root), "new");
    assert_eq!(state(), State::Current);
}

/// On a drive Linux lets no program run from, the launcher runs a copy in the
/// temporary folder: `update` then updated that copy, said it was installed,
/// and left the drive as it was. The copy is the drive's; a computer's own
/// program asked with the drive's home says which way works. Sabotage: know
/// the drive by where the program is alone.
#[test]
fn red_team_a_drives_program_run_from_the_temporary_folder_updates_the_drive() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.1.1");
    let home = root.join("home");
    let temporary = tempfile::Builder::new()
        .prefix("itsanas-portable.")
        .tempdir()
        .expect("temporary");
    let ran = temporary.path().join(NAMES[3]);
    let of = |exe: &Path, home: &Path| drive_of(exe, Some(home));
    assert_eq!(of(&ran, &home).expect("the drive's"), Some(root.clone()));
    assert_eq!(
        of(&root.join("bin").join(NAMES[3]), &home).expect("in place"),
        Some(root.clone())
    );
    let computers = drive.path().join("bin").join("itsanas");
    let refused = of(&computers, &home).expect_err("updated the computer for the drive");
    assert!(
        refused.to_string().contains("portable --update"),
        "{refused}"
    );
    // An account of the computer's own is no drive.
    let own = drive.path().join(".itsanas");
    assert_eq!(of(&computers, &own).expect("the computer's"), None);
    assert_eq!(drive_of(&ran, None).expect("no home"), None);
    // The name the launcher gives the folder is the one looked for.
    assert!(crate::portable::SH.contains("/itsanas-portable.XXXXXX"));
}

/// An update that stopped after the first program is offered again: that one
/// is the newest, so no newer release would ever be.
#[test]
fn an_update_that_stopped_half_way_is_offered_again() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.1.1");
    let home = root.join("home");
    let offer = || to_offer(&root, &home, version("0.2.0"));
    assert_eq!(offer(), Some(version("0.2.0")));
    mark(&root, Some(version("0.2.0"))).expect("marked");
    assert_eq!(offer(), None, "asked for nothing");
    std::fs::write(home.join(crate::update::NOTICE_FILE), "9.0.0\n").expect("notice");
    assert_eq!(offer(), Some(version("9.0.0")));
}

/// The drive's own program replaces `ITSaNAS.cmd` while `cmd` runs it, so
/// only one written for it: an older one is left for a computer to replace.
#[test]
fn the_windows_launcher_is_replaced_under_itself_only_when_it_can_be() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.1.1");
    assert!(may_replace_cmd(&root, Some(&root)));
    let older = CMD.replace(SAFE_WHILE_RUNNING, "");
    std::fs::write(root.join("ITSaNAS.cmd"), older).expect("older");
    assert!(
        !may_replace_cmd(&root, Some(&root)),
        "swapped under a window that runs it"
    );
    assert!(may_replace_cmd(&root, None), "a computer may");
    // Reached by another spelling, it is still the one that runs.
    let spelled = root.join("bin").join("..");
    assert!(!may_replace_cmd(&spelled, Some(&root)), "by another path");
    // Its own program then counts it as done; a computer does not.
    mark(&root, Some(version("0.2.0"))).expect("marked");
    let state = |own| state_of(&root, version("0.2.0"), own);
    assert_eq!(
        state(Some(&root)),
        State::Current,
        "fetched at every update"
    );
    assert_eq!(state(None), State::Behind(Some(version("0.2.0"))));
    // Every line that starts the program also leaves the file.
    for line in CMD.lines().filter(|line| line.contains("bin\\itsanas-")) {
        assert!(line.contains(" & goto "), "{line}");
    }
}

/// Run for real: the launcher's text changes under it, its lines elsewhere in
/// the file, and it still starts the new program on 75 and ends with its code.
#[cfg(windows)]
#[test]
fn the_windows_launcher_survives_being_replaced_while_it_runs() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.1.1");
    std::fs::write(root.join("home").join("keystore.bin"), "sealed").expect("account");
    // Stand-in: the program's lines run a batch file instead.
    let batch = CMD.replace(
        "\"%~dp0bin\\itsanas-x86_64-pc-windows-msvc.exe\"",
        "call \"%~dp0p.cmd\"",
    );
    let stand_in = concat!(
        "@echo off\r\n",
        "if exist \"%~dp0done\" exit /b 0\r\n",
        "echo x> \"%~dp0done\"\r\n",
        "move /y \"%~dp0next.cmd\" \"%~dp0ITSaNAS.cmd\" >nul\r\n",
        "exit /b 75\r\n",
    );
    std::fs::write(root.join("p.cmd"), stand_in).expect("stand-in");
    for lines in [0, 1, 7, 40] {
        let moved = "rem a line the next version has and this one does not\r\n".repeat(lines);
        std::fs::write(root.join("next.cmd"), format!("{moved}{batch}")).expect("next");
        std::fs::write(root.join("ITSaNAS.cmd"), &batch).expect("launcher");
        let output = std::process::Command::new(root.join("ITSaNAS.cmd"))
            .output()
            .expect("cmd");
        let said = String::from_utf8_lossy(&output.stdout).into_owned()
            + &String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{lines} lines more: {said}");
        std::fs::remove_file(root.join("done")).expect("the program ran");
    }
}

#[test]
fn a_program_on_a_drive_knows_its_copy_and_an_installed_one_has_none() {
    let drive = tempfile::tempdir().expect("drive");
    let root = copy(drive.path(), "0.1.1");
    assert_eq!(
        copy_of(&root.join("bin").join(NAMES[0])),
        Some(root.clone())
    );
    assert_eq!(copy_of(&drive.path().join("bin").join("itsanas")), None);
    assert_eq!(copy_of(&root.join("itsanas")), None);
    assert!(["", "\r\n", "Y\n", "oui"].iter().all(|said| is_yes(said)));
    assert!(!is_yes("n") && !is_yes("later"));
}
