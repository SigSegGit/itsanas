//! One press against the fake release server, cut at each step: what is in
//! place, what the person reads, and that the next press ends it.

use super::super::{
    command::press,
    gesture::{Progress, Step, Trouble, state, to_json},
};
use super::*;

/// The server gone, or gone after `answers` files; the disk full as `curl`
/// says it.
struct Cut<'a> {
    served: &'a Served,
    answers: RefCell<usize>,
    said: &'static str,
}

impl Fetch for Cut<'_> {
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> Result<(), String> {
        let mut left = self.answers.borrow_mut();
        if *left == 0 {
            // Half of it came.
            std::fs::write(to, b"half").map_err(|error| error.to_string())?;
            return Err(self.said.to_owned());
        }
        *left -= 1;
        self.served.get(path, to, max_bytes)
    }
}

const NETWORK: &str =
    "the network was cut during the download; nothing was changed (x: curl: (56) reset)";
const FULL: &str = "could not download x: curl: (23) Failure writing output to destination";

impl World {
    /// One press, with `back` saying whether every node came back; how it
    /// ended, and what the restart was asked.
    fn press(&self, fetch: &dyn Fetch, back: bool) -> (Step, Vec<(Version, bool)>) {
        self.press_waiting(fetch, back, &|_| false)
    }

    /// The same, `pause` waiting for a line that is down.
    fn press_waiting(
        &self,
        fetch: &dyn Fetch,
        back: bool,
        pause: &dyn Fn(std::time::Duration) -> bool,
    ) -> (Step, Vec<(Version, bool)>) {
        let mut asked = Vec::new();
        let updater = Updater {
            fetch,
            running: self.runs(),
            ..self.updater()
        };
        let progress = Progress::start(vec![self.home.clone()]);
        let mut restart = |version, behind| {
            asked.push((version, behind));
            Ok(back)
        };
        let (ended, _) = press(&updater, progress, &|_| {}, &mut restart, pause);
        let now = itsanas_discover::now_unix();
        assert_eq!(
            state(&self.home, now).map(|kept| kept.step),
            Some(ended.step),
            "the page reads another ending"
        );
        (ended.step, asked)
    }

    /// The version whose bytes are the program in place.
    fn runs(&self) -> Version {
        let program = std::fs::read(&self.exe).expect("program");
        version(if program == OLD_PROGRAM {
            "0.1.0"
        } else {
            "0.2.0"
        })
    }
}

/// Each step of an update cut once: the connection before anything came,
/// after the list, half way through the program, a full disk, and a node that
/// does not come back. The program in place is whole each time, the note says
/// which it was, and the next press ends it. Sabotage: end every failure as
/// `Other`; restart nobody when the program is already in place.
#[test]
fn red_team_an_update_cut_at_each_step_says_so_and_the_next_press_ends_it() {
    // The manifest and its signature, then this version's own two, then the
    // program: what each of the first five answers is.
    for (answers, said, why) in [
        (0, NETWORK, Trouble::Network),
        (1, NETWORK, Trouble::Network),
        (3, NETWORK, Trouble::Network),
        (6, NETWORK, Trouble::Network),
        (6, FULL, Trouble::Room),
    ] {
        let world = World::new();
        world.publish("0.2.0", NEW_PROGRAM);
        let cut = Cut {
            served: &world.served,
            answers: RefCell::new(answers),
            said,
        };
        let (step, restarted) = world.press(&cut, true);
        assert_eq!(step, Step::Failed(why), "cut after {answers} answers");
        assert!(
            restarted
                .iter()
                .all(|asked| *asked == (version("0.1.0"), true)),
            "restarted on nothing new: {restarted:?}"
        );
        world.assert_untouched("a cut");
        let shown = to_json(&world.home, itsanas_discover::now_unix());
        assert_eq!(shown["again"], true, "{shown}");

        let (step, restarted) = world.press(&world.served, true);
        assert_eq!(step, Step::Done, "the next press");
        assert_eq!(restarted, [(version("0.2.0"), false)]);
        assert_eq!(world.runs(), version("0.2.0"));
    }

    // In place, and a node stayed down: the next press finds nothing newer to
    // install and sees to the nodes left behind.
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let (step, _) = world.press(&world.served, false);
    assert_eq!(step, Step::Failed(Trouble::Asleep));
    let (step, restarted) = world.press(&world.served, true);
    assert_eq!(step, Step::Latest);
    assert_eq!(restarted, [(version("0.2.0"), true)]);
}

