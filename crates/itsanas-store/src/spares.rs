//! Copies beyond those anybody counts on, in room promised and not used yet.
//!
//! They are kept apart from the vault, where nothing that counts copies, room
//! or what is owed ever looks, and they go first: whole generations at once,
//! the oldest first, without a word to anybody. One that is still there the day
//! the others are not is luck, and is said to nobody to be more.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use itsanas_crypto::{ChunkId, UserId};

use crate::blob::BlobStore;
use crate::error::{Result, StoreError};

/// The directory of the vault they are in, and the file there that says how
/// many bytes they take.
const DIR: &str = "spares";
const BYTES: &str = "bytes";

const DAY: u64 = 86_400;

/// After so long a generation goes, whatever room there is: what it holds may
/// have been deleted since, and nobody tells.
const KEPT_FOR: u64 = 180 * DAY;

/// A generation takes no more after that.
const GROWS_FOR: u64 = 30 * DAY;

/// The least a generation is, into how many the room is cut, and of how many
/// accounts some are kept: each has files of its own open in each.
const LEAST: u64 = 1 << 30;
const GENERATIONS: u64 = 16;
const ACCOUNTS: usize = 16;

/// How much may be taken in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// In all.
    pub room: u64,
    /// Of one account.
    pub of_one: u64,
    /// In a day, and in a day from one account: a disk wears out.
    pub a_day: u64,
    pub a_day_of_one: u64,
}

impl Bounds {
    /// Those of a machine that has `room` for them.
    #[must_use]
    pub const fn within(room: u64) -> Self {
        Self {
            room,
            of_one: 16 << 30,
            a_day: 4 << 30,
            a_day_of_one: 1 << 30,
        }
    }
}

struct Generation {
    path: PathBuf,
    since: u64,
    of: BTreeMap<UserId, (BlobStore, u64)>,
    /// What would not leave the disk when it was let go of: still counted, and
    /// tried again.
    stuck: u64,
}

impl Generation {
    fn bytes(&self) -> u64 {
        let of: u64 = self.of.values().map(|(_, bytes)| *bytes).sum();
        of + self.stuck
    }

    /// Close its files and take them off the disk; whether they are gone.
    fn drop_all(&mut self) -> bool {
        let bytes = self.bytes();
        self.of.clear();
        let gone = std::fs::remove_dir_all(&self.path).is_ok() || !self.path.exists();
        self.stuck = if gone { 0 } else { bytes };
        gone
    }
}

#[derive(Default)]
struct Kept {
    /// Where they are, while a vault is there to keep them in.
    root: Option<PathBuf>,
    /// The oldest first.
    generations: Vec<Generation>,
    /// The day, and what came in on it.
    today: (u64, BTreeMap<UserId, u64>),
}

/// The spare copies on this machine: none before [`Self::keep_in`].
#[derive(Default)]
pub struct Spares {
    kept: Mutex<Kept>,
}

/// Take those in `vault` off the disk, closed: a vault that moves leaves them.
pub fn discard(vault: &Path) {
    let _ = std::fs::remove_dir_all(vault.join(DIR));
}

impl std::fmt::Debug for Spares {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Spares").finish_non_exhaustive()
    }
}

/// What the spare copies in `vault` take of its disk, read without opening
/// them: free to whatever needs the room.
#[must_use]
pub fn bytes_in(vault: &Path) -> u64 {
    let said = std::fs::read_to_string(vault.join(DIR).join(BYTES));
    said.ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0)
}

fn on_disk(dir: &Path) -> u64 {
    let (mut sum, mut stack) = (0, vec![dir.to_owned()]);
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => stack.push(entry.path()),
                Ok(meta) => sum += meta.len(),
                Err(_) => {}
            }
        }
    }
    sum
}

fn say(kept: &Kept) {
    if let Some(root) = kept.root.as_ref().filter(|root| root.is_dir()) {
        let bytes: u64 = kept.generations.iter().map(Generation::bytes).sum();
        // Not said, the room looks taken until the next change.
        let _ = std::fs::write(root.join(BYTES), bytes.to_string());
    }
}

