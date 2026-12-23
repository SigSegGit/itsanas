//! Drawn histories: two accounts of two and three machines, and at times a
//! third given the same folder, edit, delete,
//! rename and put back at random, some away, one restored from nothing. At the
//! end every machine shows the same folder, no edit is lost, and one more
//! exchange writes nothing.

use std::collections::BTreeSet;

use super::*;

/// A sequence of draws, the same for the same seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, count: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((mixed ^ (mixed >> 31)) % count as u64).expect("small")
    }
}

/// Each of another size: the trash knows a version by its date, to the second,
/// and its size.
fn content(n: u32) -> String {
    format!("edit {n}{}", ".".repeat(n as usize))
}

struct World {
    /// The machines of the two accounts.
    machines: Vec<Machine>,
    away: BTreeSet<usize>,
    /// Where the folder is, by account.
    places: BTreeMap<u8, String>,
    /// The share with each account the first gives to.
    shares: BTreeMap<u8, ShareId>,
    /// Contents written and not replaced since by somebody who saw them.
    standing: BTreeSet<String>,
    written: u32,
    told: Vec<String>,
}

fn allow_deletes(machine: &Machine, share: ShareId) {
    let now = itsanas_store::now_unix();
    crate::sharing::notes::allow_deletes(&machine.node.home, share, 1000, now).expect("yes");
}

impl World {
    /// Two accounts, or three on the one folder.
    fn new(third: bool) -> Self {
        let mut machines: Vec<Machine> = [(1, 11), (1, 12), (2, 21), (2, 22), (2, 23)]
            .map(|(account, device)| machine(account, device))
            .into();
        let (given, taken) = shared(&machines[0], &machines[2], true);
        let mut places = BTreeMap::from([(1, given.folder), (2, taken.folder)]);
        let mut shares = BTreeMap::from([(2, given.id)]);
        if third {
            machines.push(machine(3, 31));
            let (given, taken) = shared(&machines[0], &machines[5], true);
            places.insert(3, taken.folder);
            shares.insert(3, given.id);
        }
        Self {
            places,
            shares,
            machines,
            away: BTreeSet::new(),
            standing: BTreeSet::new(),
            written: 0,
            told: Vec::new(),
        }
    }

    /// `to` hears `from`: a sibling's log, or the other account's folder.
    fn meet(&mut self, to: usize, from: usize) -> bool {
        if to == from || self.away.contains(&to) || self.away.contains(&from) {
            return false;
        }
        let (to, from) = (&self.machines[to], &self.machines[from]);
        if to.account == from.account {
            to.syncs_from(from);
            return false;
        }
        // Between two that were given it, nothing is shared.
        if to.account.min(from.account) != 1 {
            return false;
        }
        allow_deletes(to, self.shares[&to.account.max(from.account)]);
        let report = to.takes_from(from);
        // A machine that has not heard its account say yes is offered it again.
        let wrong = report.said.iter().find(|said| !said.contains("shares the"));
        assert!(wrong.is_none(), "{wrong:?}\n{}", self.told.join("\n"));
        report.changed()
    }

    fn step(&mut self, dice: &mut Dice) {
        let at = dice.below(self.machines.len());
        match dice.below(20) {
            0 => {
                if !self.away.remove(&at) && self.away.len() < 2 {
                    self.away.insert(at);
                }
            }
            1..=9 => {
                let from = dice.below(self.machines.len());
                let changed = self.meet(at, from);
                self.told.push(format!("{at} hears {from}: {changed}"));
            }
            _ => self.edit(at, dice),
        }
    }

    fn edit(&mut self, at: usize, dice: &mut Dice) {
        let machine = &self.machines[at];
        let place = &self.places[&machine.account];
        let shown = machine.shows(place);
        let names = ["a", "b.txt", "day/c.txt"];
        let any = |dice: &mut Dice| shown.iter().nth(dice.below(shown.len().max(1)));
        let (store, vault) = (&machine.node.store, &machine.node.vault);
        let told = match dice.below(10) {
            0..=4 => {
                let under = any(dice)
                    .filter(|_| dice.below(3) > 0)
                    .map_or_else(|| names[dice.below(3)].to_owned(), |(path, _)| path.clone());
                self.written += 1;
                let content = content(self.written);
                machine.write(&format!("{place}/{under}"), content.as_bytes());
                if let Some(replaced) = shown.get(&under) {
                    self.standing.remove(replaced);
                }
                self.standing.insert(content.clone());
                format!("{at} writes {under}: {content}")
            }
            5 | 6 => {
                let Some((under, content)) = any(dice) else {
                    return;
                };
                machine.delete(&format!("{place}/{under}"));
                self.standing.remove(content);
                format!("{at} deletes {under}: {content}")
            }
            7 => {
                let Some((under, _)) = any(dice) else { return };
                let new = format!("{place}/moved {}", dice.below(3));
                let old = format!("{place}/{under}");
                if old == new {
                    return;
                }
                let done = itsanas_store::rename_known(store, vault, &old, &new).expect("rename");
                format!("{at} renames {under} to {new}: {done:?}")
            }
            // Put back: from the trash, or an earlier version. What it
            // replaces was seen; it is an old content, which an edit made
            // apart may replace in its turn.
            8 => {
                let trash = itsanas_store::deletion::shared(store, vault).expect("trash");
                let Some(path) = trash.keys().nth(dice.below(trash.len().max(1))) else {
                    return;
                };
                itsanas_store::deletion::restore_shared(store, vault, path).expect("restore");
                format!("{at} takes {path} out of the trash")
            }
            _ => {
                let Some((under, content)) = any(dice) else {
                    return;
                };
                let path = format!("{place}/{under}");
                let versions = itsanas_store::versions(store, vault, &path).expect("versions");
                let old = &versions[dice.below(versions.len())];
                if itsanas_store::bring_back_version(store, vault, &path, &old.id()).expect("back")
                {
                    self.standing.remove(content);
                }
                format!("{at} puts {under} back as it was")
            }
        };
        self.told.push(told);
    }

