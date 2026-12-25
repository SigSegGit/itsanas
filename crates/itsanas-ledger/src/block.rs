//! The chain: blocks that name the one before them, and the seal that says
//! the seats agreed.
//!
//! The header commits to its facts by the root of a hash tree, so one fact can
//! be shown to be in a block without the others ([`Proof`]), and the facts of
//! an old block can be erased without breaking the chain: what is left is a
//! hash nobody can read a name out of.

use itsanas_crypto::{DeviceId, DeviceKeys, Signature, message_digest, verify};
use serde::{Deserialize, Serialize};

use crate::{Refused, seats::Seats};

pub type Hash = [u8; 32];

const HEADER_DOMAIN: &str = "itsanas v1 ledger header";
const FACT_DOMAIN: &str = "itsanas v1 ledger fact";
const NODE_DOMAIN: &str = "itsanas v1 ledger tree";
const VOTE_DOMAIN: &str = "itsanas v1 ledger vote";

/// Most facts in one block.
pub const MAX_FACTS: usize = 512;
/// Most bytes of facts in one block.
pub const MAX_BLOCK_BYTES: usize = 1 << 20;

/// What the seats sign.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    /// Which chain: the hash of what it was founded on.
    pub chain: Hash,
    pub height: u64,
    /// The header before it; the chain's own hash for the first.
    pub previous: Hash,
    /// The proposer's clock, never before the block it follows.
    pub at_unix: u64,
    pub root: Hash,
    pub count: u32,
    pub proposer: DeviceId,
}

impl Header {
    #[must_use]
    pub fn id(&self) -> Hash {
        let mut out = Vec::with_capacity(156);
        out.extend_from_slice(&self.chain);
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&self.previous);
        out.extend_from_slice(&self.at_unix.to_le_bytes());
        out.extend_from_slice(&self.root);
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(self.proposer.as_bytes());
        message_digest(HEADER_DOMAIN, &out)
    }
}

/// A header and its facts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub header: Header,
    pub facts: Vec<Vec<u8>>,
}

/// The name of one fact: what a duplicate is told by.
#[must_use]
pub fn fact_id(fact: &[u8]) -> Hash {
    message_digest(FACT_DOMAIN, fact)
}

fn pair(left: &Hash, right: &Hash) -> Hash {
    let mut both = [0u8; 64];
    both[..32].copy_from_slice(left);
    both[32..].copy_from_slice(right);
    message_digest(NODE_DOMAIN, &both)
}

/// One level up: pairs hashed, an odd last one carried.
fn above(level: &[Hash]) -> Vec<Hash> {
    level
        .chunks(2)
        .map(|two| match two {
            [left, right] => pair(left, right),
            [last] => *last,
            _ => [0; 32],
        })
        .collect()
}

/// The root over the names of facts, in order.
#[must_use]
pub fn root(ids: &[Hash]) -> Hash {
    let mut level = ids.to_vec();
    while level.len() > 1 {
        level = above(&level);
    }
    level.first().copied().unwrap_or([0; 32])
}

impl Block {
    /// The block that follows `previous` with `facts`.
    #[must_use]
    pub fn after(
        chain: Hash,
        (height, previous): (u64, Hash),
        at_unix: u64,
        proposer: DeviceId,
        facts: Vec<Vec<u8>>,
    ) -> Self {
        let ids: Vec<Hash> = facts.iter().map(|fact| fact_id(fact)).collect();
        Self {
            header: Header {
                chain,
                height,
                previous,
                at_unix,
                root: root(&ids),
                count: u32::try_from(facts.len()).unwrap_or(u32::MAX),
                proposer,
            },
            facts,
        }
    }

    /// The names of its facts, in order.
    #[must_use]
    pub fn ids(&self) -> Vec<Hash> {
        self.facts.iter().map(|fact| fact_id(fact)).collect()
    }

    /// Whether the header is that of these facts, within the bounds, none of
    /// them twice.
    ///
    /// # Errors
    ///
    /// With which of these it is not.
    pub fn check(&self) -> Result<(), Refused> {
        let bytes: usize = self.facts.iter().map(Vec::len).sum();
        if self.facts.is_empty() || self.facts.len() > MAX_FACTS || bytes > MAX_BLOCK_BYTES {
            return Err(Refused("a block outside the bounds"));
        }
        let ids = self.ids();
        if self.header.root != root(&ids) || self.header.count as usize != ids.len() {
            return Err(Refused("a header that is not of its facts"));
        }
        let distinct: std::collections::BTreeSet<_> = ids.iter().collect();
        if distinct.len() != ids.len() {
            return Err(Refused("a fact twice in one block"));
        }
        Ok(())
    }
}

