//! Peers: what auditing showed of each device, who is a member of this
//! account, and whether the vault holds work not yet applied here.

use std::{collections::BTreeSet, sync::atomic::Ordering};

use itsanas_crypto::{ChunkId, DeviceId};

use super::Store;
use crate::{
    error::Result, index::now_unix, oplog::SegmentEnvelope, reliability::Reliability, vault::Vault,
};

/// What [`Store::unapplied`] found.
#[derive(Debug, Default)]
pub struct Unapplied {
    /// The segments, chain by chain, each oldest first.
    pub segments: Vec<SegmentEnvelope>,
    /// How many chains are of a device that is not on this account's roster.
    pub unrostered: usize,
    /// The devices that were on it before the replay began.
    applicable: BTreeSet<DeviceId>,
    /// [`Store::releases`] when they were read.
    releases: u64,
}

impl Store {
    // ---------------------------------------------------------- reliability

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

    /// What a replay reads when the vault holds something of the account's other
    /// devices this one has not applied to the end: every chain, whole. No
    /// segments when nothing is outstanding, at the cost of a few lookups a
    /// device.
    ///
    /// Whole, and not from the last segment applied: a file deleted long ago
    /// may have no tombstone left here (`traces::sweep`), and then only the
    /// delete, read beside an old write arriving late, keeps it deleted.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read.
    pub fn unapplied(&self, vault: &Vault) -> Result<Unapplied> {
        // Before anything is read: see `note_applied`.
        let mut found = Unapplied {
            releases: self.releases.load(Ordering::Relaxed),
            ..Unapplied::default()
        };
        let mine = self.device_id();
        let mut outstanding = false;
        let mut chains = Vec::new();
        for (device, head, _) in vault.heads_for(self.owner())? {
            if device == mine {
                continue;
            }
            chains.push(device);
            if self.may_apply_chain_of(&device)? {
                outstanding |= self.index.applied_head(&device)? != Some(head);
                found.applicable.insert(device);
            } else {
                found.unrostered += 1;
            }
        }
        if outstanding {
            for device in chains {
                let chain = vault.segments_for(self.owner(), device, None, usize::MAX)?;
                found.segments.extend(chain);
            }
        }
        Ok(found)
    }

    /// Record that `replayed` was applied, except the chains of `refused`.
    ///
    /// Call only after a replay that deferred nothing and left nothing out: a
    /// marker moved past work that did not finish means it is never looked at
    /// again. For the same reason nothing is marked for a device off the
    /// roster, whose chain was passed over, nor when a file was let go of
    /// meanwhile, which only a whole replay brings back.
    ///
    /// # Errors
    ///
    /// If the index cannot be written.
    pub fn note_applied(&self, replayed: &Unapplied, refused: &BTreeSet<DeviceId>) -> Result<()> {
        let _guard = self.writing()?;
        if self.releases.load(Ordering::Relaxed) != replayed.releases {
            return Ok(());
        }
        // The last segment of each chain that was read, not the vault's head:
        // a peer may have pushed more since.
        let upto = replayed
            .segments
            .iter()
            .map(|segment| (segment.device, segment.segment_id))
            .filter(|(device, _)| replayed.applicable.contains(device) && !refused.contains(device))
            .collect();
        self.index.set_applied_heads(&upto)
    }
}
