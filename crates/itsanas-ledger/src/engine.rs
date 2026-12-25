//! How the seats agree on the next block.
//!
//! Rounds of two votes, after Tendermint (Buchman, Kwon, Milosevic, 2018).
//! Each round has one proposer. A seat that would take its block says so
//! ([`Stage::Prepare`]); one that saw enough others say it takes the block and
//! is **locked** on it ([`Stage::Commit`]): in later rounds it prepares no
//! other, unless enough seats prepared another since. Enough commits make the
//! block final. Two different blocks cannot both be final at one height, since
//! any two groups that decide share a seat that is neither silent nor lying
//! ([`Seats::quorum`]).
//!
//! What is lost or late costs rounds, never agreement: a round that did not
//! end in time passes its turn on, each a little longer than the one before.
//!
//! This holds only if a seat never says two things in one round, also after a
//! restart: whoever drives this writes [`Engine::vow`] to disk **before** it
//! sends what came out, and gives it back to [`Engine::resume`].

use std::collections::{BTreeMap, BTreeSet};

use itsanas_crypto::{DeviceId, DeviceKeys, Signature, verify};
use serde::{Deserialize, Serialize};

use crate::block::{Block, Hash, Seal, Stage, Vote};
use crate::seats::Seats;

const PROPOSAL_DOMAIN: &str = "itsanas v1 ledger proposal";

/// How long the proposer of the first round has, in milliseconds.
pub const PROPOSE_MS: u64 = 1_500;
/// How long the votes of the first round have once enough came.
pub const VOTE_MS: u64 = 700;
/// How much longer each round is than the one before.
pub const LONGER_MS: u64 = 400;
/// The longest any of them gets.
const LONGEST_MS: u64 = 20_000;
/// Rounds past the current one whose messages are kept.
const AHEAD: u32 = 32;
/// Rounds before the current one whose messages are kept.
const BEHIND: u32 = 8;

/// What this seat makes of blocks: the coordinator behind it.
pub trait Judge {
    /// The next block, or `None` when there is nothing to agree on.
    fn propose(&mut self, height: u64, previous: Hash) -> Option<Block>;
    /// Whether this seat would take `block`, already known to be well made.
    fn accepts(&mut self, block: &Block) -> bool;
}

/// A block put to the vote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub block: Block,
    pub round: u32,
    /// The votes of the seats that prepared it in an earlier round, if enough
    /// did. Carried whole: a seat that said one thing here and another there
    /// would leave some without the votes the others go by.
    pub prepared: Option<Seal>,
    pub signature: Signature,
}

fn proposal_payload(block: &Block, round: u32, prepared: Option<u32>) -> Vec<u8> {
    let mut out = block.header.id().to_vec();
    out.extend_from_slice(&round.to_le_bytes());
    out.push(u8::from(prepared.is_some()));
    out.extend_from_slice(&prepared.unwrap_or(0).to_le_bytes());
    out
}

/// What one seat tells the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    Proposal(Box<Proposal>),
    Vote {
        vote: Vote,
        by: DeviceId,
        signature: Signature,
    },
}

/// What comes out of the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Tell every other seat, once [`Engine::vow`] is on disk.
    Send(Message),
    /// Final: this engine is done.
    Decided { block: Box<Block>, seal: Seal },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Step {
    /// Nothing to agree on yet.
    Idle,
    Propose,
    Prepare,
    Commit,
}

/// What a seat may not forget across a restart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vow {
    height: u64,
    round: u32,
    step: Step,
    locked: Option<(u32, Hash)>,
    valid: Option<(Block, Seal)>,
    mine: Vec<Message>,
}

/// What a seat voted for, `None` being nothing, and its signature.
type Voted = (Option<Hash>, Signature);