/// The two votes of a round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Stage {
    /// "I would take this one."
    Prepare,
    /// "Enough of us would: I take it."
    Commit,
}

/// One seat's vote; `block` is `None` for "none in this round".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vote {
    pub chain: Hash,
    pub height: u64,
    pub round: u32,
    pub stage: Stage,
    pub block: Option<Hash>,
}

impl Vote {
    fn payload(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(78);
        out.extend_from_slice(&self.chain);
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&self.round.to_le_bytes());
        out.push(u8::from(self.stage == Stage::Commit));
        out.push(u8::from(self.block.is_some()));
        out.extend_from_slice(&self.block.unwrap_or_default());
        out
    }

    #[must_use]
    pub fn sign(&self, keys: &DeviceKeys) -> Signature {
        keys.sign(VOTE_DOMAIN, &self.payload())
    }

    #[must_use]
    pub fn signed_by(&self, seat: DeviceId, signature: Signature) -> bool {
        verify(seat.as_bytes(), VOTE_DOMAIN, &self.payload(), signature).is_ok()
    }
}

/// Enough votes of one round for one block: committed, it is final.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seal {
    pub round: u32,
    pub votes: Vec<(DeviceId, Signature)>,
}

impl Seal {
    /// Whether enough of `seats` agreed on `header`.
    ///
    /// # Errors
    ///
    /// When they did not, or a vote is not a seat's own.
    pub fn check(&self, seats: &Seats, header: &Header) -> Result<(), Refused> {
        self.check_at(Stage::Commit, seats, header)
    }

    /// [`Self::check`], for the votes of either stage.
    pub(crate) fn check_at(
        &self,
        stage: Stage,
        seats: &Seats,
        header: &Header,
    ) -> Result<(), Refused> {
        let vote = Vote {
            chain: header.chain,
            height: header.height,
            round: self.round,
            stage,
            block: Some(header.id()),
        };
        let voters: std::collections::BTreeSet<_> = self.votes.iter().map(|(by, _)| *by).collect();
        if voters.len() != self.votes.len() || voters.len() < seats.quorum() {
            return Err(Refused("too few coordinators sealed this block"));
        }
        if self
            .votes
            .iter()
            .any(|(by, signature)| !seats.holds(*by) || !vote.signed_by(*by, *signature))
        {
            return Err(Refused("a seal nobody seated made"));
        }
        Ok(())
    }
}

/// That one fact is in one sealed block, shown without the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub header: Header,
    pub seal: Seal,
    /// Where the fact stands in the block.
    pub index: u32,
    /// What it is hashed with, from the leaves up; `None` where it is carried.
    pub path: Vec<Option<Hash>>,
}

impl Proof {
    /// That the fact at `index` of `ids` is under `header`; `None` when there
    /// is no such fact.
    #[must_use]
    pub fn of(header: Header, seal: Seal, ids: &[Hash], index: usize) -> Option<Self> {
        ids.get(index)?;
        let mut path = Vec::new();
        let (mut level, mut at) = (ids.to_vec(), index);
        while level.len() > 1 {
            path.push(level.get(at ^ 1).copied());
            level = above(&level);
            at /= 2;
        }
        Some(Self {
            header,
            seal,
            index: u32::try_from(index).ok()?,
            path,
        })
    }

