//! A portable copy through a running daemon: where its home is, and what its
//! window says.

use super::*;

/// A portable copy on a drive: its launcher keeps the home on the drive, and
/// its daemon syncs this account's files and hosts nobody, because a drive
/// that travels is no place for other people's data.
#[test]
#[ignore = "one Argon2id derivation and a running daemon; the release job runs it"]
fn red_team_a_portable_copy_keeps_its_home_on_the_drive_and_hosts_nobody() {
    let base = tempfile::tempdir().expect("temp dir");
    let drive = base.path().join("drive");
    let said = run(
        &base.path().join("unused-home"),
        &["portable", drive.to_str().expect("utf-8")],
    );
    assert!(said.contains("hosting anybody"), "{said}");
    let home = drive.join("ITSaNAS").join("home");
    run(&home, &["init", "--username", "portable"]);

    #[cfg(unix)]
    {
        let output = std::process::Command::new("sh")
            .arg(drive.join("ITSaNAS").join("itsanas.sh"))
            .arg("status")
            .env("ITSANAS_PASSPHRASE", PASSPHRASE)
            .env_remove("ITSANAS_HOME")
            .output()
            .expect("the launcher");
        assert!(
            output.status.success(),
            "the launcher did not find its home on the drive: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let daemon = Daemon::start(&home, base.path().join("daemon.log"));
    daemon.address();
    let deadline = Instant::now() + PATIENCE;
    while !daemon.log().contains("hosts nobody") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        daemon.log().contains("  portable  yes"),
        "the portable daemon did not say it hosts nobody\n--- daemon log\n{}",
        daemon.log()
    );
}

fn until(daemon: &Daemon, word: &str) {
    let deadline = Instant::now() + PATIENCE;
    while !daemon.log().contains(word) {
        assert!(Instant::now() < deadline, "no `{word}`:\n{}", daemon.log());
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The window of a portable copy through a running daemon: once the account's
/// other machine gave everything, it says the files are on the drive and that
/// the drive may go. A file put there just before stopping is sent first, as
/// the drive leaves with whoever stops it. Started again and pulled out (its
/// vault's marker and its keys gone), it says so and ends well, where it told
/// its owner to run `itsanas init` (2026-12-02). Sabotage: the round does not
/// count the machine it reached; `goes_on` stops at once.
#[test]
#[ignore = "three Argon2id derivations and two running daemons; the release job runs it"]
fn red_team_a_portable_copy_says_when_it_is_done_and_when_it_was_unplugged() {
    let base = tempfile::tempdir().expect("temp dir");
    let (home, folder, printed) = node_with_folder(base.path(), "a");
    std::fs::write(folder.join("holiday.txt"), "sun").expect("file");
    // Room to take what the drive sends: at 0 it stays on the drive, and the
    // window says so.
    run(&home, &["pledge", "100M"]);
    let drive = second_device(base.path(), &printed);
    std::fs::write(drive.join("portable"), "").expect("marker");
    let files = base.path().join("Fichiers");
    run(&drive, &["folder", files.to_str().expect("utf-8")]);
    let peer = Daemon::start(&home, base.path().join("a.log"));
    wait_for(&home, &peer, "the first file", |(_, files)| files == 1);
    run(&drive, &["peer", "add", &peer.address()]);

    let mut daemon = Daemon::start(&drive, base.path().join("b.log"));
    until(&daemon, "UP TO DATE: the account's 1 file(s)");
    until(&daemon, "then eject the drive");
    std::fs::write(files.join("late.txt"), "written last").expect("file");
    std::fs::write(drive.join("lifecycle"), "stop").expect("ask");
    assert!(daemon.child.wait().expect("ended").success());
    let said = daemon.log();
    assert!(said.contains("you can eject it"), "{said}");
    wait_for(&home, &peer, "the last file", |(_, files)| files == 2);

    let mut daemon = Daemon::start(&drive, base.path().join("c.log"));
    until(&daemon, "UP TO DATE: the account's 2 file(s)");
    std::fs::remove_file(drive.join("keystore.bin")).expect("keys");
    std::fs::remove_file(drive.join("vault").join(".itsanas-vault")).expect("vault marker");
    until(&daemon, "The drive was unplugged");
    assert!(daemon.child.wait().expect("ended").success());
}
