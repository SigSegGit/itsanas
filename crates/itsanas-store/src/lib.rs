//! Local storage for ITSaNAS: chunking, sealed blobs, the index and the
//! operation log.
//!
//! This crate is the layer directly above [`itsanas_crypto`]. It turns a file
//! into content-defined chunks, seals each one, writes it to a
//! content-addressed directory, records what it did in a transactional index,
//! and appends a signed entry to the device's operation log so that peers who
//! were asleep can catch up later.
//!
//! # The shape of it
//!
//! ```text
//! write_file(path, bytes)
//!   ├── chunker    split on content, not offsets, so an edit is cheap
//!   ├── crypto     blind the address, seal the bytes
//!   ├── blob       write ciphertext to <root>/blobs/ab/cd/…
//!   ├── index      path → chunk list, chunk → refcount   (one transaction)
//!   └── oplog      pending entry, later sealed into a signed segment
//! ```
//!
//! # What a host learns
//!
//! Nothing that matters. A host receives sealed chunks addressed by blinded
//! identifiers and sealed log segments in signed envelopes. It can verify that
//! a segment is authentic and it can see roughly how much data exists and when
//! it moved. It cannot read a filename, a path, or a byte of content.
//!
//! # Example
//!
//! ```
//! use itsanas_crypto::{DeviceKeys, MasterSecret, UserKeys};
//! use itsanas_store::Store;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let directory = tempfile::tempdir()?;
//! let user = UserKeys::derive(&MasterSecret::from_bytes([7; 32]));
//! let device = DeviceKeys::generate()?;
//!
//! let store = Store::open(directory.path(), user, device)?;
//! store.write_file("notes/todo.txt", b"buy milk")?;
//!
//! assert_eq!(store.read_file("notes/todo.txt")?.unwrap(), b"buy milk");
//!
//! // Announce the change to peers.
//! let segment = store.flush_segment()?.expect("one pending write");
//! segment.verify_signature()?;
//! # Ok(())
//! # }
//! ```

pub mod albums;
pub mod always;
pub mod blob;
pub mod bursts;
pub mod catalogue;
pub mod chunker;
pub mod conflict;
pub mod copies;
pub mod countries;
mod database;
pub mod deletion;
pub mod duplicates;
pub mod error;
pub mod freed;
pub mod gallery;
pub mod holders;
pub mod index;
pub mod kinds;
pub mod local;
pub mod made;
pub mod oplog;
pub mod origins;
pub mod pack;
pub mod path;
mod path_record;
pub mod promises;
pub mod reliability;
pub mod rooms;
pub mod search;
pub mod sending;
pub mod sharing;
pub mod spares;
pub mod store;
pub mod summary;
pub mod traces;
pub mod trash;
pub mod vault;
pub mod version;
pub mod whole;

pub use database::broken_under;
#[cfg(any(test, feature = "testing"))]
pub use database::reads;
#[cfg(test)]
mod disk_bytes;

/// Commit `txn`, counted under test, so a test can say that a call which
/// changed nothing wrote nothing: an idle node's disk writes are its commits
/// (ROADMAP, "An idle node's disk writes"), whatever the rows say.
pub(crate) fn commit(txn: redb::WriteTransaction) -> Result<()> {
    #[cfg(test)]
    COMMITS.with(|count| count.set(count.get() + 1));
    txn.commit()?;
    Ok(())
}

#[cfg(test)]
thread_local! {
    static COMMITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Commits made on this thread so far ([`commit`]).
#[cfg(test)]
pub(crate) fn commits() -> u64 {
    COMMITS.with(std::cell::Cell::get)
}

/// How many machines a chunk should be on before it counts as safe.
///
/// Three, because two is one plus a coincidence: a chunk on two machines is one
/// failure away from a chunk on one, and nobody notices the first failure until
/// they need the second copy.
///
/// It lives here rather than in the command line, which is where it used to be,
/// because `Index::under_replicated` is what measures against it and a peer
/// deciding what to ask a neighbour to hold needs the same number. Two copies
/// of a constant is how two parts of one system come to disagree about what
/// safe means.
pub const REPLICATION_TARGET: usize = 3;

pub use blob::BlobStore;
pub use bursts::{Burst, bursts};
pub use catalogue::activity;
pub use catalogue::apart;
pub use catalogue::compared;
pub use catalogue::dating::date_known;
pub use catalogue::private;
pub use catalogue::rewind::{self, Changed, Rewind, changed_by, changed_since, go_back, named_by};
pub use catalogue::sample::sample;
pub use catalogue::taking_over::{TakenOver, take_over};
pub use catalogue::{
    Known, Leftovers, Presence, Renamed, Version, absent_count, bring_back_version, catalogue,
    chunks_for, chunks_for_all, entries_for, follow_always, follow_edits, keep_beside,
    keep_beside_many, keep_from_here, known_at, move_into, newest_content, remove_known,
    remove_known_many, rename_known, rename_over, settle_leftovers, unnamed_copies, versions,
};
pub use chunker::split_stream;
pub use chunker::{Chunk, ChunkerConfig, Chunks};
pub use duplicates::{Duplicate, duplicates, is_media};
pub use error::{Result, StoreError};
pub use holders::{AtRisk, AuditCursor, Coverage, HeldBy, Holder, HolderEvidence};
pub use index::{HolderOrderings, Index, now_unix};
pub use local::LocalState;
pub use oplog::{
    ChainRead, FileEntry, LogEntry, Operation, SegmentBody, SegmentEnvelope, Tombstone,
    validate_chain,
};
pub use origins::{Origin, OriginTotal, not_taken};
pub use reliability::{FAILURES_BEFORE_PAUSE, PROBATION_CEILING, Reliability};
pub use store::{
    Arriving, FolderCopy, GcReport, Going, IntegrityReport, Layout, MAX_FILE_SIZE, Place, Release,
    ReleaseReport, SEGMENT_FILL, Store, StoreStats, Unapplied, WriteBudget,
};
pub use vault::{DiskCheck, MAX_CHECK_BATCH, Stated, Vault, VaultStats};
pub use version::{CausalOrder, VersionVector};
