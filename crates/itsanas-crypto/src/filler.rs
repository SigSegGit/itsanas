//! What keeps rented room full until the account's own chunks take it: bytes
//! that look like sealed chunks to whoever holds them, and that any machine of
//! the account makes again from a number.
//!
//! So a host sees all the room it let in use, and is tested on all of it; it
//! can neither let the unused part to somebody else nor tell how large it is.
//!
//! What goes first when room is needed is drawn at random over all of it
//! ([`Filler::rank`]): were the oldest to go first, a chunk left behind by
//! younger ones would be known for a real one.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::ids::{ChunkId, DeviceId, UserId};
use crate::seal::{self, SEAL_VERSION, SealContext};
use crate::{SymmetricKey, kdf};

/// Shortest and longest, as chunks are cut.
const SHORTEST: u64 = 16 << 10;
const LONGEST: u64 = 256 << 10;

/// Above the shortest, on average.
const AVERAGE_ABOVE: u64 = 48 << 10;

/// One in so many stands for a small file, shorter than any piece of a large
/// one.
const ONE_SMALL_IN: u8 = 16;

/// Past this rank, one index in sixteen is still of use.
const SPARSE: u64 = u64::MAX - u64::MAX / 16;

/// What fills the room of one machine.
#[derive(Debug)]
pub struct Filler {
    key: SymmetricKey,
    owner: UserId,
    machine: DeviceId,
}

/// Which of a [`Filler`]'s chunks a machine holds: those numbered `from` to
/// `to`, without those whose rank is under `above`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub from: u64,
    pub to: u64,
    pub above: u64,
    /// What they weigh together.
    pub bytes: u64,
}

/// One chunk of it, not made yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blank {
    pub index: u64,
    /// The lowest goes first.
    pub rank: u64,
    pub bytes: u64,
}

/// `bits` as a length: an exponential law, as a cutter that stops at each byte
/// with the same chance makes.
fn above_shortest(bits: u64) -> u64 {
    // -ln(u), in 1/65536: the leading zeros are the whole part in base two,
    // what follows them the rest, taken as a straight line.
    let zeros = u64::from(bits.leading_zeros().min(62));
    let rest = (bits << zeros << 1) >> 48;
    let twos = (zeros << 16) + (65_535 - rest);
    let logarithm = twos * 45_426 >> 16;
    logarithm * AVERAGE_ABOVE >> 16
}

impl Filler {
    pub(crate) fn new(root: &SymmetricKey, owner: UserId, machine: DeviceId) -> Self {
        Self {
            key: kdf::expand(root, machine.as_bytes()),
            owner,
            machine,
        }
    }

