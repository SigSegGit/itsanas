//! A disk that refused a write to one of this node's databases, as a full one
//! does for a minute: the database takes nothing more until it is opened again
//! (`itsanas_store::broken_under`), room or not. So the run ends, the disk is
//! waited for, and the program is started again.

use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use super::shutdown::{SHUTDOWN, stop_was_asked, stops_for_vault};
use super::snapshot::SNAPSHOT_EVERY;
use crate::node::Node;

/// What the disk has free before this node writes on it again: less would be
/// taken by the first minute, and the disk would be waited for once more.
const ROOM: u64 = 64 << 20;

/// The least time from one start to the next: a disk that has room and fails
/// every write would have the program start for ever.
const BETWEEN_STARTS: Duration = Duration::from_secs(5 * 60);

/// What the disk said, when it failed one of this node's databases.
pub(crate) fn why(node: &Node) -> Option<String> {
    itsanas_store::broken_under(&node.home)
        .or_else(|| itsanas_store::broken_under(&node.vault_dir()))
        .map(|(path, why)| format!("{}: {why}", path.display()))
}

/// End this run when its disk failed one of its databases. Nothing it would do
/// works, and a machine that audits it is better answered by nobody than by
/// errors.
pub(super) fn stops(node: &Node, shutdown: &AtomicBool) {
    if shutdown.load(Ordering::SeqCst) {
        return;
    }
    if let Some(why) = why(node) {
        // Unplugged is no failure: that one is waited for without a restart.
        if stops_for_vault(node, shutdown) {
            return;
        }
        eprintln!(
            "itsanas: the disk refused a write ({why}); this machine stops until it has room, then starts again by itself"
        );
        shutdown.store(true, Ordering::SeqCst);
    }
}

/// Whether the disks of `node` have room to start again on. One that cannot be
/// measured is tried.
pub(crate) fn has_room(node: &Node) -> bool {
    let free = |path: &Path| itsanas_node::pledges::disk_space(path).free;
    [free(&node.home), free(&node.vault_dir())]
        .into_iter()
        .all(|free| free.is_none_or(|free| free >= ROOM))
}

/// Wait, `node` still open so that nothing else takes it for stopped, until its
/// disk has `room` and `began` is long enough ago: then ask for the program to
/// be started again. A stop asked meanwhile is a stop.
pub(crate) fn wait_then_restart(node: &Node, began: Instant, room: &dyn Fn(&Node) -> bool) {
    wait(node, began + BETWEEN_STARTS, room);
}

fn wait(node: &Node, not_before: Instant, room: &dyn Fn(&Node) -> bool) {
    SHUTDOWN.store(false, Ordering::SeqCst);
    let mut said: Option<Instant> = None;
    while !stop_was_asked() {
        super::disk_work::lifecycle_request(node, &SHUTDOWN);
        if super::restart_asked() {
            return;
        }
        if Instant::now() >= not_before && room(node) {
            println!("the disk has room again; starting again");
            super::ask_restart();
            return;
        }
        if said.is_none_or(|at| at.elapsed() >= SNAPSHOT_EVERY) {
            said = Some(Instant::now());
            say(node, itsanas_discover::now_unix());
        }
        std::thread::sleep(super::SHUTDOWN_POLL);
    }
}

/// Have `itsanas status` and the icon say so: the last snapshot, dated `now`,
/// its vault unwritable. As much as such a disk takes.
fn say(node: &Node, now: u64) {
    let old = std::fs::read_to_string(node.home.join(crate::node::SNAPSHOT)).unwrap_or_default();
    if let Some(text) = said_in(&old, now, &why(node).unwrap_or_default()) {
        let _ = crate::home_files::replace_quick(&node.home, crate::node::SNAPSHOT, text);
    }
}

