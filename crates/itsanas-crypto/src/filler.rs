//! What keeps rented room full until the account's own chunks take it: bytes
//! that look like sealed chunks to whoever holds them, and that any machine of
//! the account makes again from a number.
//!
//! So a host sees all the room it let in use, and is tested on all of it; it
//! can neither let the unused part to somebody else nor tell how large it is.
//!
//! What goes first when room is needed is drawn at random over all of it
//! (its rank): were the oldest to go first, a chunk left behind by
//! younger ones would be known for a real one.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::ids::{ChunkId, DeviceId, UserId};
use crate::seal::{self, SEAL_VERSION, SealContext};
use crate::{SymmetricKey, kdf};

/// The lengths a chunk may have, in [`UNIT`]s, are told by so many of them.
const MARKS: usize = 33;
const UNIT: u64 = 4;

/// Fewer chunks than that say nothing of how long the account's are.
const TOLD_BY: usize = 64;

/// How long chunks are: `MARKS` lengths, of which as many chunks are between
/// one and the next. It is taken from the account's own, or the lengths on a
/// disk would tell its chunks from these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shape(#[serde(with = "marks")] [u16; MARKS]);

/// As large files are cut.
impl Default for Shape {
    fn default() -> Self {
        Self([
            4_106, 6_155, 8_180, 10_406, 12_916, 15_416, 16_469, 16_634, 16_803, 16_977, 17_166,
            17_354, 17_549, 17_775, 17_988, 18_235, 18_489, 18_732, 19_025, 19_341, 19_708, 20_071,
            20_430, 20_863, 21_356, 21_898, 22_540, 23_357, 24_281, 25_448, 27_104, 29_789, 51_827,
        ])
    }
}

mod marks {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S: Serializer>(
        marks: &[u16; super::MARKS],
        to: S,
    ) -> Result<S::Ok, S::Error> {
        marks.as_slice().serialize(to)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<[u16; super::MARKS], D::Error> {
        let marks = Vec::<u16>::deserialize(from)?;
        marks.try_into().map_err(|marks: Vec<u16>| {
            serde::de::Error::invalid_length(marks.len(), &"as many lengths as there are marks")
        })
    }
}

impl Shape {
    /// That of sealed chunks of `lengths` bytes; as large files are cut, when
    /// they are too few.
    #[must_use]
    pub fn of(mut lengths: Vec<u64>) -> Self {
        if lengths.len() < TOLD_BY {
            return Self::default();
        }
        lengths.sort_unstable();
        let last = lengths.len() - 1;
        let mark = |at: usize| {
            let long = lengths[at * last / (MARKS - 1)];
            let long = long.saturating_sub(seal::DETERMINISTIC_OVERHEAD as u64 + 1) / UNIT;
            u16::try_from(long).unwrap_or(u16::MAX)
        };
        Self(std::array::from_fn(mark))
    }

    /// One of its lengths, picked by `bits`.
    fn length(&self, bits: u64) -> u64 {
        let steps = (MARKS - 1) as u64;
        let along = (bits >> 32) * steps;
        let at = usize::try_from(along >> 32).unwrap_or_default();
        let [low, high] = [self.0[at], self.0[at + 1]].map(|mark| (u64::from(mark) + 1) * UNIT);
        low + ((high.saturating_sub(low) * (along & u64::from(u32::MAX))) >> 32)
    }
}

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
    pub shape: Shape,
}

/// One chunk of it, not made yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blank {
    pub index: u64,
    /// The lowest goes first.
    pub rank: u64,
    pub bytes: u64,
}

impl From<u64> for Window {
    /// Nothing yet, and what comes is numbered from `first` on.
    fn from(first: u64) -> Self {
        Self {
            from: first,
            to: first,
            ..Self::default()
        }
    }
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

    /// The chunk numbered `index`, of one of the lengths of `shape`.
    #[must_use]
    pub fn blank(&self, index: u64, shape: &Shape) -> Blank {
        let mut drawn = [0; 16];
        self.drawn(0, index).fill(&mut drawn);
        let (words, _) = drawn.as_chunks::<8>();
        Blank {
            index,
            rank: u64::from_le_bytes(words[0]),
            bytes: shape.length(u64::from_le_bytes(words[1])) + seal::DETERMINISTIC_OVERHEAD as u64,
        }
    }

    /// The number, hidden under a tag it makes itself: whoever has the key
    /// reads it back, to anybody else the whole is as random as any address.
    #[must_use]
    pub fn address(&self, index: u64) -> ChunkId {
        let mut address = [0; 32];
        let (tag, hidden) = address.split_at_mut(24);
        self.drawn(1, index).fill(tag);
        hidden.copy_from_slice(&(index ^ self.hides(tag)).to_le_bytes());
        ChunkId::from_bytes(address)
    }