/// The service ran another copy of the program than the one updated: its
/// daemon came back on the old version, "restarted on" the new one was said,
/// and the update was offered for ever. What the daemon wrote since it came
/// back decides, not a status of before. Sabotage: believe the restart.
#[test]
fn red_team_a_daemon_back_on_the_old_version_is_not_said_updated() {
    let home = tempfile::tempdir().expect("home");
    let told = |at: u64, on: &str| {
        let line = format!("snapshot {at} every 300 version {on} copies 1/2\nyour content");
        std::fs::write(home.path().join(crate::node::SNAPSHOT), line).expect("status");
    };
    let limit = std::time::Duration::from_millis(300);
    let back = || super::super::came_back_on(home.path(), version("0.2.0"), 1_000, limit);
    assert_eq!(back(), None, "nothing written yet");
    told(1_005, "0.1.0");
    assert_eq!(back(), Some(version("0.1.0")), "said updated");
    told(990, "0.1.0");
    assert_eq!(back(), None, "read a status of before the restart");
    told(1_005, "0.2.0");
    assert_eq!(back(), None);
}

/// The version in place, its node down, and no network at the next press: the
/// person read "try again when the connection is back" and the node stayed
/// down, which no connection was needed for (a Mac, 2026-12-24). Sabotage: end
/// at the failed look.
#[test]
fn red_team_the_next_press_starts_a_stopped_node_without_a_network() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    world.press(&world.served, false);
    let cut = || Cut {
        served: &world.served,
        answers: RefCell::new(0),
        said: NETWORK,
    };
    let (step, restarted) = world.press(&cut(), false);
    assert_eq!(
        step,
        Step::Failed(Trouble::Asleep),
        "the node is still down"
    );
    assert_eq!(restarted, [(version("0.2.0"), true)]);
    let (step, restarted) = world.press(&cut(), true);
    assert_eq!(step, Step::Failed(Trouble::Network), "back, and no news");
    assert_eq!(restarted, [(version("0.2.0"), true)]);
}

/// A press on a train: the line goes at each file and comes back, and one press
/// ends the update, the page saying meanwhile that it waits. Sabotage: give up
/// at the first cut; say nothing of the wait.
#[test]
fn red_team_one_press_waits_for_the_line_and_ends_the_update() {
    /// Every second request finds no line.
    struct Tunnels<'a>(&'a Served, RefCell<bool>);
    impl Fetch for Tunnels<'_> {
        fn get(&self, path: &str, to: &Path, max_bytes: u64) -> Result<(), String> {
            let down = self.1.replace_with(|down| !*down);
            if down {
                return Err(NETWORK.to_owned());
            }
            self.0.get(path, to, max_bytes)
        }
    }
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let said = RefCell::new(Vec::new());
    let line = Tunnels(&world.served, RefCell::new(true));
    let (step, restarted) = world.press_waiting(&line, true, &|_| {
        let shown = to_json(&world.home, itsanas_discover::now_unix());
        said.borrow_mut().push(shown.to_string());
        true
    });
    assert_eq!(step, Step::Done);
    assert_eq!(world.runs(), version("0.2.0"));
    assert_eq!(restarted.last(), Some(&(version("0.2.0"), false)));
    let said = said.into_inner();
    assert!(said.len() >= 3, "{said:?}");
    assert!(
        said.iter().all(|shown| shown.contains("goes on by itself")),
        "{said:?}"
    );

    // A line that never comes back ends the press.
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let cut = Cut {
        served: &world.served,
        answers: RefCell::new(0),
        said: NETWORK,
    };
    let (step, _) = world.press_waiting(&cut, true, &|_| true);
    assert_eq!(step, Step::Failed(Trouble::Network));
}

/// A disk without the room is said before anything is downloaded. Sabotage:
/// drop the look at the free space.
#[test]
fn red_team_an_update_the_disk_has_no_room_for_downloads_nothing() {
    let world = World::new();
    world.publish("0.2.0", NEW_PROGRAM);
    let updater = world.updater();
    let Ok(Found::Available(mut manifest)) = updater.check() else {
        panic!("no update found");
    };
    manifest.files[0].size = u64::MAX / 2;
    world.served.asked.borrow_mut().clear();
    let said = refusal(updater.install(&manifest));
    assert_eq!(Trouble::of(&said), Trouble::Room, "{said}");
    assert!(
        world
            .served
            .asked
            .borrow()
            .iter()
            .all(|path| path.contains("manifest")),
        "it was downloaded to a disk with no room"
    );
    world.assert_untouched("no room");
}
