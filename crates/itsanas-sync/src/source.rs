//! Where a device gets chunks it does not have.
//!
//! The sync engine decides *what* should exist; this trait decides *where the
//! bytes come from*. Keeping the two apart is what lets the convergence tests
//! run without a network: the simulation implements this over an in-memory bag
//! of sealed chunks, and M4 will implement it over QUIC, with no change to the
//! merge logic in between.
//!
//! Every implementation deals exclusively in sealed bytes. A chunk source never
//! holds a key and never sees a plaintext, which is precisely what makes it
//! safe for the thing on the other end to be a stranger's machine.

use std::cell::RefCell;
use std::collections::BTreeSet;

use itsanas_crypto::{ChunkId, UserId};

use crate::error::Result;

/// Hears what a source had for each address: its sealed bytes, or nothing.
pub type Taken<'a> = dyn FnMut(&ChunkId, Option<Vec<u8>>) -> Result<()> + 'a;

/// Somewhere sealed chunks can be fetched from.
pub trait ChunkSource {
    /// Fetch the sealed bytes for `address`, belonging to `owner`.
    ///
    /// `Ok(None)` means "nowhere reachable has this right now", which is an
    /// ordinary and expected state — the device holding it is probably asleep.
    /// Reserve `Err` for a host that misbehaved.
    fn fetch(&self, owner: UserId, address: &ChunkId) -> Result<Option<Vec<u8>>>;

    /// [`Self::fetch`] for each of `addresses`, told to `taken` as they come.
    /// A source across a network asks for several before the first comes: one
    /// chunk a round trip is a megabyte a second on a phone's line.
    ///
    /// # Errors
    ///
    /// As [`Self::fetch`], or what `taken` fails with.
    fn fetch_each(
        &self,
        owner: UserId,
        addresses: &[ChunkId],
        taken: &mut Taken<'_>,
    ) -> Result<()> {
        for address in addresses {
            taken(address, self.fetch(owner, address)?)?;
        }
        Ok(())
    }

    /// Whether this device left `path` elsewhere on purpose: over its limit,
    /// or freed by its owner. A file not here is then not taken in, whatever
    /// the source could serve; one that is here still follows its edits.
    ///
    /// By path and not by chunk: an empty file has no chunk to decline, and
    /// one that shares its chunks with a kept file would be taken in anyway.
    fn leaves_out(&self, _path: &str) -> bool {
        false
    }
}

/// A source that has nothing.
///
/// Useful for exercising the deferred path: applying an operation whose chunks
/// are unavailable must leave local state untouched and ask to be retried,
/// rather than materialising a file whose content cannot be read.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptySource;

/// `inner`, asked at most once for each address in one application of
/// segments ([`crate::apply_replaying`]): whatever the first ask brought, a
/// second cannot bring more. Bytes that did not open under their address, or
/// nothing at all, are not asked for again for the next file that shares the
/// chunk; a host serving noise for a chunk many files share used to cost one
/// chunk-sized download per file per round (ROADMAP, the integrity pass's
/// residues).
pub(crate) struct AskedOnce<'a> {
    inner: &'a dyn ChunkSource,
    asked: RefCell<BTreeSet<ChunkId>>,
}

impl<'a> AskedOnce<'a> {
    pub(crate) fn new(inner: &'a dyn ChunkSource) -> Self {
        Self {
            inner,
            asked: RefCell::new(BTreeSet::new()),
        }
    }
}

impl ChunkSource for AskedOnce<'_> {
    fn fetch(&self, owner: UserId, address: &ChunkId) -> Result<Option<Vec<u8>>> {
        if !self.asked.borrow_mut().insert(*address) {
            return Ok(None);
        }
        self.inner.fetch(owner, address)
    }

    fn fetch_each(
        &self,
        owner: UserId,
        addresses: &[ChunkId],
        taken: &mut Taken<'_>,
    ) -> Result<()> {
        let mut asked = self.asked.borrow_mut();
        let (new, again): (Vec<ChunkId>, Vec<ChunkId>) = addresses
            .iter()
            .copied()
            .partition(|address| asked.insert(*address));
        drop(asked);
        self.inner.fetch_each(owner, &new, taken)?;
        again.iter().try_for_each(|address| taken(address, None))
    }

    fn leaves_out(&self, path: &str) -> bool {
        self.inner.leaves_out(path)
    }
}

impl ChunkSource for EmptySource {
    fn fetch(&self, _owner: UserId, _address: &ChunkId) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

impl<T: ChunkSource + ?Sized> ChunkSource for &T {
    fn fetch(&self, owner: UserId, address: &ChunkId) -> Result<Option<Vec<u8>>> {
        (**self).fetch(owner, address)
    }

    fn fetch_each(
        &self,
        owner: UserId,
        addresses: &[ChunkId],
        taken: &mut Taken<'_>,
    ) -> Result<()> {
        (**self).fetch_each(owner, addresses, taken)
    }

    fn leaves_out(&self, path: &str) -> bool {
        (**self).leaves_out(path)
    }
}