impl Spares {
    /// Those of `vault`.
    #[must_use]
    pub fn open(vault: &Path) -> Self {
        let spares = Self::default();
        spares.keep_in(Some(vault));
        spares
    }

    /// From now on those of `vault`; none while there is no vault, whose files
    /// are closed then. What cannot be read of them is taken off the disk:
    /// nobody counts on it.
    pub fn keep_in(&self, vault: Option<&Path>) {
        let mut kept = self.kept();
        *kept = Kept::default();
        let Some(root) = vault.map(|vault| vault.join(DIR)) else {
            return;
        };
        for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let path = entry.path();
            let since = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok());
            let (true, Some(since)) = (path.is_dir(), since) else {
                continue;
            };
            let mut of = BTreeMap::new();
            for entry in std::fs::read_dir(&path).into_iter().flatten().flatten() {
                let owner = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse().ok());
                match (owner, BlobStore::open(entry.path())) {
                    (Some(owner), Ok(blobs)) => {
                        let bytes = on_disk(&entry.path());
                        of.insert(owner, (blobs, bytes));
                    }
                    _ => drop(std::fs::remove_dir_all(entry.path())),
                }
            }
            kept.generations.push(Generation {
                path,
                since,
                of,
                stuck: 0,
            });
        }
        kept.generations.sort_by_key(|generation| generation.since);
        kept.root = Some(root);
        say(&kept);
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What they take of the disk.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.kept().generations.iter().map(Generation::bytes).sum()
    }

    /// Whose they are.
    #[must_use]
    pub fn owners(&self) -> Vec<UserId> {
        let kept = self.kept();
        let all = kept.generations.iter().flat_map(|it| it.of.keys().copied());
        all.collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Which of `chunks` of `owner` are not here.
    #[must_use]
    pub fn missing(&self, owner: UserId, chunks: &[ChunkId]) -> Vec<ChunkId> {
        let kept = self.kept();
        let stores: Vec<_> = kept
            .generations
            .iter()
            .filter_map(|it| it.of.get(&owner))
            .collect();
        let here = |chunk: &&ChunkId| !stores.iter().any(|(blobs, _)| blobs.contains(chunk));
        chunks.iter().filter(here).copied().collect()
    }

    #[must_use]
    pub fn get(&self, owner: UserId, chunk: &ChunkId) -> Option<Vec<u8>> {
        let kept = self.kept();
        let mut stores = kept.generations.iter().filter_map(|it| it.of.get(&owner));
        stores.find_map(|(blobs, _)| blobs.get(chunk).ok().flatten())
    }

    /// Take `sealed` in, if there is room for it within `bounds`: none is made
    /// by dropping another's.
    ///
    /// # Errors
    ///
    /// When the disk fails.
    pub fn put(
        &self,
        (owner, chunk): (UserId, &ChunkId),
        sealed: &[u8],
        bounds: &Bounds,
        now: u64,
    ) -> Result<bool> {
        if self.missing(owner, std::slice::from_ref(chunk)).is_empty() {
            return Ok(true);
        }
        let more = sealed.len() as u64;
        let mut kept = self.kept();
        let Some(root) = kept.root.clone() else {
            return Ok(false);
        };
        if kept.today.0 != now / DAY {
            kept.today = (now / DAY, BTreeMap::new());
        }
        let bytes: u64 = kept.generations.iter().map(Generation::bytes).sum();
        let of = kept.generations.iter().filter_map(|it| it.of.get(&owner));
        let of_one: u64 = of.map(|(_, bytes)| *bytes).sum();
        let today: u64 = kept.today.1.values().sum();
        let today_of_one = kept.today.1.get(&owner).copied().unwrap_or(0);
        let accounts: std::collections::BTreeSet<_> = kept
            .generations
            .iter()
            .flat_map(|it| it.of.keys().copied())
            .collect();
        if bytes + more > bounds.room
            || (accounts.len() >= ACCOUNTS && !accounts.contains(&owner))
            || of_one + more > bounds.of_one
            || today + more > bounds.a_day
            || today_of_one + more > bounds.a_day_of_one
        {
            return Ok(false);
        }
        let most = (bounds.room / GENERATIONS).max(LEAST);
        let takes = kept.generations.last().is_some_and(|last| {
            last.stuck == 0 && last.bytes() < most && now.saturating_sub(last.since) < GROWS_FOR
        });
        if !takes {
            // Two begun in one second are told apart all the same.
            let last = kept.generations.last().map_or(0, |last| last.since + 1);
            let since = now.max(last);
            let path = root.join(format!("{since:020}"));
            std::fs::create_dir_all(&path).map_err(|error| StoreError::io(path.clone(), error))?;
            kept.generations.push(Generation {
                path,
                since,
                of: BTreeMap::new(),
                stuck: 0,
            });
        }
        let Some(last) = kept.generations.last_mut() else {
            return Ok(false);
        };
        if !last.of.contains_key(&owner) {
            let blobs = BlobStore::open(last.path.join(owner.to_hex()))?;
            last.of.insert(owner, (blobs, 0));
        }
        if let Some((blobs, bytes)) = last.of.get_mut(&owner) {
            blobs.put_many(&[(chunk, sealed)])?;
            *bytes += more;
        }
        *kept.today.1.entry(owner).or_default() += more;
        say(&kept);
        Ok(true)
    }

    /// Take no more than `room`: the oldest go until then, whoever they are of.
    pub fn leave(&self, room: u64) {
        let mut kept = self.kept();
        let mut bytes: u64 = kept.generations.iter().map(Generation::bytes).sum();
        if bytes <= room {
            return;
        }
        kept.generations.retain_mut(|oldest| {
            if bytes <= room {
                return true;
            }
            let had = oldest.bytes();
            let gone = oldest.drop_all();
            bytes -= if gone { had } else { 0 };
            !gone
        });
        say(&kept);
    }

    /// Let go of those kept long enough.
    pub fn expire(&self, now: u64) {
        let mut kept = self.kept();
        let old = |it: &Generation| now.saturating_sub(it.since) >= KEPT_FOR;
        kept.generations
            .retain_mut(|it| !(old(it) || it.stuck > 0) || !it.drop_all());
        say(&kept);
    }

    /// Nothing of `owner` stays.
    pub fn forget(&self, owner: UserId) {
        let mut kept = self.kept();
        for generation in &mut kept.generations {
            if let Some(gone) = generation.of.remove(&owner) {
                drop(gone);
                let _ = std::fs::remove_dir_all(generation.path.join(owner.to_hex()));
            }
        }
        say(&kept);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;
    const BIG: u64 = 1 << 40;

    fn owner(seed: u8) -> UserId {
        UserId::from_bytes([seed; 32])
    }

    fn chunk(at: u32) -> ChunkId {
        let mut id = [7; 32];
        id[..4].copy_from_slice(&at.to_le_bytes());
        ChunkId::from_bytes(id)
    }

    const fn bounds(room: u64) -> Bounds {
        Bounds {
            room,
            of_one: BIG,
            a_day: BIG,
            a_day_of_one: BIG,
        }
    }

    /// THE ATTACK: accounts in number fill a machine with copies nobody pays
    /// for, for ever, or push out those of others. Each bound holds to the
    /// byte, none makes room for another, and all of it goes at a word.
    /// Sabotages: count nothing of the day; make room by dropping the oldest.
    #[test]
    fn red_team_spares_are_bounded_and_push_out_no_other() {
        let dir = tempfile::tempdir().unwrap();
        let spares = Spares::open(dir.path());
        let small = Bounds {
            room: 1_000,
            of_one: 600,
            a_day: 700,
            a_day_of_one: 400,
        };
        let mut at = 0;
        let mut puts = |who: u8, now: u64| {
            at += 1;
            spares.put((owner(who), &chunk(at)), &[who; 100], &small, now)
        };
        let mut taken = |who: u8, now: u64| (0..20).filter(|_| puts(who, now).unwrap()).count();
        assert_eq!(taken(1, NOW), 4, "in a day of one");
        assert_eq!(taken(2, NOW), 3, "in a day");
        assert_eq!(taken(1, NOW + DAY), 2, "of one in all");
        assert_eq!(taken(3, NOW + DAY), 1, "in all");
        assert_eq!(taken(3, NOW + 2 * DAY), 0);
        assert_eq!(spares.bytes(), 1_000);
        assert_eq!(bytes_in(dir.path()), 1_000);
        assert!(spares.get(owner(1), &chunk(1)).is_some(), "pushed out");
        spares.leave(0);
        assert_eq!((spares.bytes(), bytes_in(dir.path())), (0, 0));
        assert_eq!(spares.owners(), []);
        assert!(on_disk(&dir.path().join(DIR)) < 10, "still on the disk");
    }

    /// Room is made by the oldest first, whoever they are of; those of an
    /// account that is gone go at once, and all of them in the end. Another
    /// start finds what was there. Sabotages: drop the newest; keep them past
    /// their time.
    #[test]
    fn red_team_spares_go_the_oldest_first_and_never_stay_for_good() {
        let dir = tempfile::tempdir().unwrap();
        let spares = Spares::open(dir.path());
        let put = |spares: &Spares, who: u8, at: u32, now: u64| {
            assert!(
                spares
                    .put((owner(who), &chunk(at)), &[who; 1_000], &bounds(BIG), now)
                    .unwrap()
            );
        };
        put(&spares, 1, 1, NOW);
        put(&spares, 2, 2, NOW + GROWS_FOR);
        put(&spares, 1, 3, NOW + 2 * GROWS_FOR);
        let has = |spares: &Spares| {
            [(1, 1), (2, 2), (1, 3)].map(|(who, at)| spares.get(owner(who), &chunk(at)).is_some())
        };
        assert_eq!(has(&spares), [true; 3]);
        assert_eq!(spares.missing(owner(2), &[chunk(1), chunk(2)]), [chunk(1)]);
        drop(spares);
        let spares = Spares::open(dir.path());
        assert_eq!(has(&spares), [true; 3], "lost by a start");
        let most = spares.bytes() - 1;
        spares.leave(most);
        assert_eq!(has(&spares), [false, true, true]);
        spares.forget(owner(2));
        assert_eq!(has(&spares), [false, false, true]);
        assert_eq!(spares.owners(), [owner(1)]);
        spares.expire(NOW + 2 * GROWS_FOR + KEPT_FOR - 1);
        assert_eq!(has(&spares), [false, false, true]);
        spares.expire(NOW + 2 * GROWS_FOR + KEPT_FOR);
        assert_eq!(has(&spares), [false; 3]);
    }

    /// The vault goes, moves or comes back while the machine runs: what is
    /// there is what its disk has, its files are closed when it is not, and
    /// none is taken in meanwhile. Sabotage: go on with those of before.
    #[test]
    fn red_team_spares_follow_their_vault() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let spares = Spares::open(one.path());
        let put = |at: u32| {
            spares
                .put((owner(1), &chunk(at)), &[1; 1_000], &bounds(BIG), NOW)
                .unwrap()
        };
        assert!(put(1));
        spares.keep_in(None);
        assert!(!put(2), "kept nowhere");
        assert_eq!((spares.bytes(), bytes_in(one.path())), (0, 1_000));
        discard(one.path());
        assert_eq!(bytes_in(one.path()), 0, "open files stay on Windows");
        spares.keep_in(Some(other.path()));
        assert!(put(3) && spares.get(owner(1), &chunk(1)).is_none());
        assert!(bytes_in(other.path()) >= 1_000);
    }
}
