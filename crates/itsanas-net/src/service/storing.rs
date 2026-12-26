//! What a host agrees to keep for another account: segments and chunks
//! within the pledge, the disk and the account's bound, and eviction marks.

use itsanas_crypto::{ChunkId, DeviceId, UserId};

use crate::{
    error::Result,
    protocol::{Request, Response},
};

use super::{
    ACCOUNT_FULL, HOST_STORAGE_FAILING, NO_ROOM_KNOWN, NOT_YOURS_TO_EVICT, OVERLOADED,
    PLEDGE_EXHAUSTED, PeerService, SEGMENT_REJECTED,
};

impl PeerService<'_> {
    /// Store one chunk for `owner`, within the host's pledge and the
    /// account's bound, evicting the account's own marked chunks first when
    /// the bound is what refuses it.
    /// Store a segment `caller` pushed, after the pledge and the owner allow it.
    pub(super) fn store_segment(
        &self,
        caller: DeviceId,
        envelope: &itsanas_store::SegmentEnvelope,
    ) -> Result<Response> {
        let _storing = self.storing_lock();
        let size = envelope.sealed_body.len();
        // The account's own log is not lending. A sibling's segments are
        // how a delete, a rename or a trash rule made on another machine
        // reaches this one; a pledge is room for other accounts, and a
        // new node pledges nothing, so a computer at pledge 0 refused
        // the delete for good of its own phone (#409's iPhone run). Only
        // the disk bounds them, and only for a proven member: the owner
        // named in an envelope is the sender's word.
        let refused = if self.is_ours(caller, envelope.owner) {
            self.would_exceed_disk(size)
        } else {
            self.would_exceed_pledge(size)?
        };
        if refused {
            return Ok(Response::Refused(PLEDGE_EXHAUSTED.to_owned()));
        }
        if self.is_overloaded() && !self.is_ours(caller, envelope.owner) {
            return Ok(Response::Refused(OVERLOADED.to_owned()));
        }
        if let Some(refusal) = self.refused_for_owner(caller, envelope.owner, size) {
            return Ok(refusal);
        }
        self.make_room(size);
        // A rejected segment is the peer's problem, not ours: refuse it
        // and say why, rather than failing the connection.
        //
        // `accepted` is what `put_segment` actually did, not `Ok(_)`.
        // Re-offering the tip is normal and stores nothing, and claiming
        // it was stored made every idle round look like a round that had
        // moved something -- so the daemon printed a line every five
        // minutes on a fleet where nothing was happening, which is how an
        // operator learns to stop reading the log.
        match self.vault.put_segment(envelope) {
            Ok(accepted) => Ok(Response::Stored { accepted }),
            Err(error) => Ok(Response::Refused(segment_refusal(&error))),
        }
    }

    pub(super) fn store_chunk(
        &self,
        caller: DeviceId,
        owner: UserId,
        address: &ChunkId,
        sealed: &[u8],
    ) -> Result<Response> {
        let _storing = self.storing_lock();
        if self.has_no_room(caller, owner, sealed.len())? {
            return Ok(Response::Refused(PLEDGE_EXHAUSTED.to_owned()));
        }
        if self.is_overloaded() && !self.is_ours(caller, owner) {
            return Ok(Response::Refused(OVERLOADED.to_owned()));
        }
        if let Some(refusal) = self.refused_for_owner(caller, owner, sealed.len()) {
            // The account's share here is spent. If the owner marked
            // copies it has to spare, they make room for this one --
            // the account trades its own spare copy for its own short
            // one -- and the bound is asked once more, so eviction
            // never lets an account store past what it earns. Any
            // other refusal evicts nothing: a full pledge is the
            // host's, not the account's, and a device with no claim
            // has no say over the account's chunks.
            let full = matches!(&refusal, Response::Refused(why) if why.starts_with(ACCOUNT_FULL));
            // The real overage, not only the incoming size: an account
            // already past its share (its allowance shrank) is refused again
            // after freeing one chunk's worth, and those copies were evicted
            // for nothing (red team, LOW).
            let needed = match &refusal {
                Response::Refused(why) => overage(why, sealed.len() as u64),
                _ => sealed.len() as u64,
            };
            if !full
                || self
                    .vault
                    .evict_marked(owner, needed, itsanas_store::now_unix())?
                    == 0
            {
                return Ok(refusal);
            }
            if let Some(refusal) = self.refused_for_owner(caller, owner, sealed.len()) {
                return Ok(refusal);
            }
        }
        self.make_room(sealed.len());
        // A disk that fails is this host's problem: said so, rather than
        // dropping the connection the sender's whole round runs on.
        if self.vault.put_chunk(owner, address, sealed).is_err() {
            return Ok(Response::Refused(HOST_STORAGE_FAILING.to_owned()));
        }
        Ok(Response::Stored { accepted: true })
    }

    /// Answer `requests`, in order. Chunks of one account that all fit are
    /// written together; anything else is answered one by one.
    pub(crate) fn handle_all(
        &self,
        requests: &[Request],
        caller: DeviceId,
    ) -> Result<Vec<Response>> {
        if requests.len() > 1
            && let Some(answers) = self.store_together(requests, caller)?
        {
            return Ok(answers);
        }
        requests
            .iter()
            .map(|request| self.handle(request, caller))
            .collect()
    }

    /// `None` when they cannot be taken as one: nothing was done then.
    fn store_together(
        &self,
        requests: &[Request],
        caller: DeviceId,
    ) -> Result<Option<Vec<Response>>> {
        let mut chunks = Vec::with_capacity(requests.len());
        let mut whose = None;
        for request in requests {
            let Request::StoreChunk {
                owner,
                address,
                sealed,
            } = request
            else {
                return Ok(None);
            };
            if *whose.get_or_insert(*owner) != *owner
                || self.refused_before_reading(request, caller).is_some()
            {
                return Ok(None);
            }
            chunks.push((address, sealed.as_slice()));
        }
        let Some(owner) = whose else {
            return Ok(None);
        };
        let _storing = self.storing_lock();
        let bytes = chunks.iter().map(|(_, sealed)| sealed.len()).sum();
        if self.has_no_room(caller, owner, bytes)?
            || self.refused_for_owner(caller, owner, bytes).is_some()
        {
            return Ok(None);
        }
        self.make_room(bytes);
        let answer = match self.vault.put_chunks(owner, &chunks) {
            Ok(_) => Response::Stored { accepted: true },
            Err(_) => Response::Refused(HOST_STORAGE_FAILING.to_owned()),
        };
        Ok(Some(vec![answer; requests.len()]))
    }

    /// Mark `chunks` of `owner` evictable for `owner`, if `caller` speaks for
    /// `owner` and `owner` is another account than this node's.
    ///
    /// Fails closed: a host that bounds nobody has no way to tell who speaks
    /// for an account, and a stranger allowed to mark could have the
    /// account's next store evict copies the account still counts. Its own
    /// account is refused too: this node's own chunks are its store's, not
    /// the vault's, and nothing here may remove them.
    pub(super) fn may_evict(
        &self,
        caller: DeviceId,
        owner: UserId,
        chunks: &[ChunkId],
    ) -> Result<Response> {
        if !self.hosts_for(caller, owner) {
            return Ok(Response::Refused(NOT_YOURS_TO_EVICT.to_owned()));
        }
        // The storing lock, as for a store: a mark lands between a store's
        // check and its write otherwise, and an eviction it triggers then
        // takes a chunk just stored.
        let _storing = self.storing_lock();
        let marked = self
            .vault
            .mark_evictable(owner, chunks, itsanas_store::now_unix())?;
        Ok(Response::MayEvict { marked })
    }

    /// Whether `caller` speaks for `owner`, another account than this node's.
    pub(super) fn hosts_for(&self, caller: DeviceId, owner: UserId) -> bool {
        owner != self.store.owner()
            && self
                .owners
                .is_some_and(|owners| owners.speaks_for(caller, owner))
    }

    /// Sign what is held here for `owner`. Only for an account room is let or
    /// given to: the record it is made from costs a row a chunk.
    pub(super) fn held(&self, caller: DeviceId, owner: UserId) -> Result<Response> {
        let let_to = self
            .owners
            .is_some_and(|owners| owners.room_given(caller).bytes > 0);
        // One whose lease is over still lets go of what filled it.
        if !self.hosts_for(caller, owner) {
            return Ok(Response::Refused(NOT_YOURS_TO_EVICT.to_owned()));
        }
        if !(let_to || self.vault.agreed_held(owner)?.is_some()) {
            if let Some(owners) = self.owners {
                owners.room_unheard_of();
            }
            return Ok(Response::Refused(NO_ROOM_KNOWN.to_owned()));
        }
        let now = itsanas_store::now_unix();
        let sign = |held| self.store.sign_held(held);
        let stated = self
            .vault
            .state_held(owner, self.store.device_id(), now, sign)?;
        Ok(Response::Held {
            agreed: stated.agreed.map(Box::new),
            said: stated.said.map(Box::new),
            reading: stated.reading,
        })
    }

    pub(super) fn held_pieces(
        &self,
        caller: DeviceId,
        owner: UserId,
        epoch: u32,
        offsets: &[u64],
    ) -> Result<Response> {
        if !self.hosts_for(caller, owner) {
            return Ok(Response::Refused(NOT_YOURS_TO_EVICT.to_owned()));
        }
        let pieces = self.vault.prove_held(owner, epoch, offsets)?;
        Ok(Response::HeldPieces(pieces))
    }

    /// Take the account's word for what this machine signed, and let go of
    /// what it leaves out.
    pub(super) fn agree(
        &self,
        caller: DeviceId,
        agreed: &itsanas_crypto::held::Agreed,
    ) -> Result<Response> {
        if !self.hosts_for(caller, agreed.held().owner) {
            return Ok(Response::Refused(NOT_YOURS_TO_EVICT.to_owned()));
        }
        // As for a mark: no chunk is stored between the check and the eviction.
        let _storing = self.storing_lock();
        let accepted = self.vault.agree_held(agreed, itsanas_store::now_unix())?;
        Ok(Response::Stored { accepted })
    }

    /// The storing lock, recovered if a panic poisoned it.
    ///
    /// Poisoning here means one request panicked between a check and a write.
    /// Refusing every later store would turn one bug into a host that never
    /// accepts anything again; the check that follows re-reads the vault, so
    /// carrying on is safe.
    pub(super) fn storing_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.storing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether `incoming` bytes of `owner` from `caller` are too many now.
    fn has_no_room(&self, caller: DeviceId, owner: UserId, incoming: usize) -> Result<bool> {
        if !self.is_ours(caller, owner) {
            return self.would_exceed_pledge(incoming);
        }
        let past_the_limit = match self.own_limit {
            None => false,
            Some(limit) => {
                self.vault
                    .held_bytes_for(owner)?
                    .saturating_add(incoming as u64)
                    > limit.max(self.pledge.bytes)
            }
        };
        Ok(past_the_limit || self.would_exceed_disk(incoming))
    }

    /// Whether `caller` is a machine of this node's own account, sending what
    /// is `owner`'s, its own.
    fn is_ours(&self, caller: DeviceId, owner: UserId) -> bool {
        owner == self.store.owner() && self.store.is_member(&caller).unwrap_or(false)
    }

    /// Whether this machine hosts nothing for now ([`PeerService::hosting_when_calm`]).
    pub(super) fn is_overloaded(&self) -> bool {
        self.strained
            .is_some_and(|(flag, calm)| flag.load(std::sync::atomic::Ordering::Relaxed) && !calm())
    }

    /// Whether `incoming` bytes would not fit on the disk itself.
    pub(super) fn would_exceed_disk(&self, incoming: usize) -> bool {
        self.disk_room
            .and_then(|room| room())
            .is_some_and(|room| incoming as u64 > room)
    }

    pub(super) fn would_exceed_pledge(&self, incoming: usize) -> Result<bool> {
        // A running total, not `stats()`: this runs under the storing lock on
        // every offer, and a walk here let a peer sending offers it knew would
        // be refused hold up every honest store behind a pass over the disk.
        if self.would_exceed_disk(incoming) {
            return Ok(true);
        }
        // What is of this account is no lending: it would leave no room for
        // those it is lent to.
        let own = self.vault.held_bytes_for(self.store.owner())?;
        let held = self.vault.held_bytes()?.saturating_sub(own);
        Ok(held.saturating_add(incoming as u64) > self.pledge.bytes)
    }
}