    fn hides(&self, tag: &[u8]) -> u64 {
        let mut hasher = blake3::Hasher::new_keyed(self.key.expose());
        hasher.update(&[3]);
        hasher.update(tag);
        let mut word = [0; 8];
        hasher.finalize_xof().fill(&mut word);
        u64::from_le_bytes(word)
    }

    /// Which of these is at `address`; `None` when none is.
    #[must_use]
    pub fn number(&self, address: &ChunkId) -> Option<u64> {
        let (tag, hidden) = address.as_bytes().split_at(24);
        let index = u64::from_le_bytes(hidden.try_into().ok()?) ^ self.hides(tag);
        (self.address(index) == *address).then_some(index)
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
            .map(move |index| self.blank(index, &window.shape))
            .filter(move |blank| blank.rank >= window.above)
    }

    /// The chunks that follow `window`, one after the other.
    pub fn next(&self, window: Window) -> impl Iterator<Item = Blank> {
        (window.to..u64::MAX)
            .map(move |index| self.blank(index, &window.shape))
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
                shape: window.shape,
                ..Window::from(window.to)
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
        let marks = window.shape.0.iter().flat_map(|mark| mark.to_le_bytes());
        let plain: Vec<u8> = words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .chain(marks)
            .collect();
        seal::seal_random(&self.key, &self.context(), &plain)
    }

    /// What `note` says; `None` when it is not one of this machine's.
    #[must_use]
    pub fn read(&self, note: &[u8]) -> Option<Window> {
        let plain = seal::open_random(&self.key, &self.context(), note).ok()?;
        let (words, marks) = plain.split_at_checked(4 * 8)?;
        let mut words = words
            .as_chunks::<8>()
            .0
            .iter()
            .map(|word| u64::from_le_bytes(*word));
        let marks = marks
            .as_chunks::<2>()
            .0
            .iter()
            .map(|mark| u16::from_le_bytes(*mark));
        let shape = Shape(marks.collect::<Vec<_>>().try_into().ok()?);
        let window = Window {
            from: words.next()?,
            to: words.next()?,
            above: words.next()?,
            bytes: words.next()?,
            shape,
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

    /// Sabotages: the same bytes on two machines; bytes that do not begin as a
    /// sealed chunk does; a number anybody reads in the address.
    #[test]
    fn red_team_filler_looks_like_chunks_and_like_nothing_said_before() {
        let (one, other, shape) = (filler(1), filler(2), Shape::default());
        let mut seen = std::collections::BTreeSet::new();
        for index in 0..20_000 {
            assert_eq!(
                one.blank(index, &shape),
                filler(1).blank(index, &shape),
                "made again"
            );
            let address = one.address(index);
            assert_eq!(one.number(&address), Some(index));
            assert_eq!(other.number(&address), None);
            assert_ne!(address.as_bytes()[24..], index.to_le_bytes());
            assert!(seen.insert(address));
            assert!(seen.insert(other.address(index)));
        }
        let blank = one.blank(7, &shape);
        let bytes = one.make(&blank);
        assert_eq!(bytes.len() as u64, blank.bytes);
        assert_eq!(bytes[0], SEAL_VERSION);
        assert_eq!(bytes, one.make(&blank));
        assert_ne!(bytes, other.make(&other.blank(7, &shape)));
    }

    /// THE ATTACK: the host counts how many of the chunks it holds are of each
    /// length. Sabotage: the lengths of large files for every account.
    #[test]
    fn red_team_filler_is_as_long_as_the_chunks_of_its_account() {
        let filler = filler(1);
        let sealed = |plain: u64| plain + seal::DETERMINISTIC_OVERHEAD as u64;
        // Half of them small files, a tenth all of one length.
        let real: Vec<_> = (0..1_000)
            .map(|n| match n % 10 {
                0..5 => sealed(1 + n * 37 % 9_000),
                5 => sealed(256 << 10),
                _ => sealed((64 << 10) + n * 911 % 60_000),
            })
            .collect();
        for real in [real, (0..1_000).map(|n| sealed(4 + n)).collect()] {
            let shape = Shape::of(real.clone());
            let mut made: Vec<_> = (0..20_000)
                .map(|index| filler.blank(index, &shape).bytes)
                .collect();
            made.sort_unstable();
            for limit in &real {
                let real = real.iter().filter(|long| *long <= limit).count() * 20;
                let made = made.partition_point(|long| long <= limit);
                assert!(real.abs_diff(made) < 900, "{limit}: {real}, {made}");
            }
        }
        assert_eq!(Shape::of(vec![5; TOLD_BY - 1]), Shape::default());
        assert!(Shape::of(vec![0; TOLD_BY]).length(u64::MAX) > 0);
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
        assert!((wanted..wanted + (256 << 10)).contains(&weight));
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
