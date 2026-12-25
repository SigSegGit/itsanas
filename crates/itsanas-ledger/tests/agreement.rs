//! Seats agreeing over a network that loses, delays and repeats.

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceId, DeviceKeys, SecretBytes};
use itsanas_ledger::block::{Block, Hash, Stage, Vote};
use itsanas_ledger::engine::{Engine, Judge, Message, Out, Vow};
use itsanas_ledger::seats::{Seat, Seats, Trust};

const CHAIN: Hash = [3; 32];

struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }
}

struct Clerk {
    me: DeviceId,
    fact: Option<Vec<u8>>,
}

impl Judge for Clerk {
    fn propose(&mut self, height: u64, previous: Hash) -> Option<Block> {
        let fact = self.fact.clone()?;
        Some(Block::after(
            CHAIN,
            (height, previous),
            1,
            self.me,
            vec![fact],
        ))
    }

    fn accepts(&mut self, block: &Block) -> bool {
        block.facts.iter().all(|fact| fact != b"never")
    }
}

struct Member {
    keys: DeviceKeys,
    clerk: Clerk,
    engine: Engine,
    vow: Vow,
    decided: Option<Hash>,
    down: bool,
}

struct Net {
    seats: Seats,
    members: Vec<Member>,
    /// Due at, for whom, what.
    mail: Vec<(u64, usize, Message)>,
    now: u64,
    random: Random,
    /// Percent of messages lost, and the longest delay.
    loss: u64,
    delay: u64,
    /// A block some seat holds sealed.
    finished: Option<Hash>,
}

fn keys(n: usize) -> DeviceKeys {
    DeviceKeys::from_seed(&SecretBytes::new([u8::try_from(n + 1).unwrap(); 32]))
}

impl Net {
    fn new(count: usize, trust: Trust, seed: u64) -> Self {
        let seat = |n| Seat {
            device: keys(n).device_id(),
            address: "c.example:1".to_owned(),
        };
        let seats = Seats::new((0..count).map(seat).collect(), trust).unwrap();
        let members = (0..count).map(|n| Self::member(&seats, n)).collect();
        Self {
            seats,
            members,
            mail: Vec::new(),
            now: 0,
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            loss: 0,
            delay: 50,
            finished: None,
        }
    }

    fn member(seats: &Seats, n: usize) -> Member {
        let me = keys(n).device_id();
        let engine = Engine::new(seats.clone(), me, CHAIN, 1, CHAIN);
        Member {
            vow: engine.vow(),
            engine,
            clerk: Clerk {
                me,
                fact: Some(vec![u8::try_from(n).unwrap()]),
            },
            keys: keys(n),
            decided: None,
            down: false,
        }
    }

    fn post(&mut self, to: usize, message: Message) {
        if self.random.below(100) >= self.loss {
            let at = self.now + 1 + self.random.below(self.delay);
            self.mail.push((at, to, message));
        }
    }

    fn handle(&mut self, from: usize, outs: Vec<Out>) {
        self.members[from].vow = self.members[from].engine.vow();
        for out in outs {
            match out {
                Out::Send(message) => {
                    for to in (0..self.members.len()).filter(|to| *to != from) {
                        self.post(to, message.clone());
                    }
                }
                Out::Decided { block, seal } => {
                    assert_eq!(seal.check(&self.seats, &block.header), Ok(()));
                    self.members[from].decided = Some(block.header.id());
                    self.finished = Some(block.header.id());
                }
            }
        }
    }

    fn step(&mut self) {
        self.now += 25;
        let now = self.now;
        let due = self
            .mail
            .extract_if(.., |(at, ..)| *at <= now)
            .collect::<Vec<_>>();
        for (_, to, message) in due {
            let member = &mut self.members[to];
            if !member.down {
                let outs = member
                    .engine
                    .hear(message, &member.keys, &mut member.clerk, now);
                self.handle(to, outs);
            }
        }
        for n in 0..self.members.len() {
            let member = &mut self.members[n];
            if member.down {
                continue;
            }
            let outs = member.engine.tick(&member.keys, &mut member.clerk, now);
            self.handle(n, outs);
            // What was lost is said again, and a sealed block handed over to
            // who lacks it, as the links do.
            if self.random.below(40) == 0 {
                if self.members[n].decided.is_none() {
                    self.members[n].decided = self.finished;
                }
                for message in self.members[n].engine.known() {
                    let to = usize::try_from(self.random.below(self.members.len() as u64)).unwrap();
                    self.post(to, message);
                }
            }
        }
    }

    /// Until every seat that is up decided; the time it took.
    fn run(&mut self) -> u64 {
        while self.members.iter().any(|m| !m.down && m.decided.is_none()) {
            self.step();
            assert!(self.now < 600_000, "no agreement in ten minutes");
        }
        self.now
    }

    fn agreed(&self) {
        let said: Vec<_> = self.members.iter().filter_map(|m| m.decided).collect();
        assert!(said.windows(2).all(|two| two[0] == two[1]), "two decisions");
    }
}

#[test]
fn one_seat_alone_decides_at_once_and_three_in_one_round() {
    assert!(Net::new(1, Trust::OneOperator, 1).run() < 200);
    let mut net = Net::new(3, Trust::OneOperator, 1);
    assert!(net.run() < 500, "{} ms", net.now);
    net.agreed();
}

#[test]
fn nothing_is_said_while_there_is_nothing_to_agree_on() {
    let mut net = Net::new(3, Trust::OneOperator, 1);
    for member in &mut net.members {
        member.clerk.fact = None;
    }
    for _ in 0..1000 {
        net.step();
    }
    assert_eq!(net.mail.len(), 0);
    // One seat hearing of something is enough for all of them.
    net.members[1].clerk.fact = Some(vec![9]);
    let since = net.now;
    assert!(net.run() - since < 15_000);
    net.agreed();
}

