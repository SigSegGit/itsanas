//! A year of one account, accelerated, on several machines, then every file
//! compared on every machine (HANDOVER §8 32 (b)).
//!
//! Three machines of one account and a host of another, each with a real store,
//! vault, folder and daemon passes, meet over loopback. Beside them, a model
//! ([`model::Model`]) says what the account must hold. A defect lost edits
//! without a word once a log passed 256 segments, and no test had an account
//! that old.
//!
//! Everything is drawn from a seed, printed first: a failure is played again
//! with `ITSANAS_AGEING_SEED=<seed>`. `ITSANAS_AGEING_DAYS` sizes the long run.
//!
//! # What does not age
//!
//! The product reads the real clock, and a simulated day lasts a second of it.
//! So nothing here is a month old by its own dates: a file whose days in the
//! trash are over is one deleted with an old date, traces go in a sweep told
//! that a year went by, and what expires by silence (a host's proof, a claim)
//! never does.

mod acts;
mod check;
mod fleet;
mod model;

use std::collections::BTreeSet;

use self::{
    fleet::{Fleet, Machine},
    model::{Dice, Model},
};

/// How much is lived.
#[derive(Clone, Copy, Debug)]
struct Life {
    /// Edits each machine wrote before the first day, a segment each: a log
    /// past 256 without its days.
    before: [u64; 3],
    days: u64,
    /// Each machine is sat at one day in so many.
    rests: u64,
    /// The most a person does in one sitting.
    acts: u64,
    /// Every how many days all meet and everything is compared.
    compared_every: u64,
    /// Every how many days a limit is set or lifted, and the room another
    /// account gives is given or ended.
    season: u64,
    /// The segments each machine's log must have reached.
    segments: [u64; 3],
}

/// One account living its days.
struct Year {
    life: Life,
    dice: Dice,
    model: Model,
    fleet: Fleet,
    /// The day the machine that comes and goes comes back, or leaves.
    turns_on: u64,
    here: bool,
    done: u64,
    /// How many machines were restored from nothing.
    restored: u8,
}

impl Year {
    fn begin(life: Life, seed: u64, coordinator: std::net::SocketAddr) -> Self {
        let mut year = Self {
            life,
            dice: Dice::new(seed),
            model: Model::default(),
            fleet: Fleet::found(coordinator, seed),
            turns_on: 3,
            here: true,
            done: 0,
            restored: 0,
        };
        for (at, edits) in life.before.into_iter().enumerate() {
            acts::edits(&year.fleet.machines[at], &mut year.model, edits);
        }
        year
    }

    /// Machine `at` sits down: what came is taken in, some files change, and
    /// the folder is looked at again.
    fn sitting(&mut self, at: usize) {
        self.fleet.look(at, self.dice.one_in(9));
        let acts = self.dice.from(1, self.life.acts);
        self.done += acts::sitting(
            &self.fleet.machines[at],
            &mut self.model,
            &mut self.dice,
            acts,
        );
        self.fleet.look(at, false);
        if self.dice.one_in(10) {
            // Saved as the round begins: no look sees it before what it brings.
            acts::save_late(&self.fleet.machines[at], &mut self.model, &mut self.dice);
        }
    }

    /// The machine that comes and goes leaves for days or weeks, or comes back.
    fn coming_and_going(&mut self, day: u64) {
        if day < self.turns_on {
            return;
        }
        self.here = !self.here;
        let stays = if self.here { (3, 15) } else { (2, 40) };
        self.turns_on = day + self.dice.from(stays.0, stays.1);
    }

    /// The sessions of a day: not every day, and some cut in the middle.
    fn sessions(&mut self) {
        let mut pairs = Vec::new();
        if self.dice.one_in(self.life.rests.min(2)) {
            pairs.push(if self.dice.one_in(2) { (0, 1) } else { (1, 0) });
        }
        if self.here && self.dice.one_in(self.life.rests.min(2)) {
            pairs.push((2, usize::from(self.dice.one_in(2))));
        }
        if self.dice.one_in(6) {
            pairs.push((usize::from(self.dice.one_in(2)), fleet::HOST));
        }
        for (from, to) in pairs {
            let cut = self.dice.one_in(7).then(|| self.dice.from(2_000, 60_000));
            self.fleet.meet(from, to, cut);
        }
    }

    /// What a machine's year has besides files: room given and ended, a limit
    /// set and lifted, chunks collected, a store closed and opened again.
    fn upkeep(&mut self, day: u64) {
        let season = day / self.life.season;
        let begins = season.is_multiple_of(2);
        match day % self.life.season {
            1 => self.fleet.room(begins),
            2 => {
                let limit = begins.then(|| self.dice.from(2, 6));
                self.fleet.limit(1, limit);
            }
            _ => {}
        }
        if self.dice.one_in(6) {
            let at = self.dice.below(3);
            self.fleet.collect(at);
        }
        if self.dice.one_in(8) {
            let at = self.dice.below(fleet::HOST + 1);
            self.fleet.reopen(at);
        }
    }

