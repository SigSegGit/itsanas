//! Letting go of content on a word given now, not on a record.
//!
//! [`Store::release`] reads what this machine wrote down of the others: a
//! record a few days old was enough. Three machines of one account, never on
//! together, each let go of the same file on the word of two that no longer
//! had it, and the last one took the last copy with it.
//!
//! So a chunk goes only when another machine has said, within [`HEARD_FOR`],
//! that it holds it. And no machine says so of what it is letting go of
//! itself, or two that ask each other at once would both hear yes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use itsanas_crypto::ChunkId;

use super::{Release, Store};
use crate::error::Result;

/// How long the word of a machine that it holds a chunk is good for.
pub const HEARD_FOR: Duration = Duration::from_secs(5 * 60);

/// The most chunks a word is kept of: 64 GB at the usual size. Past that a
/// file waits for a later round.
const MOST_HEARD: usize = 1 << 16;

#[derive(Debug, Default)]
pub(super) struct Word {
    heard: Mutex<BTreeMap<ChunkId, Instant>>,
    going: Mutex<BTreeSet<ChunkId>>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Chunks this machine answers it does not hold, for as long as this lives.
#[derive(Debug)]
pub struct Going<'a> {
    store: &'a Store,
    chunks: BTreeSet<ChunkId>,
}

impl Drop for Going<'_> {
    fn drop(&mut self) {
        held(&self.store.word.going).retain(|chunk| !self.chunks.contains(chunk));
    }
}

impl Store {
    /// This machine is about to let go of `chunks`: until what is returned is
    /// dropped, it tells nobody that it holds them. Before it asks anybody.
    #[must_use]
    pub fn letting_go(&self, chunks: BTreeSet<ChunkId>) -> Going<'_> {
        held(&self.word.going).extend(&chunks);
        Going {
            store: self,
            chunks,
        }
    }

    /// Whether [`Self::letting_go`] was said of `chunk`.
    #[must_use]
    pub fn is_letting_go(&self, chunk: &ChunkId) -> bool {
        held(&self.word.going).contains(chunk)
    }

    /// Another machine just said it holds `chunks`.
    pub fn heard_held(&self, chunks: impl IntoIterator<Item = ChunkId>) {
        let now = Instant::now();
        let mut heard = held(&self.word.heard);
        heard.retain(|_, at| at.elapsed() < HEARD_FOR);
        for chunk in chunks {
            if heard.len() < MOST_HEARD || heard.contains_key(&chunk) {
                heard.insert(chunk, now);
            }
        }
    }

    /// The chunks that would leave this machine with `path`, and of which no
    /// other machine has said lately that it holds them: what to ask. None when
    /// what is written down already refuses it, so nobody is asked for nothing.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn to_hear_of(&self, path: &str, now: u64) -> Result<Vec<ChunkId>> {
        let Some(entry) = self.index.get_file(path)? else {
            return Ok(Vec::new());
        };
        let going = self.going_with(&entry.chunks)?;
        for chunk in &going {
            if !crate::holders::enough(&self.index.holder_evidence(chunk, now)?) {
                return Ok(Vec::new());
            }
        }
        let heard = held(&self.word.heard);
        let lately = |chunk: &ChunkId| heard.get(chunk).is_some_and(|at| at.elapsed() < HEARD_FOR);
        Ok(going.into_iter().filter(|chunk| !lately(chunk)).collect())
    }

    /// The chunks no other file here holds.
    pub(super) fn going_with(&self, chunks: &[ChunkId]) -> Result<Vec<ChunkId>> {
        let mut own: BTreeMap<ChunkId, u64> = BTreeMap::new();
        for chunk in chunks {
            *own.entry(*chunk).or_default() += 1;
        }
        let mut going = Vec::new();
        for (chunk, own) in own {
            if self.index.reference_count(&chunk)? <= own {
                going.push(chunk);
            }
        }
        Ok(going)
    }

    /// [`Store::release`], once another machine has said within [`HEARD_FOR`]
    /// that it holds each chunk ([`Self::heard_held`]).
    ///
    /// # Errors
    ///
    /// As [`Store::release`].
    pub fn release_heard(&self, path: &str, now: u64) -> Result<Release> {
        if let Some(&chunk) = self.to_hear_of(path, now)?.first() {
            let evidence = self.index.holder_evidence(&chunk, now)?;
            return Ok(Release::NotSafeYet { chunk, evidence });
        }
        self.release(path, now)
    }
}
