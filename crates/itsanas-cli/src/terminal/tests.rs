//! Commands a daemon does for a terminal, with one that holds its store and
//! answers beside its rounds.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::*;
use crate::desk::Presence;
use crate::jobs;

const PASS: &str = "a passphrase for a test";

fn node() -> (tempfile::TempDir, Node) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (node, _) = Node::create(&dir.path().join("me"), PASS, "camille").expect("create");
    (dir, node)
}

/// `run` while the daemon of `node` answers and no round ends: a job left for
/// one is refused, and counted. How many were, and how often the run started
/// again.
fn beside_a_daemon(node: &Node, run: impl FnOnce(&Path)) -> (usize, usize) {
    let _alive = Presence::take(&node.home).expect("the lock");
    let (jobs, runs) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let shutdown = AtomicBool::new(false);
    let between = || {
        if let Some(Ok(job)) = jobs::take(&node.home) {
            jobs.fetch_add(1, Ordering::SeqCst);
            jobs::report(&node.home, job.id, jobs::State::Failed, "a round goes on");
        }
    };
    let reload = || {
        runs.fetch_add(1, Ordering::SeqCst);
    };
    std::thread::scope(|scope| {
        scope.spawn(|| desk::serve(node, &shutdown, between, reload));
        while !desk::alive(&node.home) || desk::starts(&node.home) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&node.home)));
        shutdown.store(true, Ordering::SeqCst);
        done.unwrap_or_else(|why| std::panic::resume_unwind(why));
    });
    (jobs.into_inner(), runs.into_inner())
}

fn typed(line: &str) -> (Command, Vec<String>) {
    let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
    let cli = Cli::try_parse_from(std::iter::once("itsanas".to_owned()).chain(words.clone()));
    (cli.expect("a command").command, words)
}

/// `holdings --json` carries the time in seconds: asked twice across the end of
/// one, it is not the same to the byte (CI on a Mac, 2026-12-29).
fn to_the_top_of_a_second() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let past = u64::from(now.expect("a clock").subsec_millis());
    if past > 500 {
        std::thread::sleep(Duration::from_millis(1_001 - past));
    }
}

fn ends(home: &Path, line: &str) -> std::result::Result<(), String> {
    let (command, words) = typed(line);
    let Ok(done) = super::command(home, command, &words) else {
        panic!("{line} ends the daemon");
    };
    done.map_err(|error| error.to_string())
}

/// Until 2026-12-28 each look typed in a terminal (`holdings`, `keep`,
/// `duplicates`) ended the daemon, asked the passphrase and started it again,
/// and `ls` waited for the round to end. The daemon answers beside its round,
/// with the words the command prints on a store of its own, `--json` to the
/// byte; no passphrase is there to be typed here. Sabotage: leave `ls` to the
/// jobs; or answer something else than was printed.
#[test]
fn red_team_a_look_typed_in_a_terminal_is_answered_during_a_round() {
    let (_dir, node) = node();
    for path in ["photos/a.jpg", "photos/copy of a.jpg", "notes.txt"] {
        let what = path.trim_start_matches("photos/copy of ").len();
        node.store
            .write_file(path, &[7; 4000][..4000 - what % 8])
            .expect("write");
    }
    node.store.flush_segment().expect("flush");
    let looks = [
        "whoami",
        "space",
        "keep",
        "holdings",
        "holdings --json",
        "holdings notes.txt",
        "duplicates",
        "duplicates --json",
        "locate",
        "peer list",
        "folder",
        "prove",
        "compare",
        "rewind 1m",
    ];
    let (jobs, runs) = beside_a_daemon(&node, |home| {
        for line in looks {
            let (command, words) = typed(line);
            to_the_top_of_a_second();
            let (here, done) = keeping(|| on(&node, &mut node.config.clone(), command));
            let said = done.is_err() || here.trim().len() > 5;
            assert!(said, "{line} says nothing: {here:?}");
            let words = json!(words).to_string();
            let ask = Ask::new("terminal", &[("words", &words)]);
            let there = desk::ask_known(home, &ask).expect("the daemon does it");
            let there: Value =
                serde_json::from_str(&there.unwrap_or_else(|_| panic!("{line} refused")))
                    .expect("JSON");
            assert_eq!(there["said"].as_str(), Some(&*here), "{line}");
            let failed = done.err().map(|error| error.to_string());
            assert_eq!(there["failed"].as_str(), failed.as_deref(), "{line}");
            if failed.is_none() {
                ends(home, line).unwrap_or_else(|why| panic!("{line}: {why}"));
            }
        }
        crate::list(home, "").expect("ls");
        crate::versions(home, "notes.txt", None).expect("versions");
        let listed = crate::ask_daemon(home, jobs::Kind::List, home, Some("notes"));
        assert_eq!(
            listed.expect("ls of a file"),
            crate::files::listing(&node, "notes").expect("here")
        );
        assert!(daemon_holds(home), "the daemon let go of its store");
    });
    assert_eq!(jobs, 0, "a look waited for the round to end");
    assert_eq!(runs, 0, "a look started the run again");
}

