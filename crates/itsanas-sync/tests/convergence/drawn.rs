//! Histories drawn from a seed: whatever three machines did of a few files,
//! apart or not, one that was never there ends with the same files.

use super::{LAPTOP, hears_only};
use itsanas_sync::sim::Swarm;

/// The machine that has nothing until the end.
const RESTORED: usize = 3;

struct Dice(u64);

impl Dice {
    /// Below `count`.
    fn below(&mut self, count: usize) -> usize {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut word = self.0;
        word = (word ^ (word >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        word = (word ^ (word >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((word ^ (word >> 31)) >> 1).expect("63 bits") % count
    }
}

/// Live the history `seed` draws; what was done, for a failure to say. With
/// `apart`, a machine at times hears one log alone.
fn lived(seed: u64, apart: bool) -> (Swarm, Vec<String>) {
    let mut dice = Dice(seed);
    let mut swarm = Swarm::new(4).unwrap();
    swarm.set_online(RESTORED, false);
    let mut done = Vec::new();
    for step in 0..8 + dice.below(10) {
        let at = dice.below(3);
        let device = swarm.device(at);
        let files = device.list().unwrap();
        match dice.below(8) {
            0..=2 => {
                let path = ["a.txt", "b.txt"][dice.below(2)];
                // One time in five, what others wrote as well.
                let what = if dice.below(5) == 0 { 0 } else { step };
                device.write(path, format!("{what}").as_bytes()).unwrap();
                done.push(format!("{at} writes {path} {what}"));
            }
            3 if !files.is_empty() => {
                let path = &files[dice.below(files.len())];
                device.write(path, format!("{step}").as_bytes()).unwrap();
                done.push(format!("{at} edits {path} {step}"));
            }
            4 if !files.is_empty() => {
                let path = &files[dice.below(files.len())];
                device.remove(path).unwrap();
                done.push(format!("{at} removes {path}"));
            }
            5 => {
                device.publish().unwrap();
                done.push(format!("{at} publishes"));
            }
            6 if apart => {
                let of = (at + 1 + dice.below(2)) % 3;
                hears_only(&swarm, at, of);
                done.push(format!("{at} hears {of} alone"));
            }
            _ => {
                device.publish().unwrap();
                device.sync().unwrap();
                done.push(format!("{at} publishes and syncs"));
            }
        }
    }
    (swarm, done)
}

/// The account as `swarm`'s logs alone tell it to a machine that has nothing.
fn listed(swarm: &Swarm) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let vault = itsanas_store::Vault::open(dir.path()).unwrap();
    swarm.cloud().with(|cloud| {
        for segment in cloud.segments() {
            vault.put_segment(segment).unwrap();
        }
    });
    let listing = itsanas_store::catalogue(swarm.device(RESTORED).store(), &vault).unwrap();
    listing.files.into_iter().map(|file| file.path).collect()
}

/// What `seed` draws, if it ends in anything but the same files everywhere.
fn differs(seed: u64, apart: bool) -> Option<String> {
    let (mut swarm, done) = lived(seed, apart);
    let three = swarm.settle_and_check().err();
    let listed = listed(&swarm);
    let kept = swarm.device(LAPTOP).list().unwrap();
    // The traces of the deletes are let go of after a time, on each machine.
    let later = itsanas_store::now_unix() + 400 * itsanas_store::trash::DAY;
    for machine in 0..RESTORED {
        let store = swarm.device(machine).store();
        store.forget_traces_before(later).unwrap();
    }
    swarm.set_online(RESTORED, true);
    let four = swarm.settle_and_check().err();
    let files = swarm.device(LAPTOP).list().unwrap();
    let same = three.is_none() && four.is_none() && listed == files && kept == files;
    (!same).then(|| {
        format!(
            "seed {seed}: {three:?}\nrestored: {four:?}\nlisted {listed:?}, held {kept:?} \
             then {files:?}\n{done:#?}"
        )
    })
}

/// Three machines write, edit and delete two names, apart or not, and one that
/// was never there is set up at the end: it lists what they hold from the logs
/// alone, then holds it, the traces of the deletes gone. Two edits alike beside
/// a third gave another copy to each machine, by who met whom first; the first
/// seeds drew that. More of them with `ITSANAS_DRAWN=<count>`. Sabotage: forget
/// those alike once one of them has the name.
#[test]
fn red_team_whatever_was_edited_apart_a_restored_machine_has_the_same_files() {
    all_end_the_same(&[2104, 3690, 2395, 1290, 5876, 503, 520], false);
}

/// The same, each machine hearing at times one log alone. The first seeds
/// drew a version that kept its name and was let go of once the copy beside it
/// was edited. Sabotage: let go of it whoever has the name.
#[test]
fn red_team_logs_heard_one_at_a_time_end_in_the_same_files() {
    all_end_the_same(&[267, 1305, 2079, 350, 626], true);
}

fn all_end_the_same(first: &[u64], apart: bool) {
    let more = std::env::var("ITSANAS_DRAWN").map_or(20, |count| count.parse().unwrap());
    let seeds: Vec<u64> = first.iter().copied().chain(0..more).collect();
    let found: Vec<String> = std::thread::scope(|scope| {
        let parts = seeds.chunks(seeds.len().div_ceil(4));
        let threads: Vec<_> = parts
            .map(|part| scope.spawn(|| part.iter().find_map(|seed| differs(*seed, apart))))
            .collect();
        let found = threads.into_iter();
        found.filter_map(|thread| thread.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// A copy edited or deleted on one machine, while another finds the same
/// content written by a third and merges it into that copy: the edit or the
/// delete never heard of the third, and is still of that copy. Taken for made
/// apart, a copy of the copy stayed on one machine for ever, or the deleted copy
/// did. Sabotage: a copy found alike since is made apart from its edits.
#[test]
fn red_team_a_copy_found_alike_since_still_follows_its_edit_and_its_delete() {
    for (edited, met) in [(true, false), (false, false), (true, true), (false, true)] {
        let swarm = Swarm::new(3).unwrap();
        let mut order = [0, 1, 2];
        order
            .sort_by_key(|at| std::cmp::Reverse(*swarm.device(*at).store().device_id().as_bytes()));
        let [wins, copied, alike] = order.map(|at| swarm.device(at));
        wins.write("a.txt", b"other").unwrap();
        copied.write("a.txt", b"same").unwrap();
        wins.publish().unwrap();
        if met {
            // The third knows the winner, and has a copy of its own beside it.
            alike.write("a.txt", b"same").unwrap();
            alike.sync().unwrap();
        }
        copied.publish().unwrap();
        copied.sync().unwrap();
        wins.sync().unwrap();
        let beside = |files: Vec<String>| files.into_iter().find(|path| path != "a.txt");
        let copy = beside(copied.list().unwrap()).unwrap();
        assert_eq!(beside(wins.list().unwrap()).as_ref(), Some(&copy));

        if !met {
            alike.write("a.txt", b"same").unwrap();
        }
        alike.publish().unwrap();
        wins.sync().unwrap();
        if edited {
            copied.write(&copy, b"edited").unwrap();
        } else {
            copied.remove(&copy).unwrap();
        }
        copied.publish().unwrap();
        swarm.settle_and_check().unwrap();
        let held = beside(wins.list().unwrap());
        assert_eq!(held.is_some(), edited, "{held:?}");
        if edited {
            assert_eq!(wins.read(&copy).unwrap().unwrap(), b"edited");
        }
        assert!(wins.list().unwrap().len() <= 2);
    }
}
