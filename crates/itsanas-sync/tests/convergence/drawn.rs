//! Histories drawn from a seed: whatever three machines did of a few files,
//! apart or not, one that was never there ends with the same files.

use super::LAPTOP;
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

/// Live the history `seed` draws; what was done, for a failure to say.
fn lived(seed: u64) -> (Swarm, Vec<String>) {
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
fn differs(seed: u64) -> Option<String> {
    let (mut swarm, done) = lived(seed);
    let three = swarm.settle_and_check().err();
    let listed = listed(&swarm);
    swarm.set_online(RESTORED, true);
    let four = swarm.settle_and_check().err();
    let files = swarm.device(LAPTOP).list().unwrap();
    (three.is_some() || four.is_some() || listed != files).then(|| {
        format!("seed {seed}: {three:?}\nrestored: {four:?}\nlisted {listed:?}, held {files:?}\n{done:#?}")
    })
}

/// Three machines write, edit and delete two names, apart or not, and one that
/// was never there is set up at the end: it lists what they hold from the logs
/// alone, then holds it. Two edits alike beside a third gave another copy to
/// each machine, by who met whom first; the first seeds drew that. More of them
/// with `ITSANAS_DRAWN=<count>`. Sabotage: let each version of one content have
/// a copy of its own.
#[test]
fn red_team_whatever_was_edited_apart_a_restored_machine_has_the_same_files() {
    let more = std::env::var("ITSANAS_DRAWN").map_or(20, |count| count.parse().unwrap());
    let seeds: Vec<u64> = [2104, 3690, 2395, 1290, 5876, 503, 520]
        .into_iter()
        .chain(0..more)
        .collect();
    let found: Vec<String> = std::thread::scope(|scope| {
        let parts = seeds.chunks(seeds.len().div_ceil(4));
        let threads: Vec<_> = parts
            .map(|part| scope.spawn(|| part.iter().find_map(|seed| differs(*seed))))
            .collect();
        let found = threads.into_iter();
        found.filter_map(|thread| thread.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{}", found.join("\n"));
}
