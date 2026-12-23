//! A daemon stopped by its service manager.

use super::*;

/// systemd and Docker stop a daemon with SIGTERM. Unhandled, it killed the
/// process where it stood, and the next start read its databases whole; as a
/// container's first process it was ignored, and killed a minute later.
/// Sabotage: `ctrlc` without its `termination` feature.
#[test]
#[ignore = "one Argon2id derivation and a running daemon; the release job runs it"]
fn red_team_a_daemon_told_to_terminate_finishes_and_exits_cleanly() {
    let base = tempfile::tempdir().expect("temp dir");
    let (home, _folder, _) = node_with_folder(base.path(), "a");
    let mut daemon = Daemon::start(&home, base.path().join("a.log"));
    wait_for(&home, &daemon, "the daemon never reported", |_| true);
    let told = Command::new("kill")
        .args(["-TERM", &daemon.child.id().to_string()])
        .status()
        .expect("kill");
    assert!(told.success());
    let deadline = Instant::now() + PATIENCE;
    let status = loop {
        if let Some(status) = daemon.child.try_wait().expect("wait") {
            break status;
        }
        assert!(Instant::now() < deadline, "still running\n{}", daemon.log());
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(
        status.code(),
        Some(0),
        "SIGTERM cut the daemon: {status}\n--- daemon log\n{}",
        daemon.log()
    );
}