/// Sabotage: never leave the round of a silent proposer.
#[test]
fn a_seat_that_is_down_costs_a_round_and_not_the_agreement() {
    for down in 0..3 {
        let mut net = Net::new(3, Trust::OneOperator, 5);
        net.members[down].down = true;
        assert!(net.run() < 10_000, "seat {down} down: {} ms", net.now);
        net.agreed();
    }
}

/// THE ATTACK, by the weather: a third of all messages lost, the rest late by
/// up to three seconds, seats that stop and come back with only what they had
/// written down. No two of them may ever decide differently.
///
/// Sabotage: come back without the vow; prepare another block while locked.
#[test]
fn red_team_loss_delay_and_restarts_never_make_two_decisions() {
    for seed in 1..=20 {
        let count = 3 + usize::try_from(seed % 3).unwrap();
        let mut net = Net::new(count, Trust::OneOperator, seed);
        (net.loss, net.delay) = (35, 3_000);
        while net.members.iter().any(|m| m.decided.is_none()) {
            net.step();
            assert!(net.now < 3_600_000, "seed {seed}: no agreement in an hour");
            let n = usize::try_from(net.random.below(count as u64)).unwrap();
            if net.random.below(60) == 0 && net.members[n].decided.is_none() {
                net.members[n].down = !net.members[n].down;
                let back = Net::member(&net.seats, n);
                let member = &mut net.members[n];
                member.engine = back.engine.resume(member.vow.clone());
            }
            if net.members.iter().all(|m| m.down || m.decided.is_some()) {
                net.members.iter_mut().for_each(|m| m.down = false);
            }
        }
        net.agreed();
    }
}

/// THE ATTACK, by a seat: it proposes one block to half of the others and
/// another to the rest, and votes for both. With four seats of several
/// operators the three honest ones agree all the same.
///
/// Sabotage: a majority for several operators.
#[test]
fn red_team_a_seat_that_says_two_things_never_makes_two_decisions() {
    for seed in 1..=40 {
        let mut net = Net::new(4, Trust::SeveralOperators, seed);
        (net.loss, net.delay) = (10, 400);
        // The first proposer of height 1.
        let first = net.seats.proposer(1, 0);
        let liar = (0..4).find(|n| keys(*n).device_id() == first).unwrap();
        net.members[liar].down = true;
        let mut forged = Vec::new();
        for (side, fact) in [b"left".to_vec(), b"right".to_vec()]
            .into_iter()
            .enumerate()
        {
            let mut twin = Net::member(&net.seats, liar);
            twin.clerk.fact = Some(fact);
            let outs = twin.engine.tick(&twin.keys, &mut twin.clerk, 0);
            for out in outs {
                let Out::Send(message) = out else { continue };
                if let Message::Proposal(proposal) = &message {
                    for stage in [Stage::Prepare, Stage::Commit] {
                        let vote = Vote {
                            chain: CHAIN,
                            height: 1,
                            round: 0,
                            stage,
                            block: Some(proposal.block.header.id()),
                        };
                        let signature = vote.sign(&twin.keys);
                        let by = first;
                        forged.push((
                            side,
                            Message::Vote {
                                vote,
                                by,
                                signature,
                            },
                        ));
                    }
                }
                forged.push((side, message));
            }
        }
        for (side, message) in forged {
            for to in (0..4).filter(|to| *to != liar && to % 2 == side) {
                net.mail.push((1, to, message.clone()));
            }
        }
        net.run();
        net.agreed();
    }
}

/// Sabotage: take a vote without checking who signed it.
#[test]
fn red_team_words_nobody_seated_said_change_nothing() {
    let net = Net::new(3, Trust::OneOperator, 1);
    let mut member = Net::member(&net.seats, 0);
    let stranger = keys(9);
    let vote = Vote {
        chain: CHAIN,
        height: 1,
        round: 5,
        stage: Stage::Commit,
        block: Some([1; 32]),
    };
    let mut hear = |vote: Vote, by: DeviceId, signer: &DeviceKeys| {
        let signature = vote.sign(signer);
        let message = Message::Vote {
            vote,
            by,
            signature,
        };
        let outs = member
            .engine
            .hear(message, &member.keys, &mut member.clerk, 0);
        (outs, member.engine.known().len())
    };
    for (vote, by, signer) in [
        (vote, stranger.device_id(), &stranger),
        (vote, keys(1).device_id(), &stranger),
        (Vote { height: 2, ..vote }, keys(1).device_id(), &keys(1)),
        (
            Vote {
                chain: [4; 32],
                ..vote
            },
            keys(1).device_id(),
            &keys(1),
        ),
    ] {
        assert_eq!(hear(vote, by, signer), (Vec::new(), 0));
    }
    let (_, known) = hear(vote, keys(1).device_id(), &keys(1));
    assert!(known > 0, "a genuine one was refused too");
}

/// A block one seat would not take is not decided while a sound group is.
#[test]
fn a_block_the_others_refuse_is_passed_over() {
    let mut net = Net::new(3, Trust::OneOperator, 2);
    let first = net.seats.proposer(1, 0);
    let bad = (0..3).find(|n| keys(*n).device_id() == first).unwrap();
    net.members[bad].clerk.fact = Some(b"never".to_vec());
    net.run();
    net.agreed();
    let facts: BTreeMap<_, _> = net
        .members
        .iter()
        .map(|m| (m.engine.round(), m.decided))
        .collect();
    assert!(facts.keys().all(|round| *round > 0), "{facts:?}");
}
