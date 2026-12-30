//! Peers: what auditing showed of each device, who is a member of this
//! account, and whether the vault holds work not yet applied here.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::Ordering,
};

use itsanas_crypto::{ChunkId, DeviceId, ObjectId};

use super::Store;
use crate::{error::Result, index::now_unix, reliability::Reliability, vault::Vault};

/// What [`Store::unapplied`] found.
#[derive(Debug, Default)]
pub struct Unapplied {
    /// The chains to read in the vault, and how many segments of each, from its
    /// start. Not the segments: a whole history is read one at a time.
    pub chains: Vec<(DeviceId, u64)>,
    /// How many chains are of a device that is not on this account's roster.
    /// None of them is above.
    pub unrostered: usize,
    /// The last segment of each chain above, which is not always the vault's
    /// head: a peer may push more meanwhile.
    upto: BTreeMap<DeviceId, ObjectId>,
    /// What names the files the replay leaves out ([`left_digest`]).
    left: [u8; 32],
    /// [`Store::releases`] when they were read.
    releases: u64,
}

/// One name for a set of paths.
fn left_digest(left: &BTreeSet<String>) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    for path in left {
        // No path holds a zero byte, so two sets never read alike.
        hasher.update(path.as_bytes()).update(&[0]);
    }
    *hasher.finalize().as_bytes()
}

impl Store {
    // ---------------------------------------------------------- reliability

    /// Remember which accounts `devices` are of, from claims those signed.
    ///
    /// # Errors
    ///
    /// When the index cannot be read or written.
    pub fn note_owners(
        &self,
        devices: &std::collections::BTreeMap<DeviceId, itsanas_crypto::UserId>,
    ) -> Result<()> {
        self.index.note_owners(devices)
    }

