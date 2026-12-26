//! What a machine holds for an account, said so that a piece picked at random
//! proves it.
//!
//! The chunks one account keeps on one machine are laid end to end in the
//! order of their addresses. A tree over them carries, beside each hash, how
//! many bytes are under it and between which addresses ([`Span`]). Its root is
//! signed by both: the machine says it holds that ([`Held`]), the account that
//! it asked for it ([`Agreed`]). Then whoever knows the root picks a byte, and
//! the machine answers with the 4 KiB piece around it and the way up
//! ([`Proof`]): nobody else needs the chunks, or learns which are real.
//!
//! An address is in one place of a tree at most, since the addresses on the
//! two sides of each node do not overlap: a chunk held once cannot be counted
//! twice.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::identity::{DeviceKeys, Signature, UserKeys, verify};
use crate::ids::{ChunkId, DeviceId, UserId};

/// Bytes shown to prove a chunk, at most.
pub const PIECE: usize = 4096;

/// Longest way up a proof may take: more than any tree has.
const MAX_STEPS: usize = 64;

/// Longest [`Agreed::note`].
pub const MAX_NOTE: usize = 256;

const HELD_DOMAIN: &str = "itsanas v1 held by a machine";
const AGREED_DOMAIN: &str = "itsanas v1 held as its account asked";

type Name = [u8; 32];

/// A part of what is held: a piece, a chunk, or many.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub hash: [u8; 32],
    pub bytes: u64,
    first: Name,
    last: Name,
}

impl Span {
    fn leaf(kind: &str, name: Name, bytes: u64, content: &[u8]) -> Self {
        let mut hasher = blake3::Hasher::new_derive_key(kind);
        hasher.update(&name);
        hasher.update(&bytes.to_le_bytes());
        hasher.update(content);
        Self {
            hash: *hasher.finalize().as_bytes(),
            bytes,
            first: name,
            last: name,
        }
    }

    fn piece(index: u64, bytes: &[u8]) -> Self {
        let mut name = [0; 32];
        name[24..].copy_from_slice(&index.to_be_bytes());
        Self::leaf("itsanas v1 held piece", name, bytes.len() as u64, bytes)
    }

    /// The chunk at `address`, of `bytes` bytes whose pieces make `pieces`.
    #[must_use]
    pub fn chunk(address: &ChunkId, bytes: u64, pieces: &[u8; 32]) -> Self {
        Self::leaf("itsanas v1 held chunk", address.to_bytes(), bytes, pieces)
    }

    /// The names it begins and ends with.
    #[must_use]
    pub fn ends(&self) -> [[u8; 32]; 2] {
        [self.first, self.last]
    }

    /// Two that follow each other; `None` when they do not.
    fn join(self, right: Self) -> Option<Self> {
        if self.last >= right.first {
            return None;
        }
        let bytes = self.bytes.checked_add(right.bytes)?;
        let mut hasher = blake3::Hasher::new_derive_key("itsanas v1 held node");
        for side in [&self, &right] {
            hasher.update(&side.hash);
            hasher.update(&side.bytes.to_le_bytes());
            hasher.update(&side.first);
            hasher.update(&side.last);
        }
        Some(Self {
            hash: *hasher.finalize().as_bytes(),
            bytes,
            first: self.first,
            last: right.last,
        })
    }
}

/// One step up a tree: what is beside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    beside: Span,
    /// Whether what is beside comes before.
    before: bool,
}

/// How many bytes one [`Tree`] looks for.
pub const SOUGHT_AT_ONCE: usize = 64;

/// A tree being made of parts given in order, none of them kept, and the way
/// up from the parts that hold some bytes.
#[derive(Debug, Default)]
pub struct Tree {
    /// Whole subtrees, each lower than the one before: its height, and which
    /// of the bytes looked for are in it, a bit each.
    stack: Vec<(u32, Span, u64)>,
    /// Each byte looked for, and the way up from it.
    sought: Vec<(u64, Vec<Step>)>,
    bytes: u64,
    broken: bool,
}

impl Tree {
    /// One that remembers the way up from the bytes at `offsets`, the first
    /// [`SOUGHT_AT_ONCE`] of them.
    #[must_use]
    pub fn seeking(offsets: &[u64]) -> Self {
        let offsets = offsets.iter().take(SOUGHT_AT_ONCE);
        Self {
            sought: offsets.map(|offset| (*offset, Vec::new())).collect(),
            ..Self::default()
        }
    }

