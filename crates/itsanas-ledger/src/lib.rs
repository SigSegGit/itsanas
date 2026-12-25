//! What several coordinators agree on, and in which order.
//!
//! One coordinator answering a whole network is a machine that must never be
//! down and never be slow. Several can share the work if they agree on the few
//! facts whose *order* matters: who took a name first, whose a device is, how
//! often an invitation was used, and who owes what to whom. This crate is that
//! agreement and nothing else: no socket, no disk, no clock of its own.
//!
//! - [`seats`]: who takes part, and how many of them make a decision.
//! - [`block`]: the chain. A block names the one before it and carries the
//!   signatures of the seats that agreed on it, so whoever knows the seats can
//!   check a fact without believing the coordinator that shows it.
//! - [`engine`]: how the seats agree on the next block, whatever is lost,
//!   late or said twice on the way.
//! - [`book`]: the accounts of rented room: what was put in, what is set
//!   aside for a lease, what a period cost.
//!
//! A fact is opaque bytes here. What it says, and whether it may be said, is
//! the coordinator's to judge ([`engine::Judge`]).

pub mod block;
pub mod book;
pub mod engine;
pub mod seats;

pub use block::{Block, Hash, Header, Proof, Seal, fact_id};
pub use itsanas_placement::Country;

pub use book::{Book, BookError, By, Entry, Micro, Rows, SignedEntry, Terms};
pub use engine::{Engine, Judge, Message, Out, Vow};
pub use seats::{Seat, Seats, Trust};

/// Why something was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub &'static str);