/// One seat's side of the agreement on one height.
#[derive(Debug)]
pub struct Engine {
    seats: Seats,
    me: DeviceId,
    chain: Hash,
    height: u64,
    previous: Hash,
    round: u32,
    step: Step,
    locked: Option<(u32, Hash)>,
    valid: Option<(Block, Seal)>,
    proposals: BTreeMap<u32, Proposal>,
    votes: BTreeMap<(u32, Stage), BTreeMap<DeviceId, Voted>>,
    /// The furthest round each seat was heard in.
    furthest: BTreeMap<DeviceId, u32>,
    mine: Vec<Message>,
    /// The current wait: until when, and in which round and step it began.
    wait: Option<(u64, u32, Step)>,
    /// Votes for the round's waits already begun.
    waited: BTreeSet<(u32, Stage)>,
    /// Rounds in which enough prepares were seen for the proposal.
    prepared: BTreeSet<u32>,
    decided: bool,
}

impl Engine {
    /// The agreement on the block after `(height - 1, previous)`.
    #[must_use]
    pub fn new(seats: Seats, me: DeviceId, chain: Hash, height: u64, previous: Hash) -> Self {
        Self {
            seats,
            me,
            chain,
            height,
            previous,
            round: 0,
            step: Step::Idle,
            locked: None,
            valid: None,
            proposals: BTreeMap::new(),
            votes: BTreeMap::new(),
            furthest: BTreeMap::new(),
            mine: Vec::new(),
            wait: None,
            waited: BTreeSet::new(),
            prepared: BTreeSet::new(),
            decided: false,
        }
    }

    /// The same, as `vow` left it: a vow of another height is nothing here.
    #[must_use]
    pub fn resume(mut self, vow: Vow) -> Self {
        if vow.height != self.height {
            return self;
        }
        // First: a word said far ahead of round 0 would not be kept.
        self.round = vow.round;
        for message in &vow.mine {
            self.note(message.clone());
        }
        self.step = vow.step;
        self.locked = vow.locked;
        self.valid = vow.valid;
        self.mine = vow.mine;
        self
    }

    /// What must be on disk before anything this said is sent.
    #[must_use]
    pub fn vow(&self) -> Vow {
        Vow {
            height: self.height,
            round: self.round,
            step: self.step,
            locked: self.locked,
            valid: self.valid.clone(),
            mine: self.mine.clone(),
        }
    }

    #[must_use]
    pub const fn height(&self) -> u64 {
        self.height
    }

    /// The round it is in; 0 while nothing is late.
    #[must_use]
    pub const fn round(&self) -> u32 {
        self.round
    }

    /// Everything known at this height that another seat may lack.
    #[must_use]
    pub fn known(&self) -> Vec<Message> {
        let proposals = self
            .proposals
            .values()
            .map(|proposal| Message::Proposal(Box::new(proposal.clone())));
        let votes = self.votes.iter().flat_map(|((round, stage), votes)| {
            votes.iter().map(|(by, (block, signature))| Message::Vote {
                vote: self.vote(*round, *stage, *block),
                by: *by,
                signature: *signature,
            })
        });
        proposals.chain(votes).collect()
    }

    /// Take in what another seat said.
    pub fn hear(
        &mut self,
        message: Message,
        keys: &DeviceKeys,
        judge: &mut impl Judge,
        now_ms: u64,
    ) -> Vec<Out> {
        if self.decided || !self.genuine(&message) || !self.note(message) {
            return Vec::new();
        }
        let mut out = Vec::new();
        // Somebody has something to agree on.
        if self.step == Step::Idle {
            self.begin(self.round, keys, judge, now_ms, &mut out);
        }
        self.settle(keys, judge, now_ms, &mut out);
        out
    }