    /// Add the next part. Which of the bytes looked for it holds, by their
    /// place among the offsets, and where in it each is.
    pub fn push(&mut self, part: Span) -> Vec<(usize, u64)> {
        let begins = self.bytes;
        self.bytes = begins.saturating_add(part.bytes);
        let mut inside = Vec::new();
        for (which, (offset, _)) in self.sought.iter().enumerate() {
            if let Some(at) = offset.checked_sub(begins).filter(|at| *at < part.bytes) {
                inside.push((which, at));
            }
        }
        let here = inside.iter().fold(0, |here, (which, _)| here | 1 << which);
        self.stack.push((0, part, here));
        while let [.., left, right] = self.stack.as_slice()
            && left.0 == right.0
        {
            self.join_last();
        }
        inside
    }

    fn join_last(&mut self) {
        let (Some(right), Some(left)) = (self.stack.pop(), self.stack.pop()) else {
            return;
        };
        if left.2 | right.2 != 0 {
            for (which, (_, way)) in self.sought.iter_mut().enumerate() {
                if left.2 >> which & 1 == 1 {
                    way.push(Step {
                        beside: right.1,
                        before: false,
                    });
                } else if right.2 >> which & 1 == 1 {
                    way.push(Step {
                        beside: left.1,
                        before: true,
                    });
                }
            }
        }
        // Parts out of order make no tree.
        let joined = left.1.join(right.1).unwrap_or_else(|| {
            self.broken = true;
            left.1
        });
        self.stack.push((left.0 + 1, joined, left.2 | right.2));
    }

    /// The whole, and the way up to it from each byte looked for; `None` of
    /// nothing, or of parts that did not come in order.
    #[must_use]
    pub fn finish(mut self) -> Option<(Span, Vec<Vec<Step>>)> {
        while self.stack.len() > 1 {
            self.join_last();
        }
        let (_, whole, _) = self.stack.pop().filter(|_| !self.broken)?;
        Some((whole, self.sought.into_iter().map(|(_, way)| way).collect()))
    }
}

/// What the pieces of `chunk` make: what is kept of it to answer for it
/// without reading it again.
#[must_use]
pub fn pieces_of(chunk: &[u8]) -> [u8; 32] {
    let mut tree = Tree::default();
    for (index, piece) in (0..).zip(chunk.chunks(PIECE)) {
        tree.push(Span::piece(index, piece));
    }
    tree.finish().map_or([0; 32], |(whole, _)| whole.hash)
}

/// The piece around one byte of what is held, and the way up to the root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub address: ChunkId,
    /// Where the piece begins in its chunk.
    pub at: u64,
    pub piece: Vec<u8>,
    within: Vec<Step>,
    among: Vec<Step>,
}

/// Up `way` from `part`: the whole, and how many bytes come before `part`.
fn climb(part: Span, way: &[Step]) -> Option<(Span, u64)> {
    if way.len() > MAX_STEPS {
        return None;
    }
    way.iter().try_fold((part, 0u64), |(part, before), step| {
        if step.before {
            let before = before.checked_add(step.beside.bytes)?;
            Some((step.beside.join(part)?, before))
        } else {
            Some((part.join(step.beside)?, before))
        }
    })
}

impl Proof {
    /// Prove the byte at `inside` of `chunk`, which is at `address` and has
    /// `among` as its way up.
    #[must_use]
    pub fn new(address: ChunkId, chunk: &[u8], inside: u64, among: Vec<Step>) -> Option<Self> {
        let mut tree = Tree::seeking(&[inside]);
        let mut found = None;
        for (index, piece) in (0u64..).zip(chunk.chunks(PIECE)) {
            if !tree.push(Span::piece(index, piece)).is_empty() {
                found = Some((index * PIECE as u64, piece.to_vec()));
            }
        }
        let (at, piece) = found?;
        Some(Self {
            address,
            at,
            piece,
            within: tree.finish()?.1.pop()?,
            among,
        })
    }

    /// Whether `chunk` is the one it is a piece of.
    #[must_use]
    pub fn is_of(&self, chunk: &[u8]) -> bool {
        Self::new(self.address, chunk, self.at, self.among.clone()).as_ref() == Some(self)
    }

    /// Whether it proves the byte at `offset` of what `held` says.
    #[must_use]
    pub fn proves(&self, held: &Held, offset: u64) -> bool {
        self.lands(held, offset).unwrap_or(false)
    }

    fn lands(&self, held: &Held, offset: u64) -> Option<bool> {
        if self.piece.is_empty() || self.piece.len() > PIECE {
            return None;
        }
        let index = self.at / PIECE as u64;
        let (chunk, before) = climb(Span::piece(index, &self.piece), &self.within)?;
        let leaf = Span::chunk(&self.address, chunk.bytes, &chunk.hash);
        let (whole, begins) = climb(leaf, &self.among)?;
        let begins = begins.checked_add(before)?;
        let there = offset.checked_sub(begins)? < self.piece.len() as u64;
        Some(there && before == self.at && whole.hash == held.root && whole.bytes == held.bytes)
    }
}

