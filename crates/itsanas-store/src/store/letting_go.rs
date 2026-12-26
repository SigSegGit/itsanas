//! Letting go of content on a word given now, not on a record.
//!
//! [`Store::release`] reads what this machine wrote down of the others: a
//! record a few days old was enough. Three machines of one account, never on
//! together, each let go of the same file on the word of two that no longer
//! had it, and the last one took the last copy with it.
//!
//! So what rests on the account's own machines goes only when one of them says
//! it holds it while this one is letting go ([`Going`]), and no machine says so
//! of what it is letting go of itself: two that ask each other at once both
//! hear no. The machines of other accounts let go of nothing this way, so what
//! two of them proved they hold goes on the record, as it did.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use itsanas_crypto::ChunkId;

use super::{Release, Store};
use crate::error::Result;

/// The chunks being let go of now, and by how many at once.
#[derive(Debug, Default)]
pub(super) struct Leaving(Mutex<BTreeMap<ChunkId, usize>>);

impl Leaving {
    fn held(&self) -> MutexGuard<'_, BTreeMap<ChunkId, usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Files this machine is about to let go of. For as long as this lives it tells
/// nobody that it holds their chunks, and what it hears of them is good.
#[derive(Debug)]
pub struct Going<'a> {
    store: &'a Store,
    now: u64,
    /// The chunks that would leave this disk.
    chunks: BTreeSet<ChunkId>,
    /// Those of them no word was given of yet, and that need one.
    to_hear: BTreeSet<ChunkId>,
}

impl Drop for Going<'_> {
    fn drop(&mut self) {
        let mut leaving = self.store.leaving.held();
        for chunk in &self.chunks {
            if let Some(times) = leaving.get_mut(chunk) {
                *times -= 1;
                if *times == 0 {
                    leaving.remove(chunk);
                }
            }
        }
    }
}

impl Going<'_> {
    /// What to ask another machine of the account whether it holds.
    #[must_use]
    pub fn to_hear(&self) -> Vec<ChunkId> {
        self.to_hear.iter().copied().collect()
    }

    /// A machine of the account just said it holds `chunks`.
    pub fn heard<'c>(&mut self, chunks: impl IntoIterator<Item = &'c ChunkId>) {
        for chunk in chunks {
            self.to_hear.remove(chunk);
        }
    }

    /// [`Store::release`], for one of the files named to [`Store::letting_go`],
    /// once what it takes was heard.
    ///
    /// # Errors
    ///
    /// As [`Store::release`].
    pub fn release(&self, path: &str) -> Result<Release> {
        let store = self.store;
        let entry = store.index.get_file(path)?;
        for chunk in store.going_with(&entry.map_or_else(Vec::new, |entry| entry.chunks))? {
            // Not among them: another file held it when this began.
            if self.to_hear.contains(&chunk) || !self.chunks.contains(&chunk) {
                let evidence = store.index.holder_evidence(&chunk, self.now)?;
                return Ok(Release::NotSafeYet { chunk, evidence });
            }
        }
        store.release(path, self.now)
    }
}

impl Store {
    /// This machine is about to let go of `paths`, those of them whose copies
    /// elsewhere are written down as proved: the others would be refused
    /// whatever anybody said, and nobody is asked for nothing.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn letting_go<'p>(
        &self,
        paths: impl IntoIterator<Item = &'p str>,
        now: u64,
    ) -> Result<Going<'_>> {
        let (mut chunks, mut to_hear) = (BTreeSet::new(), BTreeSet::new());
        'files: for path in paths {
            let Some(entry) = self.index.get_file(path)? else {
                continue;
            };
            let going = self.going_with(&entry.chunks)?;
            let mut asked = Vec::new();
            for chunk in &going {
                let evidence = self.index.holder_evidence(chunk, now)?;
                if !crate::holders::enough(&evidence) {
                    continue 'files;
                }
                if evidence.apart < crate::holders::SAFE_TO_RELEASE {
                    asked.push(*chunk);
                }
            }
            to_hear.extend(asked);
            chunks.extend(going);
        }
        let mut leaving = self.leaving.held();
        for chunk in &chunks {
            *leaving.entry(*chunk).or_default() += 1;
        }
        drop(leaving);
        Ok(Going {
            store: self,
            now,
            chunks,
            to_hear,
        })
    }

    /// Whether this machine is letting go of `chunk` now ([`Self::letting_go`]).
    #[must_use]
    pub fn is_letting_go(&self, chunk: &ChunkId) -> bool {
        self.leaving.held().contains_key(chunk)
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
}