    /// Let time pass: a wait that is over ends its step.
    pub fn tick(&mut self, keys: &DeviceKeys, judge: &mut impl Judge, now_ms: u64) -> Vec<Out> {
        let mut out = Vec::new();
        if self.decided {
            return out;
        }
        if self.step == Step::Idle {
            // Every seat begins once it has something to say, not the proposer
            // alone: one that is down would hold everybody at the start.
            if judge.propose(self.height, self.previous).is_none() {
                return out;
            }
            self.begin(0, keys, judge, now_ms, &mut out);
        } else if self.wait.is_none() {
            // Back from a restart, in the middle of a step.
            self.wait_for(now_ms, PROPOSE_MS);
        } else if self.wait.is_some_and(|(until, ..)| now_ms < until) {
            // No rule reads the clock: with no wait over and nothing heard
            // since, there is nothing to settle.
            return out;
        }
        if let Some((until, round, step)) = self.wait
            && now_ms >= until
        {
            self.wait = None;
            if (round, step) == (self.round, self.step) {
                match step {
                    Step::Propose => {
                        self.say(Stage::Prepare, None, keys, &mut out);
                        self.step = Step::Prepare;
                        self.wait_for(now_ms, PROPOSE_MS);
                    }
                    // Enough prepares, and not for one block; or too few seats
                    // reached at all, when saying "none" costs nothing.
                    Step::Prepare => {
                        self.say(Stage::Commit, None, keys, &mut out);
                        self.step = Step::Commit;
                        self.wait_for(now_ms, PROPOSE_MS);
                    }
                    Step::Commit
                        if self.heard(self.round, Stage::Commit) >= self.seats.quorum() =>
                    {
                        self.begin(self.round + 1, keys, judge, now_ms, &mut out);
                    }
                    // Too few seats answer: wait for them in this round.
                    _ => self.wait_for(now_ms, PROPOSE_MS),
                }
            }
        }
        self.settle(keys, judge, now_ms, &mut out);
        out
    }

    fn vote(&self, round: u32, stage: Stage, block: Option<Hash>) -> Vote {
        Vote {
            chain: self.chain,
            height: self.height,
            round,
            stage,
            block,
        }
    }

    fn said(&self, round: u32, stage: Stage, by: DeviceId) -> bool {
        self.votes
            .get(&(round, stage))
            .is_some_and(|votes| votes.contains_key(&by))
    }

    /// Whether `message` is new, of this height, and by the seat it names.
    fn genuine(&self, message: &Message) -> bool {
        match message {
            Message::Proposal(proposal) => {
                let header = &proposal.block.header;
                let proposer = self.seats.proposer(self.height, proposal.round);
                (header.chain, header.height, header.previous)
                    == (self.chain, self.height, self.previous)
                    && !self.proposals.contains_key(&proposal.round)
                    && proposal.block.check().is_ok()
                    && verify(
                        proposer.as_bytes(),
                        PROPOSAL_DOMAIN,
                        &proposal_payload(
                            &proposal.block,
                            proposal.round,
                            proposal.prepared.as_ref().map(|seal| seal.round),
                        ),
                        proposal.signature,
                    )
                    .is_ok()
                    && proposal.prepared.as_ref().is_none_or(|seal| {
                        seal.round < proposal.round
                            && seal.check_at(Stage::Prepare, &self.seats, header).is_ok()
                    })
            }
            Message::Vote {
                vote,
                by,
                signature,
            } => {
                (vote.chain, vote.height) == (self.chain, self.height)
                    && self.seats.holds(*by)
                    && !self.said(vote.round, vote.stage, *by)
                    && vote.signed_by(*by, *signature)
            }
        }
    }

    /// Keep `message`; whether it says anything new. The first word of a seat
    /// in a round is the one that counts.
    fn note(&mut self, message: Message) -> bool {
        let (round, by) = match &message {
            Message::Proposal(proposal) => (
                proposal.round,
                self.seats.proposer(self.height, proposal.round),
            ),
            Message::Vote { vote, by, .. } => (vote.round, *by),
        };
        let furthest = self.furthest.entry(by).or_insert(0);
        let further = round > *furthest;
        *furthest = round.max(*furthest);
        if round > self.round.saturating_add(AHEAD) {
            return further;
        }
        if round < self.round.saturating_sub(BEHIND) {
            return false;
        }
        match message {
            Message::Proposal(proposal) => {
                let new = !self.proposals.contains_key(&round);
                if new {
                    self.proposals.insert(round, *proposal);
                }
                new
            }
            Message::Vote {
                vote,
                by,
                signature,
            } => {
                let votes = self.votes.entry((round, vote.stage)).or_default();
                let new = !votes.contains_key(&by);
                if new {
                    votes.insert(by, (vote.block, signature));
                }
                new
            }
        }
    }

    fn heard(&self, round: u32, stage: Stage) -> usize {
        self.votes.get(&(round, stage)).map_or(0, BTreeMap::len)
    }