/// What a machine says it holds for an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub owner: UserId,
    pub device: DeviceId,
    /// One more each time it is another.
    pub epoch: u32,
    pub root: [u8; 32],
    pub bytes: u64,
    /// When the machine began to count them, by its clock: the same until it
    /// forgets the account and counts from one again.
    pub begun_unix: u64,
}

impl Held {
    fn payload(&self) -> Vec<u8> {
        [
            self.owner.as_bytes().as_slice(),
            self.device.as_bytes(),
            &self.epoch.to_le_bytes(),
            &self.root,
            &self.bytes.to_le_bytes(),
            &self.begun_unix.to_le_bytes(),
        ]
        .concat()
    }

    /// Whether it was said after `other`, of the same two.
    #[must_use]
    pub fn follows(&self, other: &Self) -> bool {
        (self.begun_unix, self.epoch) > (other.begun_unix, other.epoch)
    }

    /// The machine's word for it.
    #[must_use]
    pub fn sign(self, keys: &DeviceKeys) -> SaidHeld {
        SaidHeld {
            held: self,
            machine: keys.sign(HELD_DOMAIN, &self.payload()),
        }
    }
}

/// The same, signed by the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidHeld {
    pub held: Held,
    machine: Signature,
}

impl SaidHeld {
    /// # Errors
    ///
    /// When the machine it names did not sign it.
    pub fn verify(&self) -> Result<()> {
        let machine = self.held.device.as_bytes();
        verify(machine, HELD_DOMAIN, &self.held.payload(), self.machine)
    }

    /// The account's word that this is what it asked for. `note` is for the
    /// account's other machines, and says nothing to anybody else.
    #[must_use]
    pub fn agree(self, keys: &UserKeys, note: Vec<u8>) -> Agreed {
        let payload = [self.held.payload().as_slice(), &note].concat();
        Agreed {
            said: self,
            note,
            account: keys.sign(AGREED_DOMAIN, &payload),
        }
    }
}

/// What a machine holds for an account, as both say.
///
/// Neither can be made to look at fault by the other: the machine signed only
/// what it holds, and lets go of nothing of it before the account agreed to
/// less.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    pub said: SaidHeld,
    pub note: Vec<u8>,
    account: Signature,
}

impl Agreed {
    #[must_use]
    pub const fn held(&self) -> &Held {
        &self.said.held
    }

    /// # Errors
    ///
    /// When one of the two did not sign it.
    pub fn verify(&self) -> Result<()> {
        if self.note.len() > MAX_NOTE {
            return Err(crate::CryptoError::Malformed("too long a note"));
        }
        self.said.verify()?;
        let held = self.held();
        let payload = [held.payload().as_slice(), &self.note].concat();
        verify(held.owner.as_bytes(), AGREED_DOMAIN, &payload, self.account)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MasterSecret, SecretBytes};

    /// Chunks of `sizes` bytes, in the order of their addresses.
    fn chunks(sizes: &[usize]) -> Vec<(ChunkId, Vec<u8>)> {
        let make = |(n, size): (u8, &usize)| {
            let bytes = (0..=250)
                .cycle()
                .take(*size)
                .map(|byte: u8| byte ^ n)
                .collect();
            (ChunkId::from_bytes([n; 32]), bytes)
        };
        (1..).zip(sizes).map(make).collect()
    }

    fn root(chunks: &[(ChunkId, Vec<u8>)]) -> Held {
        let (whole, _) = way(chunks, 0).unwrap();
        Held {
            owner: UserId::from_bytes([1; 32]),
            device: DeviceId::from_bytes([2; 32]),
            epoch: 1,
            root: whole.hash,
            bytes: whole.bytes,
            begun_unix: 1_800_000_000,
        }
    }

    /// The tree of `chunks`, and the proof of `offset`.
    fn way(chunks: &[(ChunkId, Vec<u8>)], offset: u64) -> Option<(Span, Option<Proof>)> {
        let mut tree = Tree::seeking(&[offset]);
        let mut hit = None;
        for (address, bytes) in chunks {
            let span = Span::chunk(address, bytes.len() as u64, &pieces_of(bytes));
            if let [(_, inside)] = tree.push(span)[..] {
                hit = Some((address, bytes, inside));
            }
        }
        let (whole, mut among) = tree.finish()?;
        let among = among.pop()?;
        let proof =
            hit.and_then(|(address, bytes, inside)| Proof::new(*address, bytes, inside, among));
        Some((whole, proof))
    }