    /// Everybody back, and heard by everybody until nothing moves.
    fn settle(&mut self) {
        self.away.clear();
        // Twice: hearing a log writes nothing, and may be what the next needs.
        let mut quiet = 0;
        for round in 0.. {
            let heads = |world: &Self| -> Vec<_> {
                let machines = world.machines.iter();
                machines
                    .map(|machine| {
                        machine.node.store.flush_segment().expect("flush");
                        machine.node.store.head_segment().expect("head")
                    })
                    .collect()
            };
            let before = heads(self);
            let all = self.machines.len();
            for to in 0..all {
                for from in 0..all {
                    self.meet(to, from);
                }
            }
            quiet = if heads(self) == before { quiet + 1 } else { 0 };
            if quiet == 2 {
                return;
            }
            assert!(round < 10, "they never settle:\n{}", self.told.join("\n"));
        }
    }

    /// What each path held at machine `at`, now first, for a failure to show.
    fn histories(&self, at: usize) -> String {
        let machine = &self.machines[at];
        let place = self.places[&machine.account].clone();
        let (store, vault) = (&machine.node.store, &machine.node.vault);
        let folders = sharing::folders(store, vault, std::slice::from_ref(&place)).expect("read");
        let told = |hash: &Option<[u8; 32]>| match hash {
            None => "deleted".to_owned(),
            Some(hash) => (1..=self.written)
                .map(content)
                .find(|content| blake3::hash(content.as_bytes()).as_bytes() == hash)
                .unwrap_or_default(),
        };
        let rows = &folders.at(&place).expect("asked for").rows;
        rows.iter()
            .map(|(path, row)| {
                let now = row.word().now;
                let all: Vec<String> = std::iter::once(&now).chain(&row.past).map(told).collect();
                format!("{at} has {path}: {}", all.join(", "))
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn check(&self, seed: u64) {
        let told = || format!("seed {seed}\n{}", self.told.join("\n"));
        let shows = |at: usize| {
            let machine = &self.machines[at];
            machine.shows(&self.places[&machine.account])
        };
        let folder = shows(0);
        let names = folder
            .keys()
            .any(|path| itsanas_store::conflict::is_sibling(path));
        assert!(!names, "{folder:?}");
        for at in 1..self.machines.len() {
            assert_eq!(
                shows(at),
                folder,
                "machine {at} of {}\n{}\n{}",
                told(),
                self.histories(0),
                self.histories(at)
            );
        }
        for machine in &self.machines {
            let node = &machine.node;
            let listing = itsanas_store::catalogue(&node.store, &node.vault).expect("list");
            let trash = itsanas_store::deletion::shared(&node.store, &node.vault).expect("trash");
            let under = format!("{}/", self.places[&machine.account]);
            for file in &listing.files {
                let known = file.path.strip_prefix(&under);
                assert!(
                    known.is_some_and(|path| folder.contains_key(path))
                        || trash.contains_key(&file.path),
                    "{} is nowhere, {}\n{}",
                    file.path,
                    told(),
                    (0..self.machines.len())
                        .map(|at| self.histories(at))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
            }
        }
        let here: BTreeSet<&String> = folder.values().collect();
        let lost: Vec<_> = self
            .standing
            .iter()
            .filter(|content| !here.contains(content))
            .collect();
        assert!(
            lost.is_empty(),
            "{lost:?} is lost: {}\n{}\n{}",
            told(),
            self.histories(0),
            self.histories(3)
        );
    }
}

fn drawn(seed: u64, steps: usize, third: bool) {
    let mut dice = Dice(seed);
    let mut world = World::new(third);
    world.settle();
    for step in 0..steps {
        world.step(&mut dice);
        if step == steps / 2 {
            // Bob's first machine is lost, and another takes its place with
            // nothing but the account. What it alone had is lost with it.
            world.settle();
            world.machines[2] = machine(2, 24);
        }
    }
    world.settle();
    world.check(seed);
}

/// Sabotages: stamp what is taken with this device's own version; compare
/// dates alone; leave the trash out of what is told.
#[test]
fn red_team_whatever_two_accounts_do_they_end_with_the_same_folder_and_no_edit_lost() {
    if let Ok(seeds) = std::env::var("ITSANAS_SHARED_SEEDS") {
        let (seeds, steps) = seeds.split_once(' ').expect("how many, how long");
        let (from, seeds) = seeds.split_once("..").expect("from..to");
        let number = |text: &str| text.parse::<u64>().expect("a number");
        for seed in number(from)..number(seeds) {
            println!("seed {seed}");
            drawn(seed, steps.parse().expect("a number"), seed % 2 == 1);
        }
        return;
    }
    for seed in 1..=4 {
        drawn(seed, 40, seed == 4);
    }
}