    /// Whether `seats` sealed a block of `chain` holding `fact`.
    ///
    /// # Errors
    ///
    /// When they did not.
    pub fn check(&self, seats: &Seats, chain: Hash, fact: Hash) -> Result<(), Refused> {
        if self.header.chain != chain {
            return Err(Refused("a block of another chain"));
        }
        self.seal.check(seats, &self.header)?;
        let (mut hash, mut at, mut wide) = (fact, self.index, self.header.count);
        if at >= wide {
            return Err(Refused("a place past the end of the block"));
        }
        for beside in &self.path {
            // An odd last one is carried up, and only that one.
            let carried = at.is_multiple_of(2) && at + 1 == wide;
            hash = match beside {
                None if carried => hash,
                Some(right) if at.is_multiple_of(2) && !carried => pair(&hash, right),
                Some(left) if !at.is_multiple_of(2) => pair(left, &hash),
                _ => return Err(Refused("a path that is not one")),
            };
            at /= 2;
            wide = wide.div_ceil(2);
        }
        if wide != 1 || hash != self.header.root {
            return Err(Refused("the fact is not in this block"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seats::{Seat, Trust};
    use itsanas_crypto::SecretBytes;

    fn keys(n: u8) -> DeviceKeys {
        DeviceKeys::from_seed(&SecretBytes::new([n; 32]))
    }

    fn seats(count: u8) -> Seats {
        let seat = |n| Seat {
            device: keys(n).device_id(),
            address: "c.example:1".to_owned(),
        };
        Seats::new((1..=count).map(seat).collect(), Trust::OneOperator).unwrap()
    }

    fn block(facts: usize) -> Block {
        let facts = (0..facts)
            .map(|n| n.to_le_bytes().to_vec())
            .collect::<Vec<_>>();
        Block::after([7; 32], (1, [7; 32]), 10, keys(1).device_id(), facts)
    }

    fn sealed(block: &Block, by: impl Iterator<Item = u8>) -> Seal {
        let vote = Vote {
            chain: [7; 32],
            height: 1,
            round: 0,
            stage: Stage::Commit,
            block: Some(block.header.id()),
        };
        Seal {
            round: 0,
            votes: by
                .map(|n| (keys(n).device_id(), vote.sign(&keys(n))))
                .collect(),
        }
    }

    /// Sabotage: count the votes without looking at who made them.
    #[test]
    fn red_team_a_seal_is_the_votes_of_enough_seats_and_no_other() {
        let (seats, block) = (seats(3), block(2));
        let check = |seal: &Seal| seal.check(&seats, &block.header).is_ok();
        assert!(check(&sealed(&block, 1..=2)));
        assert!(!check(&sealed(&block, 1..=1)), "one of three decided");
        assert!(
            !check(&sealed(&block, [1, 1].into_iter())),
            "one voted twice"
        );
        assert!(
            !check(&sealed(&block, [1, 9].into_iter())),
            "a stranger voted"
        );
        let mut moved = sealed(&block, 1..=2);
        moved.votes[0].0 = keys(3).device_id();
        assert!(!check(&moved), "a vote under another seat's name");
        moved = sealed(&block, 1..=2);
        moved.round = 1;
        assert!(!check(&moved), "votes of another round");
    }

    /// Sabotage: check the path and not the place it is for.
    #[test]
    fn red_team_a_fact_is_shown_in_a_block_only_where_it_is() {
        let seats = seats(1);
        for facts in 1..=9 {
            let block = block(facts);
            let ids = block.ids();
            let seal = sealed(&block, 1..=1);
            for index in 0..facts {
                let proof =
                    Proof::of(block.header.clone(), seal.clone(), &ids, index).expect("a proof");
                assert_eq!(proof.check(&seats, [7; 32], ids[index]), Ok(()));
                assert!(proof.check(&seats, [8; 32], ids[index]).is_err());
                assert!(proof.check(&seats, [7; 32], [1; 32]).is_err());
                let mut elsewhere = proof.clone();
                elsewhere.index = (elsewhere.index + 1) % u32::try_from(facts).unwrap();
                assert!(facts == 1 || elsewhere.check(&seats, [7; 32], ids[index]).is_err());
                // The same path, at a place the block does not have.
                let mut past = proof.clone();
                past.index += 1 << past.path.len();
                assert!(past.check(&seats, [7; 32], ids[index]).is_err());
                let mut inner = proof;
                if !inner.path.is_empty() {
                    inner.path.remove(0);
                    assert!(inner.check(&seats, [7; 32], ids[index]).is_err());
                }
            }
            assert!(Proof::of(block.header, seal, &ids, facts).is_none());
        }
    }

    #[test]
    fn a_block_holds_each_fact_once_and_its_header_is_its_own() {
        assert_eq!(block(3).check(), Ok(()));
        assert!(block(0).check().is_err(), "a block that says nothing");
        assert!(block(MAX_FACTS + 1).check().is_err());
        let mut other = block(3);
        other.facts[1] = vec![9];
        assert!(other.check().is_err());
        let twice = vec![vec![1], vec![1]];
        let twice = Block::after([7; 32], (1, [7; 32]), 10, keys(1).device_id(), twice);
        assert!(twice.check().is_err());
    }
}