    /// Whether enough seats said `block` at `stage` of `round`.
    fn enough(&self, round: u32, stage: Stage, block: Option<Hash>) -> bool {
        let votes = self.votes.get(&(round, stage));
        votes.is_some_and(|votes| {
            votes.values().filter(|(said, _)| *said == block).count() >= self.seats.quorum()
        })
    }

    fn votes_for(&self, round: u32, stage: Stage, id: Hash) -> Vec<(DeviceId, Signature)> {
        self.votes
            .get(&(round, stage))
            .into_iter()
            .flatten()
            .filter(|(_, (said, _))| *said == Some(id))
            .map(|(by, (_, signature))| (*by, *signature))
            .collect()
    }

    fn wait_for(&mut self, now_ms: u64, first: u64) {
        let wait = first
            .saturating_add(LONGER_MS.saturating_mul(u64::from(self.round)))
            .min(LONGEST_MS);
        self.wait = Some((now_ms.saturating_add(wait), self.round, self.step));
    }

    fn say(&mut self, stage: Stage, block: Option<Hash>, keys: &DeviceKeys, out: &mut Vec<Out>) {
        let vote = self.vote(self.round, stage, block);
        let message = Message::Vote {
            vote,
            by: self.me,
            signature: vote.sign(keys),
        };
        // Said already, before a restart: that word stands.
        if self.note(message.clone()) {
            self.mine.push(message.clone());
            out.push(Out::Send(message));
        }
    }

    fn begin(
        &mut self,
        round: u32,
        keys: &DeviceKeys,
        judge: &mut impl Judge,
        now_ms: u64,
        out: &mut Vec<Out>,
    ) {
        self.round = round;
        self.forget_before(round.saturating_sub(BEHIND));
        self.step = Step::Propose;
        self.wait_for(now_ms, PROPOSE_MS);
        if self.seats.proposer(self.height, round) != self.me || self.proposals.contains_key(&round)
        {
            return;
        }
        let (block, prepared) = match &self.valid {
            Some((block, seal)) => (block.clone(), Some(seal.clone())),
            None => match judge.propose(self.height, self.previous) {
                Some(block) => (block, None),
                // Nothing here: another seat has something, and its turn comes.
                None => return,
            },
        };
        let since = prepared.as_ref().map(|seal| seal.round);
        let signature = keys.sign(PROPOSAL_DOMAIN, &proposal_payload(&block, round, since));
        let message = Message::Proposal(Box::new(Proposal {
            block,
            round,
            prepared,
            signature,
        }));
        self.note(message.clone());
        self.mine.push(message.clone());
        out.push(Out::Send(message));
    }

    /// Let go of rounds long over: seats that disagree for days would fill the
    /// disk with them. A block they may have sealed is not lost with them: who
    /// is locked on it holds it and its votes apart, and proposes it again.
    fn forget_before(&mut self, first: u32) {
        self.proposals.retain(|round, _| *round >= first);
        self.votes.retain(|(round, _), _| *round >= first);
        self.waited.retain(|(round, _)| *round >= first);
        self.prepared.retain(|round| *round >= first);
        self.mine.retain(|message| match message {
            Message::Proposal(proposal) => proposal.round >= first,
            Message::Vote { vote, .. } => vote.round >= first,
        });
    }

    /// Apply every rule until none has anything to add.
    fn settle(
        &mut self,
        keys: &DeviceKeys,
        judge: &mut impl Judge,
        now_ms: u64,
        out: &mut Vec<Out>,
    ) {
        while !self.decided
            && (self.decide(out)
                || self.catch_up(keys, judge, now_ms, out)
                || self.prepare(keys, judge, now_ms, out)
                || self.lock(keys, now_ms, out)
                || self.begin_waits(now_ms))
        {}
    }

