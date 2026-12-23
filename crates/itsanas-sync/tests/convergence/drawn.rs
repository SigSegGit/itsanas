//! Histories drawn from a seed: whatever three machines did of a few files,
//! apart or not, one that was never there ends with the same files.

use super::{LAPTOP, PI, VM};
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
                let what = if dice.below(5) == 0 && std::env::var("SAME").is_ok() {
                    0
                } else {
                    step
                };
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

#[test]
fn fuzz() {
    let n: u64 = std::env::var("N").map_or(3000, |n| n.parse().unwrap());
    let bad: usize = std::thread::scope(|s| {
        (0..4)
            .map(|t| s.spawn(move || run(t * n..(t + 1) * n)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .sum()
    });
    assert_eq!(bad, 0);
}
fn run(seeds: std::ops::Range<u64>) -> usize {
    let mut bad = 0;
    for seed in seeds {
        let (mut swarm, done) = lived(seed);
        let three = swarm.settle_and_check();
        for at in [LAPTOP, PI, VM] {
            let _ = at;
        }
        swarm.set_online(RESTORED, true);
        let four = swarm.settle_and_check();
        if three.is_err() || four.is_err() {
            bad += 1;
            if done.len() < 10 || bad < 2 {
                println!("SEED {seed} three {three:?}\n four {four:?}\n {done:#?}");
            }
        }
    }
    bad
}
