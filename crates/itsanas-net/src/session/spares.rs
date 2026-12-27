//! Copies beyond those anybody counts on, sent where there is room to spare.
//!
//! Only of what has all its copies already, only to a machine a copy may go to,
//! and last in a session. Nothing here writes who holds what: a copy that may
//! go at any time is not one to count on, nor one to tell anybody of.

use std::collections::BTreeSet;

use itsanas_crypto::{ChunkId, DeviceId};
use itsanas_store::Store;
use itsanas_store::holders::LIVE_FOR;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::placement::Placement;
use crate::protocol::MAX_HAVE_BATCH;
use crate::transport::PeerClient;

/// How long one that has no room is left alone.
const A_DAY: u64 = 86_400;

/// What one session sends at most.
pub const A_SESSION: u64 = 64 << 20;

/// How many copies elsewhere, with different machines, a chunk has before one
/// more is sent.
const ENOUGH: usize = 2;

/// Where this machine is in sending what it holds to one other: once round,
/// from a place of its own, and not again for a season.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    pub begun_unix: u64,
    from: [u8; 32],
    at: [u8; 32],
    wrapped: bool,
    pub over: bool,
    /// It had no room: not asked again before.
    pub not_before: u64,
}

impl Pass {
    #[must_use]
    pub const fn new(from: [u8; 32], now: u64) -> Self {
        Self {
            begun_unix: now,
            from,
            at: from,
            wrapped: false,
            over: false,
            not_before: 0,
        }
    }

    /// The next chunks to look at.
    fn page(&mut self, store: &Store) -> Result<Vec<ChunkId>> {
        let after = ChunkId::from_bytes(self.at);
        let (mut page, next) = store.live_chunks_page(Some(&after), MAX_HAVE_BATCH)?;
        if self.wrapped {
            page.retain(|chunk| *chunk.as_bytes() <= self.from);
        }
        match next {
            Some(next) if !(self.wrapped && *next.as_bytes() > self.from) => {
                self.at = *next.as_bytes();
            }
            _ if self.wrapped => self.over = true,
            _ => (self.wrapped, self.at) = (true, [0; 32]),
        }
        Ok(page)
    }
}

/// Whether `peer` may be sent a copy at all.
fn may_go_to(store: &Store, peer: &DeviceId, paid: &BTreeSet<DeviceId>, now: u64) -> Result<bool> {
    Ok(!store.is_member(peer)?
        // What is missing in room paid for is a copy, never a spare one.
        && !paid.contains(peer)
        && store.may_send_to(peer)?
        && store.reliability(peer)?.worth_sending_to()
        && !store.is_draining(peer, now)?)
}

/// Whether `chunk` has its copies, none of them with `peer`.
fn has_enough(
    store: &Store,
    placement: Option<&Placement>,
    (chunk, peer): (&ChunkId, &DeviceId),
    now: u64,
) -> Result<bool> {
    if let Some(placement) = placement {
        let found = placement.evaluate(store, chunk)?;
        return Ok(found.settled()
            && found.verdict.durable
            && !found.holders.contains(peer)
            && !placement.doubles(peer, &found.holders));
    }
    let mut elsewhere = 0;
    for (device, at) in store.holders_with_stamps(chunk)? {
        if device == *peer {
            return Ok(false);
        }
        let live = at >= now.saturating_sub(LIVE_FOR);
        elsewhere += usize::from(live && !store.is_member(&device)?);
    }
    // Where copies have to be apart, only a placement can tell.
    Ok(elsewhere >= ENOUGH
        && !itsanas_store::countries::Fence::read(store.root())
            .rule
            .apart)
}

/// Go on with `pass` to `client`'s machine while `goes_on`; `sent` grows by the
/// bytes that went, whatever ends it.
///
/// # Errors
///
/// When the store or the connection fails. What was sent stays.
pub fn send(
    store: &Store,
    client: &mut PeerClient,
    (placement, paid): (Option<&Placement>, &BTreeSet<DeviceId>),
    (pass, sent): (&mut Pass, &mut u64),
    goes_on: &dyn Fn() -> bool,
) -> Result<()> {
    let (owner, peer) = (store.owner(), client.peer_device());
    let now = itsanas_store::now_unix();
    if pass.over || now < pass.not_before || !may_go_to(store, &peer, paid, now)? {
        return Ok(());
    }
    let most = sent.saturating_add(A_SESSION);
    while !pass.over && *sent < most && goes_on() {
        // Until all of it went, the page is looked at again: what is there by
        // then is not sent twice.
        let mut next = *pass;
        let mut page = Vec::new();
        for chunk in next.page(store)? {
            if store.has_chunk(&chunk) && has_enough(store, placement, (&chunk, &peer), now)? {
                page.push(chunk);
            }
        }
        if !page.is_empty() {
            let Some(missing) = client.missing_spares(owner, page)? else {
                pass.not_before = now + A_DAY;
                return Ok(());
            };
            for chunk in missing {
                if *sent >= most || !goes_on() {
                    return Ok(());
                }
                let Some(sealed) = store.blobs().get(&chunk)? else {
                    continue;
                };
                let length = sealed.len() as u64;
                if !client.store_spare(owner, chunk, sealed)? {
                    pass.not_before = now + A_DAY;
                    return Ok(());
                }
                *sent += length;
            }
        }
        *pass = next;
    }
    Ok(())
}