    fn day(&mut self, day: u64) {
        self.coming_and_going(day);
        self.model.today = day;
        self.upkeep(day);
        for at in 0..3 {
            if self.dice.one_in(self.life.rests) {
                self.sitting(at);
            }
        }
        self.sessions();
    }

    /// Everybody meets, then every machine is compared with the model.
    fn compare(&mut self, when: &str) {
        self.fleet.everybody_meets();
        self.fleet.settle(&mut self.model);
        self.fleet.tell_what_differs(&self.model);
        for machine in &self.fleet.machines[..fleet::HOST] {
            check::machine(machine, &self.model, when);
        }
        check::held_somewhere(&self.fleet.machines, &self.model, when);
        check::same_words(&self.fleet.machines[..fleet::HOST], when);
    }

    fn live(&mut self) {
        for day in 1..=self.life.days {
            self.day(day);
            if day % self.life.compared_every == 0 && day < self.life.days {
                self.compare(&format!("day {day}"));
                self.start_again_from_nothing(&format!("day {day}"));
            }
        }
        self.compare("the last day");
        self.forget_the_traces();
        self.compare("once the traces are gone");
        self.start_again_from_nothing("once the traces are gone");
    }

    /// More than a year later the traces of every delete go, on every machine,
    /// and what the logs still say of a deleted file brings none back.
    fn forget_the_traces(&mut self) {
        let mut gone = 0;
        for machine in &self.fleet.machines[..fleet::HOST] {
            gone += machine.sweep_the_traces();
        }
        assert!(gone > 0, "a year of deletes left no trace to sweep");
        for at in 0..3 {
            self.sitting(at);
        }
    }

    /// A machine restored from the words alone lists what the others do, then
    /// holds it: whenever it is, the account goes on afterwards.
    fn start_again_from_nothing(&mut self, when: &str) {
        self.restored += 1;
        let new = self.fleet.restored(self.restored);
        // From the logs alone, whole after one session, before any content.
        self.fleet.hear_from(&new, 0);
        let listed = format!("{when}, with nothing downloaded");
        check::listing(&new, &self.model, &listed);
        for at in [0, 1, 2, fleet::HOST] {
            self.fleet.meet_with(&new, at);
        }
        let new = new.looked();
        let restored = format!("{when}, restored from nothing");
        check::machine(&new, &self.model, &restored);
        check::same_words([&new, &self.fleet.machines[0]], &restored);
        let shown = |machine: &Machine| machine.listed().into_keys().collect::<BTreeSet<_>>();
        assert_eq!(shown(&new), shown(&self.fleet.machines[0]));
    }
}

/// Live `life` from `seed`, or from the one the environment gives.
fn lived(life: Life, seed: u64) {
    let seed = from_environment("ITSANAS_AGEING_SEED").unwrap_or(seed);
    println!("ageing: ITSANAS_AGEING_SEED={seed}, {life:?}");
    crate::testing::with_directory(|coordinator, _| {
        let mut year = Year::begin(life, seed, coordinator);
        year.live();
        let segments = year.fleet.segments();
        println!(
            "ageing: seed {seed}: {} acts, {} files, segments {segments:?}",
            year.done,
            year.model.live.len(),
        );
        assert!(
            segments
                .iter()
                .zip(life.segments)
                .all(|(count, least)| *count >= least),
            "too young to say anything: {segments:?}"
        );
    });
}

fn from_environment(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.trim().parse().ok()
}

/// Weeks of an account whose logs are already past 256 segments, compared on
/// every machine and on one restored in the middle, then at the end. Sabotage:
/// read a log only up to its 256th segment again.
#[test]
fn red_team_an_account_that_aged_lists_and_holds_the_same_files_on_every_machine() {
    lived(
        Life {
            before: [260, 0, 40],
            days: 9,
            rests: 1,
            acts: 6,
            compared_every: 5,
            // A limit holds on the last day.
            season: 3,
            segments: [265, 10, 45],
        },
        1,
    );
}

/// The whole year, several seeds: forty minutes in release, or less days.
#[test]
#[ignore = "forty minutes in release: cargo test --release -p itsanas-cli --lib ageing -- --ignored"]
fn red_team_a_year_of_use_leaves_every_machine_with_the_same_files() {
    let days = from_environment("ITSANAS_AGEING_DAYS").unwrap_or(365);
    let life = Life {
        before: [650; 3],
        days,
        rests: 4,
        acts: 20,
        compared_every: 60,
        season: 30,
        segments: [if days < 365 { 650 + days / 4 } else { 1_000 }; 3],
    };
    match from_environment("ITSANAS_AGEING_SEED") {
        Some(seed) => lived(life, seed),
        // At once: they wait for the disk, mostly.
        None => std::thread::scope(|scope| {
            for seed in 1..=3 {
                scope.spawn(move || lived(life, seed));
            }
        }),
    }
}