/// The file commands do their work during a round too: stored, read back to a
/// file and to the terminal, renamed, deleted, brought back, and nothing in
/// clear left in the home. Sabotage: leave them to the jobs.
#[test]
fn red_team_a_file_command_does_not_wait_for_the_round() {
    let (dir, node) = node();
    let (from, back) = (dir.path().join("from.txt"), dir.path().join("back.txt"));
    std::fs::write(&from, b"stored during a round\n").expect("source");
    let (jobs, _) = beside_a_daemon(&node, |home| {
        crate::put(home, "a.txt", &from).expect("put");
        crate::rename(home, "a.txt", "notes/b.txt").expect("mv");
        crate::get(home, "notes/b.txt", Some(&back)).expect("get");
        crate::get(home, "notes/b.txt", None).expect("get to the terminal");
        crate::remove(home, "notes/b.txt", false).expect("rm");
        crate::trash_command(home, None).expect("trash");
        let path = "notes/b.txt".to_owned();
        let restore = crate::deleting::TrashAction::Restore { path };
        crate::trash_command(home, Some(restore)).expect("restore");
        assert!(crate::get(home, "nothing.txt", None).is_err());
    });
    assert_eq!(jobs, 0, "one waited for the round to end");
    assert_eq!(
        std::fs::read(&back).expect("back"),
        b"stored during a round\n"
    );
    assert!(node.store.stat("notes/b.txt").expect("stat").is_some());
    let left = std::fs::read_dir(&node.home).expect("home").flatten();
    let left: Vec<_> = left
        .map(|file| file.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("job-output") || name.starts_with("job-input"))
        .collect();
    assert_eq!(left, Vec::<String>::new());
}

/// A setting typed while the daemon runs is kept in its file and the run
/// starts again on it; one refused, or whose second half is, changes nothing.
/// Sabotage: keep what a refused command had begun to change.
#[test]
fn red_team_a_setting_typed_in_a_terminal_is_kept_or_refused_whole() {
    let (dir, node) = node();
    let path = Node::config_path(&node.home);
    let folder = dir.path().join("synced");
    std::fs::create_dir(&folder).expect("folder");
    let (_, runs) = beside_a_daemon(&node, |home| {
        for line in ["peer add nas.example:9797", "locate approximate"] {
            ends(home, line).unwrap_or_else(|why| panic!("{line}: {why}"));
        }
        let kept = std::fs::read(&path).expect("config");
        // The order is a good one; the size is not earned.
        let refused = ends(home, "keep 900000G --order oldest").expect_err("kept too much");
        assert!(refused.contains("--apply"), "{refused}");
        ends(home, "space --pledge 900000G --apply").expect_err("no such disk");
        assert_eq!(std::fs::read(&path).expect("config"), kept, "half was kept");
        let whole = folder.to_str().expect("a path");
        let words = ["folder", "--", whole].map(str::to_owned);
        let command = Cli::try_parse_from(["itsanas", "folder", whole]);
        let command = command.expect("a command").command;
        assert_eq!(super::typed(&command), words);
        let Ok(done) = super::command(home, command, &words) else {
            panic!("it ends the daemon");
        };
        done.expect("the folder");
    });
    let config = Config::load(&path).expect("config");
    assert_eq!(config.peers, ["nas.example:9797"]);
    assert_eq!(config.locate, itsanas_node::config::Locate::Approximate);
    assert_eq!(config.folder, Some(folder));
    assert_eq!(config.keep_bytes, None);
    assert_eq!(runs, 3, "one for each kept");
}

/// What asks who is there is never read as a question, whoever writes the
/// file; and a daemon that does not know a command, being older, is not taken
/// for one that refused it. Sabotage: do every command there is.
#[test]
fn red_team_a_daemon_does_no_command_that_asks_for_the_passphrase() {
    let (_dir, node) = node();
    let before = std::fs::read(Node::config_path(&node.home)).expect("config");
    beside_a_daemon(&node, |home| {
        for line in [
            "words",
            "passphrase",
            "check-passphrase",
            "delete-account --confirm camille",
            "leave",
            "email remove",
            "invite",
            "device forget ab12",
            "register --withdraw-recovery",
            "folder --confirm",
            "coordinator --forget",
            "announce 192.0.2.7:9797",
            "gc",
            "a-command-of-a-later-version",
            "holdings --as-a-later-version",
        ] {
            let words = json!(line.split(' ').collect::<Vec<_>>()).to_string();
            let ask = Ask::new("terminal", &[("words", &words)]);
            assert!(desk::ask_known(home, &ask).is_none(), "{line} was done");
            assert!(!changes(&words) && !needs_the_person(&words), "{line}");
        }
        let later = Ask::new("of-a-later-version", &[]);
        assert!(desk::ask_known(home, &later).is_none());
        let disk = Ask::new("file", &[("kind", "restore"), ("path", "/somewhere")]);
        assert!(desk::ask_known(home, &disk).is_none(), "disk work");
    });
    let after = std::fs::read(Node::config_path(&node.home)).expect("config");
    assert_eq!(after, before);
}
