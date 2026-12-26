//! The peer protocol: how two ITSaNAS nodes talk.
//!
//! Split deliberately into three layers, so that the part which parses hostile
//! input is small, synchronous, and testable without a network:
//!
//! * [`wire`] — framing. Every byte here comes from a stranger's computer.
//! * [`protocol`] — the messages themselves, and storage-challenge proofs.
//! * [`service`] — what a node does when asked something, given its store and
//!   its vault. Pure request-in, response-out; no sockets.
//!
//! A transport sits underneath and does nothing but move frames. That is why
//! the protocol can be tested exhaustively — including every hostile input —
//! before any socket exists, and why swapping the transport later changes
//! nothing above it.
//!
//! # What a peer is trusted with
//!
//! Nothing, and the layering is what keeps that true. [`service::PeerService`]
//! answers questions using a [`Store`](itsanas_store::Store) for the node's own
//! data and a [`Vault`](itsanas_store::Vault) for other people's. The vault
//! holds no keys, so there is no code path from "a peer asked me something" to
//! "I decrypted something of theirs" — not because it is forbidden, but because
//! the key is not reachable from there.

pub mod error;
mod placed;
pub mod placement;
pub mod protocol;
pub mod relay;
pub mod service;
pub mod session;
pub mod transport;
pub use itsanas_tls::TlsError;
/// Framing, re-exported so callers of this crate need not name a second one.
pub use itsanas_tls::reach::{AddressList, every_interface, listen_on};
pub use itsanas_wire as wire;

pub use error::{NetError, Result};
pub use placement::{CensusReport, Evaluation, Placement, PlacementSlot};
pub use protocol::{Head, PROTOCOL_VERSION, Request, Response, challenge_holds, challenge_proof};
pub use service::{
    ACCOUNT_FULL, CONTRADICTED, DAILY_SHARE, HOST_STORAGE_FAILING, HOSTING_AWAY, NOT_YOUR_ACCOUNT,
    Owners, PeerService, Places, Pledge, Relay, Room, SEGMENT_REJECTED, UNCONFIRMED, UNPROVEN_FULL,
    UPDATE_REQUIRED, Unscoped, WITHDRAWN,
};
pub use session::{
    AuditReport, CHALLENGES_PER_ROUND, HostReport, PushReport, RefusalCounts, RoundReport, Scope,
    audit, drain_vault, fetch_only, host_for, pull, pull_scoped, push, push_placed, push_scoped,
    refresh, round, round_scoped,
};
pub use transport::{
    CHUNKS_ON_THE_WAY, IO_TIMEOUT, MOST_ON_THE_WAY, Offer, PEER_SESSION_BUDGET, PeerClient,
    PeerServer, PossessionTest, Refusal, SENDING_BUDGET,
};
pub use wire::{FrameReader, MAX_FRAME_LEN, WIRE_VERSION};
