//! What a machine whose passphrase is sealed does not do on a file's word.

use super::{Daemon, node_with_folder, run};

/// With the passphrase sealed, `rm --now` and `trash empty` no longer hand
/// the delete to the daemon, which refuses it: they ask the passphrase, stop
/// the daemon for the command and do it. Sabotage: hand it over all the same.
#[test]
#[ignore = "Argon2id derivations and a running daemon; the release job runs it"]
fn a_definitive_delete_on_a_sealed_machine_asks_the_passphrase_and_is_done() {
    let base = tempfile::tempdir().expect("temp dir");
    let (home, _, _) = node_with_folder(base.path(), "sealed");
    let source = base.path().join("note.txt");
    std::fs::write(&source, b"to delete").expect("source");
    run(&home, &["put", "note.txt", source.to_str().expect("utf-8")]);
    let daemon = Daemon::start(&home, base.path().join("daemon.log"));
    daemon.address();
    std::fs::write(home.join("passphrase.sealed"), "sealed").expect("seal");
    let said = run(&home, &["rm", "note.txt", "--now"]);
    assert!(said.contains("deleted note.txt"), "{said}");
    let said = run(&home, &["ls"]);
    assert!(!said.contains("note.txt"), "still in the account: {said}");
}