    #[test]
    fn any_byte_of_what_is_held_can_be_proven_and_shows_what_it_is() {
        for sizes in [
            &[1usize][..],
            &[4096],
            &[4097, 1],
            &[10_000, 3, 4096, 70_000, 12_288],
        ] {
            let chunks = chunks(sizes);
            let held = root(&chunks);
            let all: Vec<u8> = chunks.iter().flat_map(|(_, bytes)| bytes.clone()).collect();
            assert_eq!(held.bytes, all.len() as u64);
            for offset in (0..held.bytes).step_by(997).chain([held.bytes - 1]) {
                let proof = way(&chunks, offset).unwrap().1.unwrap();
                assert!(proof.proves(&held, offset), "{sizes:?} at {offset}");
                assert!(!proof.proves(&held, offset + PIECE as u64));
                let (_, bytes) = chunks.iter().find(|(a, _)| *a == proof.address).unwrap();
                let at = usize::try_from(proof.at).unwrap();
                assert_eq!(bytes[at..at + proof.piece.len()], proof.piece);
            }
        }
    }

    /// THE ATTACK: answer with something else than the byte asked for, or
    /// another chunk under the same address. Sabotage: do not look where the
    /// piece begins.
    #[test]
    fn red_team_a_proof_of_another_byte_or_of_changed_bytes_proves_nothing() {
        let chunks = chunks(&[10_000, 20_000, 9_000]);
        let held = root(&chunks);
        let good = way(&chunks, 15_000).unwrap().1.unwrap();
        assert!(good.proves(&held, 15_000));
        let mut changed = good.clone();
        changed.piece[7] ^= 1;
        assert!(!changed.proves(&held, 15_000));
        let mut elsewhere = good.clone();
        elsewhere.address = ChunkId::from_bytes([9; 32]);
        assert!(!elsewhere.proves(&held, 15_000));
        let mut moved = good.clone();
        moved.at += PIECE as u64;
        assert!(!moved.proves(&held, 15_000));
        let mut short = good;
        short.piece.truncate(100);
        assert!(!short.proves(&held, 15_000));
    }

    /// THE ATTACK: hold one chunk and count it a hundred times, or say a
    /// subtree is larger than it is. Sabotages: join sides whose addresses
    /// overlap; leave the bytes out of a node.
    #[test]
    fn red_team_a_chunk_counts_once_and_no_sum_can_be_made_up() {
        let one = (ChunkId::from_bytes([5; 32]), vec![7u8; 5_000]);
        let many = vec![one.clone(); 4];
        assert!(
            way(&many, 9_000).is_none(),
            "a tree of one chunk four times"
        );
        // By hand, as a machine that lies would: the verifier refuses it.
        let span = Span::chunk(&one.0, 5_000, &pieces_of(&one.1));
        let step = Step {
            beside: span,
            before: true,
        };
        assert!(climb(span, &[step]).is_none());

        let two = chunks(&[5_000, 5_000]);
        let mut held = root(&two);
        let mut proof = way(&two, 100).unwrap().1.unwrap();
        proof.among[0].beside.bytes = 1 << 40;
        held.bytes = 5_000 + (1 << 40);
        assert!(!proof.proves(&held, 100));
    }

    /// Sabotage: take the machine's word without its signature.
    #[test]
    fn red_team_what_is_held_is_said_by_both_or_by_nobody() {
        let user = UserKeys::derive(&MasterSecret::from_bytes([3; 32]));
        let machine = DeviceKeys::from_seed(&SecretBytes::new([4; 32]));
        let stranger = DeviceKeys::from_seed(&SecretBytes::new([5; 32]));
        let held = Held {
            owner: user.user_id(),
            device: machine.device_id(),
            ..root(&chunks(&[5_000]))
        };
        let good = held.sign(&machine).agree(&user, vec![1, 2]);
        good.verify().unwrap();
        assert!(held.sign(&stranger).agree(&user, vec![]).verify().is_err());
        let other = UserKeys::derive(&MasterSecret::from_bytes([6; 32]));
        assert!(held.sign(&machine).agree(&other, vec![]).verify().is_err());
        let mut noted = good.clone();
        noted.note = vec![1, 3];
        assert!(noted.verify().is_err());
        let mut more = good;
        more.said.held.bytes += 1;
        assert!(more.verify().is_err());
        let long = held.sign(&machine).agree(&user, vec![0; MAX_NOTE + 1]);
        assert!(long.verify().is_err());
    }
}