/// The refusal of a segment `put_segment` failed on: [`SEGMENT_REJECTED`]
/// and the store's words when the segment itself is at fault -- a signature,
/// a chain, bytes that do not decode -- and [`HOST_STORAGE_FAILING`] when
/// this host's disk or index is. A sender reads the first as "what you sent
/// is wrong" and the second as "that machine is failing".
pub(super) fn segment_refusal(error: &itsanas_store::StoreError) -> String {
    use itsanas_store::StoreError;
    match error {
        StoreError::SegmentSignature { .. }
        | StoreError::SegmentChainBroken { .. }
        | StoreError::Crypto(_)
        | StoreError::Encoding(_) => format!("{SEGMENT_REJECTED}: {error}"),
        _ => HOST_STORAGE_FAILING.to_owned(),
    }
}

/// Bytes an account-full refusal says must go before `incoming` fits:
/// `mine + incoming - allowance`, read from "`{why}: {mine} of {allowance}
/// bytes ...`". Falls back to `incoming` for a message of another shape,
/// which is what was asked before and never more than the store needs.
pub(super) fn overage(why: &str, incoming: u64) -> u64 {
    let figures = why
        .split_once(": ")
        .map(|(_, rest)| rest.split(' ').collect::<Vec<_>>());
    if let Some(words) = figures
        && words.len() >= 3
        && words[1] == "of"
        && let (Ok(mine), Ok(allowance)) = (words[0].parse::<u64>(), words[2].parse::<u64>())
    {
        let over = mine.saturating_add(incoming).saturating_sub(allowance);
        if over > 0 {
            return over;
        }
    }
    incoming
}

#[cfg(test)]
mod tests {
    use itsanas_store::StoreError;

    use super::{HOST_STORAGE_FAILING, SEGMENT_REJECTED, segment_refusal};

    /// A host whose disk fails while storing a segment says so, and only a
    /// segment that is itself wrong is refused as one. The sender was told
    /// "a segment that does not verify, or does not follow its chain" for an
    /// error on the host's own disk. Sabotage: send the store's words for
    /// every error, as before.
    #[test]
    fn a_host_whose_storage_fails_says_so() {
        let disk = StoreError::BareIo(std::io::Error::other("the disk is full"));
        assert_eq!(segment_refusal(&disk), HOST_STORAGE_FAILING);

        let chain = StoreError::SegmentChainBroken {
            segment: "ab12".to_owned(),
            expected: "cd34".to_owned(),
            found: "ef56".to_owned(),
        };
        let said = segment_refusal(&chain);
        assert!(
            said.starts_with(SEGMENT_REJECTED) && said.contains("claims to follow"),
            "a broken chain was not refused as a segment at fault: {said}"
        );
        let forged = StoreError::SegmentSignature {
            segment: "ab12".to_owned(),
        };
        assert!(segment_refusal(&forged).starts_with(SEGMENT_REJECTED));
    }
}
