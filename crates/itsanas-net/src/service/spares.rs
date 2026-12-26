//! Copies nobody counts on, in the room promised and not used yet.

use itsanas_crypto::{ChunkId, DeviceId, UserId};
use itsanas_store::spares::Bounds;

use crate::error::Result;
use crate::protocol::Response;

use super::PeerService;

/// Said to all alike: how much room there is left is this machine's business.
const NO_SPARES: &str = "no more is kept here than what is counted on";

impl PeerService<'_> {
    /// Before `incoming` bytes that are counted on are written: the spare
    /// copies leave them the room.
    pub(super) fn make_room(&self, incoming: usize) {
        if let Some((spares, room)) = self.spares
            && spares.bytes() > 0
        {
            spares.leave(room().0.saturating_sub(incoming as u64));
        }
    }

    pub(super) fn missing_spares(&self, owner: UserId, addresses: &[ChunkId]) -> Response {
        match self.spares {
            Some((spares, _)) => Response::Missing(spares.missing(owner, addresses)),
            None => Response::Refused(NO_SPARES.to_owned()),
        }
    }

    pub(super) fn spare(&self, owner: UserId, address: &ChunkId) -> Response {
        let spares = self.spares.map(|(spares, _)| spares);
        Response::Chunk(spares.and_then(|spares| spares.get(owner, address)))
    }

    /// Keep one more copy for another account, whose device `caller` is known
    /// to be, in half of the room there is: the other half is for what comes
    /// next to be written without waiting.
    pub(super) fn store_spare(
        &self,
        caller: DeviceId,
        (owner, address): (UserId, &ChunkId),
        sealed: &[u8],
    ) -> Result<Response> {
        let refused = || Ok(Response::Refused(NO_SPARES.to_owned()));
        let Some((spares, room)) = self.spares else {
            return refused();
        };
        if !self.hosts_for(caller, owner) || self.is_overloaded() {
            return refused();
        }
        let _storing = self.storing_lock();
        let (room, takes) = room();
        if sealed.len() as u64 > takes {
            return refused();
        }
        let bounds = Bounds::within(room / 2);
        match spares.put((owner, address), sealed, &bounds, itsanas_store::now_unix()) {
            Ok(true) => Ok(Response::Stored { accepted: true }),
            Ok(false) | Err(_) => refused(),
        }
    }
}