    /// The account `device` is of, as far as a claim said.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn owner_of(&self, device: &DeviceId) -> Result<Option<itsanas_crypto::UserId>> {
        self.index.owner_of(device)
    }

    /// What auditing has shown about `device`.
    pub fn reliability(&self, device: &DeviceId) -> Result<Reliability> {
        self.index.reliability(device)
    }

    /// Record one audit outcome, and return the updated record.
    /// Record that `device` answered something, whatever it was.
    ///
    /// Liveness is what decides whether that device's acknowledgements still
    /// count as copies, and it has to be refreshed by *any* contact -- a peer
    /// that syncs every round but happens not to be audited this round is
    /// plainly still there.
    ///
    /// # Errors
    ///
    /// If the index cannot be written.
    pub fn note_seen(&self, device: &DeviceId) -> Result<()> {
        self.note_seen_at(device, now_unix())
    }

    /// Record contact at a stated time.
    ///
    /// The clock is an argument for the same reason it is one on
    /// [`Store::coverage`] and [`Store::release`]: the interesting states are
    /// the ones a real clock cannot reach inside a test. The one this exists
    /// for is a machine that answers the phone while its disk is empty --
    /// contact recent, records about individual chunks months old -- which is
    /// precisely the case a per-machine liveness rule cannot see and the case
    /// that costs data.
    ///
    /// # Errors
    ///
    /// If the index cannot be written.
    pub fn note_seen_at(&self, device: &DeviceId, now: u64) -> Result<()> {
        self.index.note_seen(device, now)
    }

    /// When this node last met anybody, if ever.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn last_contact(&self) -> Result<Option<u64>> {
        self.index.last_contact()
    }

    /// When this node last had any contact with `device`, if ever.
    ///
    /// What separates a holder record that still means something from one that
    /// is only a memory. See [`CONFIRMED_FOR`](crate::holders::CONFIRMED_FOR).
    pub fn last_seen(&self, device: &DeviceId) -> Result<Option<u64>> {
        self.index.last_seen(device)
    }

    pub fn note_audit(&self, device: &DeviceId, passed: bool) -> Result<Reliability> {
        self.index.note_audit(device, passed, now_unix())
    }

    /// The live members of this account's roster. See [`Index::members`](crate::index::Index::members).
    pub fn members(&self) -> Result<Vec<DeviceId>> {
        self.index.members()
    }

    /// The members of the account this node has not heard from within
    /// [`LIVE_FOR`](crate::holders::LIVE_FOR) at `now`, with when it last
    /// did, the most silent first (never heard before any date).
    ///
    /// Resting, not lost: in a network of machines that are usually off, a
    /// key in a drawer and a laptop on holiday are this. Named so a person
    /// knows which machines the copy count leaves out, and why.
    pub fn dormant_members(&self, now: u64) -> Result<Vec<(DeviceId, Option<u64>)>> {
        let me = self.device_id();
        let mut dormant = Vec::new();
        for member in self.index.members()? {
            if member == me {
                continue;
            }
            let seen = self.index.last_seen(&member)?;
            if seen.is_none_or(|at| now.saturating_sub(at) > crate::holders::LIVE_FOR) {
                dormant.push((member, seen));
            }
        }
        dormant.sort_by_key(|(device, seen)| (seen.unwrap_or(0), *device));
        Ok(dormant)
    }

    /// The chunks among `chunks` that this account's files use: what a
    /// holder record may name. A device id is free to mint, and a record
    /// for a chunk nobody here uses is a row for ever.
    pub fn referenced_among(&self, chunks: &[ChunkId]) -> Result<Vec<ChunkId>> {
        let mut out = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            if self.index.reference_count(chunk)? > 0 {
                out.push(*chunk);
            }
        }
        Ok(out)
    }

    /// Whether `device` is a live member of this account's roster: admitted
    /// on a claim signed with the account's key, and not revoked. The one
    /// answer to "is this one of ours", whatever the placement mode and
    /// however long the coordinator has not seen it.
    pub fn is_member(&self, device: &DeviceId) -> Result<bool> {
        self.index.is_member(device)
    }

    /// Whether `device` was withdrawn from this account, for good.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn is_revoked(&self, device: &DeviceId) -> Result<bool> {
        self.index.is_revoked(device)
    }

    /// Whether `device` should still be offered new file content.
    ///
    /// A peer that keeps failing audits is not blocked and loses nothing of its
    /// own; it simply stops costing this node an upload per round for data it
    /// throws away. Log segments still go to it, and so does one chunk a round
    /// to answer for; each answered round pays off one failure.
    pub fn worth_sending_to(&self, device: &DeviceId) -> Result<bool> {
        // One of this account's own is never paused; one paused before it
        // was known as such is not held to it.
        Ok(self.index.is_member(device)? || self.index.reliability(device)?.worth_sending_to())
    }

    /// Peers with a failure on their record, worst first.
    pub fn unreliable_devices(&self) -> Result<Vec<(DeviceId, Reliability)>> {
        self.index.unreliable_devices()
    }

    // ---------------------------------------------------- outstanding work

    /// What a replay that leaves out the files of `left` reads when the vault
    /// holds something of the account's other devices this one has not applied
    /// to the end: every chain it may apply, whole. No segments when nothing is
    /// outstanding, at the cost of a few lookups a device.
    ///
    /// Something is, too, when the last replay left out other files than
    /// `left`: one of them may be wanted now. As long as they are the same, a
    /// file freed here is no reason to read the whole history at every round.
    ///
    /// The chain of a device off the roster is counted and not read: any device
    /// key can push one here, as long as the pledge. A withdrawn one's is read
    /// up to where it ends ([`Self::withdraw`]).
    ///
    /// Whole, and not from the last segment applied: a file deleted long ago
    /// may have no tombstone left here (`traces::sweep`), and then only the
    /// delete, read beside an old write arriving late, keeps it deleted.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read.
    pub fn unapplied(&self, vault: &Vault, left: &BTreeSet<String>) -> Result<Unapplied> {
        self.outstanding(vault, left)
    }

    /// Whether [`Self::unapplied`] would find anything to replay, no segment
    /// read.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read.
    pub fn is_applied(&self, vault: &Vault, left: &BTreeSet<String>) -> Result<bool> {
        Ok(self.outstanding(vault, left)?.chains.is_empty())
    }

    /// [`Self::unapplied`]: all the chains it may apply, or none.
    fn outstanding(&self, vault: &Vault, left: &BTreeSet<String>) -> Result<Unapplied> {
        // Before anything is read: see `note_applied`.
        let mut found = Unapplied {
            releases: self.releases.load(Ordering::Acquire),
            left: left_digest(left),
            ..Unapplied::default()
        };
        let mine = self.device_id();
        let mut outstanding = self.index.applied_without()? != Some(found.left);
        for (device, last, length) in self.log_ends(vault)? {
            if device == mine {
                continue;
            }
            let admitted = self.admitted(vault, &device)?;
            if admitted > 0 {
                outstanding |= self.index.applied_head(&device)? != Some(last);
                found.chains.push((device, length.min(admitted)));
                found.upto.insert(device, last);
            } else {
                found.unrostered += 1;
            }
        }
        if !outstanding {
            found.chains.clear();
            found.upto.clear();
        }
        Ok(found)
    }

    /// Record that `replayed` was applied, except the chains of `refused`.
    ///
    /// Call only after a replay that deferred nothing: a marker moved past work
    /// that did not finish means it is never looked at again. For the same
    /// reason nothing is marked for a device off the roster, whose chain was
    /// passed over, nor when a file was let go of meanwhile, which only a whole
    /// replay brings back. What it left out is recorded beside the markers.
    ///
    /// # Errors
    ///
    /// If the index cannot be written.
    pub fn note_applied(&self, replayed: &Unapplied, refused: &BTreeSet<DeviceId>) -> Result<()> {
        let _guard = self.writing()?;
        if self.releases.load(Ordering::Acquire) != replayed.releases {
            return Ok(());
        }
        let mut upto = replayed.upto.clone();
        upto.retain(|device, _| !refused.contains(device));
        self.index.set_applied_heads(&upto, &replayed.left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    /// A replay that starts while a file is being let go of sees it here still,
    /// and marking it applied afterwards would leave the file in no replay to
    /// come. Sabotage: count the release before it is written.
    #[test]
    fn red_team_a_release_under_way_when_a_replay_starts_voids_its_mark() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = |name: &str, seed: u8| {
            Store::open_for_testing(
                dir.path().join(name),
                UserKeys::derive(&MasterSecret::from_bytes([0xE5; 32])),
                DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
                crate::ChunkerConfig::default(),
            )
            .expect("store")
        };
        let (here, sibling) = (store("here", 1), store("sibling", 2));
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        let entry = sibling.write_file("a.txt", b"a").expect("write");
        let segment = sibling.flush_segment().expect("flush").expect("one");
        vault.put_segment(&segment).expect("put");
        // Here with nothing to prove elsewhere: no chunk of its own.
        let bare = crate::FileEntry {
            chunks: Vec::new(),
            ..entry
        };
        let nothing = crate::VersionVector::new();
        assert!(here.adopt(&[("a.txt", &nothing, &bare)]).expect("adopt"));

        let none = BTreeSet::new();
        let replayed = std::thread::scope(|scope| {
            // The release stops at the last thing it waits for.
            let held = here.index.lock_local_bytes().expect("lock");
            let release = scope.spawn(|| here.release("a.txt", 0));
            while here.write_lock.try_lock().is_ok() {
                std::thread::yield_now();
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            let replayed = here.unapplied(&vault, &none).expect("unapplied");
            drop(held);
            release.join().expect("thread").expect("release");
            replayed
        });
        assert_eq!(here.stat("a.txt").expect("stat"), None);
        here.note_applied(&replayed, &BTreeSet::new())
            .expect("mark");
        assert!(!here.is_applied(&vault, &none).expect("look"));
    }
}