/// `old`, a snapshot, with what is said here; `None` when it is none.
fn said_in(old: &str, now: u64, why: &str) -> Option<String> {
    const BEGINS: &str = "THIS MACHINE WAITS FOR ITS DISK";
    let (header, body) = old.split_once('\n')?;
    let mut words: Vec<&str> = header.split(' ').collect();
    if words.first() != Some(&"snapshot") || words.len() < 6 {
        return None;
    }
    let now = now.to_string();
    words[1] = &now;
    if !words.contains(&"unwritable") {
        // After the version: what follows is read by name.
        words.insert(6, "unwritable");
    }
    let body = if body.starts_with(BEGINS) {
        body.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        body
    };
    Some(format!(
        "{}\n{BEGINS}: it refused a write ({why}). Free some room; it starts again by itself.\n{body}",
        words.join(" ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::{Hosting, host_until};
    use itsanas_store::reads;

    fn node(home: &Path) -> Node {
        let (mut node, _) = Node::create(home, "a passphrase here", "camille").expect("node");
        node.config.listen = "127.0.0.1:0".to_owned();
        node
    }

    /// Run the loop of `node` until it ends by itself, or for thirty seconds.
    fn ends_by_itself(node: &Node) -> bool {
        let shutdown = AtomicBool::new(false);
        let ended = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let hosting = Hosting {
                    every: Duration::from_secs(3600),
                    floor: Duration::ZERO,
                    scope: itsanas_policy::Scope::Everything,
                    answers_only: false,
                    local_network: false,
                    shutdown: &shutdown,
                };
                host_until(node, &hosting).expect("daemon");
                ended.store(true, Ordering::SeqCst);
            });
            let until = Instant::now() + Duration::from_secs(30);
            while !ended.load(Ordering::SeqCst) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
            let alone = ended.load(Ordering::SeqCst);
            shutdown.store(true, Ordering::SeqCst);
            alone
        })
    }

    /// Fourth audit, 2026-12-27: a disk full for a minute left the daemon
    /// running and refusing everything, room or not, until somebody restarted
    /// it. The run ends; opened again, the node writes and has what it had.
    /// Sabotage: go on with a database the disk failed.
    #[test]
    fn red_team_a_disk_full_for_a_minute_does_not_leave_a_daemon_that_refuses_all() {
        let dir = tempfile::tempdir().expect("tempdir");
        let node = node(&dir.path().join("pi"));
        node.store
            .write_file("before.txt", b"before")
            .expect("write");
        reads::refuse_writes(&node.home, true);
        assert!(node.store.write_file("a.txt", b"refused").is_err());
        reads::refuse_writes(&node.home, false);
        assert!(
            node.store.write_file("a.txt", b"room again").is_err(),
            "nothing to start again for"
        );

        assert!(
            ends_by_itself(&node),
            "it goes round for ever, refusing all"
        );
        let node = node.reopened().expect("open again");
        assert_eq!(why(&node), None);
        node.store
            .write_file("a.txt", b"room again")
            .expect("write");
        let before = node.store.read_file("before.txt").expect("read");
        assert_eq!(before.as_deref(), Some(&b"before"[..]));
    }

    /// The program is started again when the disk has room, and no sooner than
    /// a while after it last was: a disk that stays full, or that has room and
    /// fails all the same, would start it for ever. The icon says why
    /// meanwhile. Sabotage: ask for the start at once.
    #[test]
    fn red_team_a_disk_that_stays_full_is_waited_for_not_started_on_for_ever() {
        let dir = tempfile::tempdir().expect("tempdir");
        let node = node(&dir.path().join("pi"));
        let snapshot = node.home.join(crate::node::SNAPSHOT);
        std::fs::write(
            &snapshot,
            "snapshot 5 every 300 version 0.1.34 copies 2 of 2\nas it was\n",
        )
        .expect("snapshot");
        let looks = std::sync::atomic::AtomicUsize::new(0);
        let room = |_: &Node| {
            assert!(!super::super::restart_asked(), "started on a full disk");
            looks.fetch_add(1, Ordering::SeqCst) >= 3
        };
        let later = Instant::now() + Duration::from_millis(900);
        wait(&node, later, &room);
        assert!(super::super::restart_asked(), "never started again");
        assert_eq!(looks.load(Ordering::SeqCst), 4);
        assert!(Instant::now() >= later, "started again at once");

        let said = std::fs::read_to_string(&snapshot).expect("snapshot");
        assert!(said.contains(" unwritable copies 2 of 2\n"), "{said}");
        assert!(
            said.contains("Free some room") && said.ends_with("as it was\n"),
            "{said}"
        );
        let twice = said_in(&said, 9, "full").expect("a snapshot");
        assert_eq!(twice.matches("Free some room").count(), 1, "{twice}");
        super::super::shutdown::RESTART_ASKED.store(false, Ordering::SeqCst);
    }
}