    const fn context(&self) -> SealContext<'_> {
        SealContext {
            purpose: "filler-note",
            owner: self.owner,
            address: self.machine.as_bytes(),
        }
    }

    fn drawn(&self, what: u8, index: u64) -> blake3::OutputReader {
        let mut hasher = blake3::Hasher::new_keyed(self.key.expose());
        hasher.update(&[what]);
        hasher.update(&index.to_le_bytes());
        hasher.finalize_xof()
    }

    /// The chunk numbered `index`.
    #[must_use]
    pub fn blank(&self, index: u64) -> Blank {
        let mut drawn = [0; 24];
        self.drawn(0, index).fill(&mut drawn);
        let word = |at: usize| {
            let mut word = [0; 8];
            word.copy_from_slice(&drawn[at..at + 8]);
            u64::from_le_bytes(word)
        };
        let bytes = if drawn[16] < u8::MAX / ONE_SMALL_IN {
            64 + word(8) % SHORTEST
        } else {
            (SHORTEST + above_shortest(word(8))).min(LONGEST)
        };
        Blank {
            index,
            rank: word(0),
            bytes: bytes + seal::DETERMINISTIC_OVERHEAD as u64,
        }
    }

    #[must_use]
    pub fn address(&self, index: u64) -> ChunkId {
        let mut address = [0; 32];
        self.drawn(1, index).fill(&mut address);
        ChunkId::from_bytes(address)
    }

    /// The bytes of `blank`.
    #[must_use]
    pub fn make(&self, blank: &Blank) -> Vec<u8> {
        let mut bytes = vec![0; usize::try_from(blank.bytes).unwrap_or_default()];
        self.drawn(2, blank.index).fill(&mut bytes);
        if let Some(first) = bytes.first_mut() {
            *first = SEAL_VERSION;
        }
        bytes
    }

    /// Every chunk of `window`, in order.
    pub fn held(&self, window: Window) -> impl Iterator<Item = Blank> {
        (window.from..window.to)
            .map(|index| self.blank(index))
            .filter(move |blank| blank.rank >= window.above)
    }

    /// The chunks that follow `window`, one after the other.
    pub fn next(&self, window: Window) -> impl Iterator<Item = Blank> {
        (window.to..u64::MAX)
            .map(|index| self.blank(index))
            .filter(move |blank| blank.rank >= window.above)
    }

    /// Those to let go of for `bytes` to be free, `most` of them at most, and
    /// what `window` is then.
    #[must_use]
    pub fn release(&self, window: Window, bytes: u64, most: usize) -> (Vec<Blank>, Window) {
        // The lowest ranks so far, the highest of them on top.
        let mut chosen = std::collections::BTreeMap::new();
        let mut weight = 0;
        for blank in self.held(window) {
            chosen.insert(blank.rank, blank);
            weight += blank.bytes;
            while let Some((_, last)) = chosen.last_key_value()
                && (weight - last.bytes >= bytes || chosen.len() > most)
            {
                weight -= last.bytes;
                chosen.pop_last();
            }
        }
        let mut left = window;
        if let Some((rank, _)) = chosen.last_key_value() {
            left.above = rank.saturating_add(1);
            left.bytes = window.bytes.saturating_sub(weight);
        }
        // Hardly any index would be left to use: the few that hold go too.
        if left.above > SPARSE && self.held(left).count() + chosen.len() <= most {
            chosen.extend(self.held(left).map(|blank| (blank.rank, blank)));
            left.above = u64::MAX;
        }
        // Nothing is left: the next ones need not be sought among those gone.
        if !chosen.is_empty() && self.held(left).next().is_none() {
            left = Window {
                from: window.to,
                to: window.to,
                ..Window::default()
            };
        }
        (chosen.into_values().collect(), left)
    }

    /// `window`, as a note ([`crate::held::Agreed::note`]) only the account
    /// reads: always of one length.
    ///
    /// # Errors
    ///
    /// If the system gives no randomness.
    pub fn note(&self, window: Window) -> Result<Vec<u8>> {
        let words = [window.from, window.to, window.above, window.bytes];
        let plain: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        seal::seal_random(&self.key, &self.context(), &plain)
    }

    /// What `note` says; `None` when it is not one of this machine's.
    #[must_use]
    pub fn read(&self, note: &[u8]) -> Option<Window> {
        let plain = seal::open_random(&self.key, &self.context(), note).ok()?;
        let mut words = plain
            .chunks_exact(8)
            .filter_map(|word| word.try_into().ok().map(u64::from_le_bytes));
        let window = Window {
            from: words.next()?,
            to: words.next()?,
            above: words.next()?,
            bytes: words.next()?,
        };
        (window.from <= window.to).then_some(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MasterSecret, UserKeys};

    fn filler(machine: u8) -> Filler {
        UserKeys::derive(&MasterSecret::from_bytes([1; 32]))
            .filler(&DeviceId::from_bytes([machine; 32]))
    }

    fn first(filler: &Filler, count: u64) -> Window {
        let mut window = Window {
            to: count,
            ..Window::default()
        };
        window.bytes = filler.held(window).map(|blank| blank.bytes).sum();
        window
    }

    /// Sabotages: the same bytes on two machines; a length no chunk has; bytes
    /// that do not begin as a sealed chunk does.
    #[test]
    fn red_team_filler_looks_like_chunks_and_like_nothing_said_before() {
        let (one, other) = (filler(1), filler(2));
        let mut seen = std::collections::BTreeSet::new();
        let (mut whole, mut small) = (0, 0);
        for index in 0..20_000 {
            let blank = one.blank(index);
            assert!(
                blank.bytes <= LONGEST + seal::DETERMINISTIC_OVERHEAD as u64,
                "{blank:?}"
            );
            assert_eq!(blank, filler(1).blank(index), "made again");
            assert!(seen.insert(one.address(index)));
            assert!(seen.insert(other.address(index)));
            small += u32::from(blank.bytes < SHORTEST);
            whole += blank.bytes;
        }
        let average = whole / 20_000;
        assert!((55 << 10..70 << 10).contains(&average), "{average}");
        assert!((800..1_600).contains(&small), "{small}");
        let blank = one.blank(7);
        let bytes = one.make(&blank);
        assert_eq!(bytes.len() as u64, blank.bytes);
        assert_eq!(bytes[0], SEAL_VERSION);
        assert_eq!(bytes, one.make(&blank));
        assert_ne!(bytes, other.make(&other.blank(7)));
    }

    /// Sabotages: let the oldest go first; let go of more than was asked for;
    /// count what is gone.
    #[test]
    fn red_team_what_goes_first_says_nothing_of_what_came_first() {
        let filler = filler(1);
        let window = first(&filler, 4_000);
        let wanted = window.bytes / 4;
        let (gone, left) = filler.release(window, wanted, usize::MAX);
        let weight: u64 = gone.iter().map(|blank| blank.bytes).sum();
        assert!((wanted..wanted + LONGEST + 100).contains(&weight));
        assert_eq!(left.bytes, window.bytes - weight);
        let held: Vec<_> = filler.held(left).collect();
        assert_eq!(held.len() + gone.len(), 4_000);
        let sum: u64 = held.iter().map(|blank| blank.bytes).sum();
        assert_eq!(sum, left.bytes);
        assert!(gone.iter().all(|blank| !held.contains(blank)));
        let old = gone.iter().filter(|blank| blank.index < 2_000).count();
        assert!((gone.len() * 2 / 5..gone.len() * 3 / 5).contains(&old));

        let (few, _) = filler.release(window, wanted, 10);
        assert_eq!(few.len(), 10);
        let (all, none) = filler.release(left, u64::MAX, usize::MAX);
        assert_eq!(all.len(), held.len());
        assert_eq!(
            (none.from, none.to, none.bytes, none.above),
            (4_000, 4_000, 0, 0)
        );
        assert_eq!(filler.next(none).next().unwrap().index, 4_000);
        let (rest, begins) = filler.release(window, window.bytes / 100 * 97, usize::MAX);
        assert_eq!(
            (rest.len(), begins),
            (4_000, none),
            "too few left to go on from"
        );
        let (nothing, same) = filler.release(none, 5, 5);
        assert_eq!((nothing.len(), same), (0, none));
    }

    /// Sabotage: write the figures for the host to read.
    #[test]
    fn red_team_only_the_account_reads_how_much_of_it_is_filler() {
        let (one, other) = (filler(1), filler(2));
        let window = first(&one, 50);
        let note = one.note(window).unwrap();
        assert!(note.len() <= crate::held::MAX_NOTE);
        assert_eq!(note.len(), one.note(Window::default()).unwrap().len());
        assert_ne!(note, one.note(window).unwrap());
        assert_eq!(one.read(&note), Some(window));
        assert_eq!(other.read(&note), None);
        assert_eq!(one.read(&[]), None);
    }
}
