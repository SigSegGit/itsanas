//! Two daemons of two accounts that share a folder, over a line that is cut,
//! and one of them lost and made again from its words.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use itsanas_net::PeerServer;
use itsanas_policy::Scope as PolicyScope;
use itsanas_testkit::badlink::{BadLink, Weather};

use super::{Hosting, host_until};
use crate::node::Node;
use crate::testing::{member, noise, with_directory};

/// Run the daemons of `nodes` until `done`, or for forty seconds; whether it
/// was done.
fn run_until(nodes: &[&Node], done: impl Fn() -> bool) -> bool {
    let shutdown = AtomicBool::new(false);
    let began = Instant::now();
    std::thread::scope(|scope| {
        for node in nodes {
            scope.spawn(|| {
                let hosting = Hosting {
                    every: Duration::from_secs(2),
                    floor: Duration::ZERO,
                    scope: PolicyScope::Everything,
                    answers_only: false,
                    local_network: false,
                    shutdown: &shutdown,
                };
                host_until(node, &hosting).expect("daemon");
            });
        }
        let mut is_done = done();
        while !is_done && began.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(100));
            is_done = done();
        }
        shutdown.store(true, Ordering::SeqCst);
        is_done
    })
}

fn shows(node: &Node, place: &str) -> Vec<(String, Option<Vec<u8>>)> {
    let under = format!("{place}/");
    let listing = itsanas_store::catalogue(&node.store, &node.vault).expect("list");
    listing
        .files
        .iter()
        .filter_map(|file| {
            let rest = file.path.strip_prefix(&under)?.to_owned();
            Some((rest, node.store.read_file(&file.path).expect("read")))
        })
        .collect()
}

const THERE: &str = "Shared/alice/trip";

/// Alice's NAS and Bob's laptop, once both have the folder.
struct Pair<'a> {
    nas: &'a Node,
    bob: &'a Node,
    link: &'a BadLink,
    /// Bob's laptop made again from his words, in the directory of that name.
    again: &'a dyn Fn(&str) -> Node,
}

/// Bob takes the folder `trip` of Alice, a film of `film` bytes and a note, over
/// a line of `weather`; `then` goes on from there.
fn sharing_a_trip(weather: Weather, film: usize, then: impl FnOnce(&Pair<'_>)) {
    with_directory(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = |name: &str| dir.path().join(name);
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let at = door.local_addr().expect("address");
        let (mut nas, _) = member(&home("nas"), coordinator, "alice", None, Some(&door));
        nas.config.listen = at.to_string();
        drop(door);
        let link = BadLink::to(at, 7, weather).expect("link");
        let laptop = |home: &Path, words: Option<&str>| {
            let (mut node, words) = member(home, coordinator, "bob", words, None);
            node.config.listen = "127.0.0.1:0".to_owned();
            node.config.peers = vec![link.address().to_string()];
            (node, words)
        };
        let (bob, words) = laptop(&home("bob"), None);
        let now = itsanas_discover::now_unix();
        for (path, content) in [
            ("trip/film.mp4", noise(film)),
            ("trip/note.txt", b"by alice".to_vec()),
        ] {
            nas.store.write_file(path, &content).expect("write");
        }
        crate::sharing::give(&nas, "trip", "bob", true).expect("give");
        // Where Bob's own logs are once his laptop is lost.
        crate::rooms::give(&nas, "bob", 1_000_000_000, None, 0, now).expect("room");
        crate::rooms::take_from(&bob, "alice").expect("room");
        crate::sharing::look_at(&bob, "alice", now).expect("look");
        let offered = || {
            let shown = crate::sharing::to_json(&bob).expect("json");
            shown["offers"][0]["id"].as_str().map(str::to_owned)
        };
        assert!(run_until(&[&nas, &bob], || offered().is_some()), "no offer");
        crate::sharing::answer(&bob, &offered().expect("one"), true).expect("accept");
        let here = || shows(&nas, "trip") == shows(&bob, THERE);
        assert!(run_until(&[&nas, &bob], here), "it never came");
        then(&Pair {
            nas: &nas,
            bob: &bob,
            link: &link,
            again: &|name| laptop(&home(name), Some(&words)).0,
        });
    });
}

/// A film and a note cross a line cut every half megabyte, and an edit comes
/// back. Sabotage: leave the shares out of the session.
#[test]
fn red_team_two_daemons_keep_one_folder_through_cuts() {
    let weather = Weather {
        cut: Some((400_000, 700_000)),
        ..Weather::default()
    };
    sharing_a_trip(weather, 1_200_000, |pair| {
        assert!(pair.link.connections() > 3, "the line was not cut");
        pair.bob
            .store
            .write_file("Shared/alice/trip/note.txt", b"by bob")
            .expect("write");
        let back = || {
            let note = pair.nas.store.read_file("trip/note.txt").expect("read");
            note.as_deref() == Some(b"by bob")
        };
        assert!(run_until(&[pair.nas, pair.bob], back), "no edit came back");
    });
}

/// Bob's laptop is lost and made again from his words: it ends with the folder
/// as it is, with no copy beside and nothing deleted at Alice's.
#[test]
fn red_team_a_laptop_lost_and_made_again_has_the_shared_folder_as_it_is() {
    sharing_a_trip(Weather::default(), 10_000, |pair| {
        let (nas, bob) = (pair.nas, pair.bob);
        // His own files have to be at Alice's before the laptop is lost.
        let kept = || {
            let chunks = bob.store.blobs().addresses().expect("chunks");
            let owner = bob.store.owner();
            let heads = nas.vault.heads_for(owner).expect("heads");
            bob.store.head_segment().expect("head") == heads.first().map(|(_, head, _)| *head)
                && chunks
                    .iter()
                    .all(|chunk| nas.vault.has_chunk(owner, chunk).unwrap_or(false))
        };
        assert!(run_until(&[nas, bob], kept), "bob's files are nowhere");
        let new = (pair.again)("new");
        nas.store
            .write_file("trip/last.txt", b"last")
            .expect("write");
        let there = || {
            let here = shows(&new, THERE);
            here.len() == 3 && here == shows(nas, "trip")
        };
        assert!(run_until(&[nas, &new], there), "{:?}", shows(&new, THERE));
        assert_eq!(shows(nas, "trip").len(), 3, "a copy beside, or one deleted");
    });
}
