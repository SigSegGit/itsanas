//! What a peer reads from this node: chain tips, segments, chunks and the
//! summary of what is held.

use itsanas_crypto::{DeviceId, UserId};

use crate::{
    error::Result,
    protocol::{Head, MAX_SEGMENT_BYTES, Response},
};

use super::PeerService;

impl PeerService<'_> {
    /// Chain tips, from both this node's own log and its vault.
    ///
    /// Both sources matter. Asking a peer "what do you have for Alice" must
    /// include Alice's own devices if this *is* one of Alice's devices, and the
    /// segments it holds for her as a host if it is not.
    ///
    /// `caller` was met, and learns where this node's own log ends.
    pub(super) fn heads(&self, owner: UserId, caller: DeviceId) -> Result<Response> {
        if owner == self.store.owner() {
            self.store.note_log_asked(caller, None, false)?;
        }
        let mut heads: Vec<Head> = self
            .vault
            .heads_for(owner)?
            .into_iter()
            .map(|(device, head, length)| Head {
                device,
                head,
                length,
            })
            .collect();

        if owner == self.store.owner()
            && let Some(head) = self.store.head_segment()?
        {
            heads.push(Head {
                device: self.store.device_id(),
                head,
                length: self.store.chain_length()?,
            });
        }

        // Deterministic order, so two identical nodes answer identically and a
        // difference in a test is a real difference.
        heads.sort_by_key(|head| head.device.to_bytes());
        Ok(Response::Heads(heads))
    }

    /// A page of the chain of `device`. Of this node's own, the end `caller`
    /// names of its copy says whether this disk has all of it.
    pub(super) fn segments(
        &self,
        (owner, device): (UserId, DeviceId),
        after: Option<itsanas_crypto::ObjectId>,
        limit: usize,
        caller: DeviceId,
    ) -> Result<Response> {
        // This node's own chain, if that is what was asked for.
        if owner == self.store.owner() && device == self.store.device_id() {
            let page = self.store.segments_page(after, limit, MAX_SEGMENT_BYTES)?;
            self.store
                .note_log_asked(caller, after.as_ref(), !page.is_empty())?;
            return Ok(Response::Segments(page));
        }

        // Bounded in bytes as well as in number: 256 segments of 8 MiB each
        // were decoded for one request, into an answer no frame could carry.
        Ok(Response::Segments(self.vault.segments_page(
            owner,
            device,
            after,
            limit,
            MAX_SEGMENT_BYTES,
        )?))
    }

    pub(super) fn chunk(
        &self,
        owner: UserId,
        address: &itsanas_crypto::ChunkId,
    ) -> Result<Option<Vec<u8>>> {
        if owner == self.store.owner() && self.store.is_apart(address)? {
            return Ok(None);
        }
        // Our own chunks first: if this is our data, the store is authoritative
        // and the vault would not hold it.
        if owner == self.store.owner()
            && let Some(sealed) = self.store.sound_chunk(address)?
        {
            return Ok(Some(sealed));
        }

        let sealed = self.vault.get_chunk(owner, address)?;
        Ok(sealed.filter(|sealed| {
            owner != self.store.owner() || self.store.is_the_chunk(address, sealed)
        }))
    }

    /// Whether this node holds `address` for `owner`, from the same places
    /// [`Self::chunk`] would read it, without reading it.
    pub(super) fn holds(&self, owner: UserId, address: &itsanas_crypto::ChunkId) -> Result<bool> {
        if owner == self.store.owner() && self.store.is_apart(address)? {
            return Ok(false);
        }
        if owner == self.store.owner() && self.store.blobs().contains(address) {
            return Ok(true);
        }
        Ok(self.vault.has_chunk(owner, address)?)
    }

    /// What this node holds of `owner`'s chunks, summarised.
    ///
    /// Over the same set this node would answer `HaveChunks` from: its own
    /// store when the account is its own, its vault when it is holding for
    /// somebody else. Any other set and the summary would disagree with the
    /// exchange that follows it, which is the one way this mechanism can be
    /// worse than none. `held_summary`, not `chunk_summary`: since §8 4c an
    /// agreeing bucket re-stamps holder records without asking, so this node
    /// must not say it holds a chunk its own disk is known to have lost. The
    /// vault's index is kept honest by its rolling check.
    pub(super) fn summary_of(&self, owner: UserId) -> Result<Vec<itsanas_store::summary::Digest>> {
        Ok(if owner == self.store.owner() {
            self.store.held_summary()?
        } else {
            self.vault
                .chunk_summary_at(owner, itsanas_store::now_unix())?
        })
    }
}