    /// Enough commits for a block that is here: it is final. The block may
    /// have come with another round's proposal than the one it was sealed in.
    fn decide(&mut self, out: &mut Vec<Out>) -> bool {
        let found = self.votes.iter().find_map(|((round, stage), votes)| {
            if *stage != Stage::Commit {
                return None;
            }
            let mut said = votes.values().filter_map(|(block, _)| *block);
            let id = said.find(|id| self.enough(*round, *stage, Some(*id)))?;
            let mut proposals = self.proposals.values();
            let proposal = proposals.find(|one| one.block.header.id() == id)?;
            Some((*round, proposal.block.clone(), id))
        });
        let Some((round, block, id)) = found else {
            return false;
        };
        let votes = self.votes_for(round, Stage::Commit, id);
        self.decided = true;
        out.push(Out::Decided {
            block: Box::new(block),
            seal: Seal { round, votes },
        });
        true
    }

    /// Seats enough for one of them to be sound are in a later round: go there.
    fn catch_up(
        &mut self,
        keys: &DeviceKeys,
        judge: &mut impl Judge,
        now_ms: u64,
        out: &mut Vec<Out>,
    ) -> bool {
        let mut rounds: Vec<u32> = self.furthest.values().copied().collect();
        rounds.sort_unstable_by(|a, b| b.cmp(a));
        match rounds.get(self.seats.one_sound() - 1) {
            Some(round) if *round > self.round => {
                self.begin(*round, keys, judge, now_ms, out);
                true
            }
            _ => false,
        }
    }

    /// The round's block is here: say whether this seat would take it.
    fn prepare(
        &mut self,
        keys: &DeviceKeys,
        judge: &mut impl Judge,
        now_ms: u64,
        out: &mut Vec<Out>,
    ) -> bool {
        if self.step != Step::Propose {
            return false;
        }
        let Some(proposal) = self.proposals.get(&self.round) else {
            return false;
        };
        let id = proposal.block.header.id();
        // Locked on another block: only one that enough seats prepared since,
        // or in the same round, may take its place.
        let free = self.locked.is_none_or(|(since, locked)| {
            let prepared = proposal.prepared.as_ref();
            locked == id || prepared.is_some_and(|seal| since <= seal.round)
        });
        // One that enough seats prepared was judged then, by sound ones too. A
        // clock may refuse it now, and the seats locked on it take no other.
        let judged = proposal.prepared.is_some() || self.locked.is_some_and(|(_, on)| on == id);
        let take = free && (judged || judge.accepts(&proposal.block));
        self.say(Stage::Prepare, take.then_some(id), keys, out);
        self.step = Step::Prepare;
        self.wait_for(now_ms, PROPOSE_MS);
        true
    }

    /// Enough prepares for the round's block, or for none: commit to that.
    fn lock(&mut self, keys: &DeviceKeys, now_ms: u64, out: &mut Vec<Out>) -> bool {
        if self.step < Step::Prepare {
            return false;
        }
        if let Some(proposal) = self.proposals.get(&self.round)
            && !self.prepared.contains(&self.round)
        {
            let id = proposal.block.header.id();
            if self.enough(self.round, Stage::Prepare, Some(id)) {
                let seal = Seal {
                    round: self.round,
                    votes: self.votes_for(self.round, Stage::Prepare, id),
                };
                self.valid = Some((proposal.block.clone(), seal));
                self.prepared.insert(self.round);
                if self.step == Step::Prepare {
                    self.locked = Some((self.round, id));
                    self.say(Stage::Commit, Some(id), keys, out);
                    self.step = Step::Commit;
                    self.wait_for(now_ms, PROPOSE_MS);
                }
                return true;
            }
        }
        if self.step == Step::Prepare && self.enough(self.round, Stage::Prepare, None) {
            self.say(Stage::Commit, None, keys, out);
            self.step = Step::Commit;
            self.wait_for(now_ms, PROPOSE_MS);
            return true;
        }
        false
    }

    /// Enough seats voted, and not alike: the rest have a little time.
    fn begin_waits(&mut self, now_ms: u64) -> bool {
        for (step, stage) in [
            (Step::Prepare, Stage::Prepare),
            (Step::Commit, Stage::Commit),
        ] {
            if self.step == step
                && self.heard(self.round, stage) >= self.seats.quorum()
                && self.waited.insert((self.round, stage))
            {
                self.wait_for(now_ms, VOTE_MS);
                return true;
            }
        }
        false
    }
}
