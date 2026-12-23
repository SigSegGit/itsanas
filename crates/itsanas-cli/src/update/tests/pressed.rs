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
        let mut asked = Vec::new();
        let updater = Updater {
            fetch,
            running: self.runs(),
            ..self.updater()
        };
        let progress = Progress::start(vec![self.home.clone()]);
        let (ended, _) = press(&updater, progress, &|_| {}, &mut |version, behind| {
            asked.push((version, behind));
            Ok(back)
        });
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
        assert!(restarted.is_empty(), "restarted on nothing new");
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
