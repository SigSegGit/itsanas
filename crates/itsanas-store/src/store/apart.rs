//! What the account held of a file before it went into a private folder: set
//! apart ([`crate::catalogue::apart`]), and destroyed here when a person says so.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use itsanas_crypto::{ChunkId, DeviceId};

use super::Store;
use crate::catalogue::apart::Seen;
use crate::vault::Vault;
use crate::version::VersionVector;
use crate::{Result, StoreError};

/// What this run knows of what is apart.
#[derive(Debug, Default)]
pub(crate) struct Apart {
    pub(crate) seen: Option<Seen>,
    /// Goes up each time something more is set apart.
    news: u64,
    /// The hosts that were told, at which of those.
    told: BTreeMap<DeviceId, u64>,
}

impl Store {
    pub(crate) fn apart_state(&self) -> MutexGuard<'_, Apart> {
        self.apart.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Delete `path` while it is still that `version`, `marker` written just
    /// before in the same turn: the delete is told by it from every other
    /// ([`crate::catalogue::private`]).
    pub(crate) fn remove_marked(
        &self,
        path: &str,
        version: &VersionVector,
        marker: &str,
    ) -> Result<bool> {
        crate::path::validate(path)?;
        let _guard = self.turn()?;
        let now = self.index.get_file(path)?;
        if now.is_none_or(|now| now.version != *version) {
            return Ok(false);
        }
        self.write_in_turn(marker, std::io::empty(), None)?;
        self.remove_here(path)
    }

    /// Whether `chunk` is of a file that went into a private folder, and of no
    /// other: served to nobody.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn is_apart(&self, chunk: &ChunkId) -> Result<bool> {
        self.index.is_apart(chunk)
    }

    pub(crate) fn any_apart(&self) -> Result<bool> {
        self.index.any_apart()
    }

    pub(crate) fn set_apart(&self, chunks: &[ChunkId], now: u64) -> Result<()> {
        let _guard = self.writing()?;
        if self.index.set_apart(chunks, now)? > 0 {
            self.apart_state().news += 1;
        }
        Ok(())
    }

    /// How many times something was set apart in this run.
    #[cfg(test)]
    pub(crate) fn times_set_apart(&self) -> u64 {
        self.apart_state().news
    }

    pub(crate) fn no_more_apart(&self, wanted: &BTreeSet<ChunkId>, now: u64) -> Result<()> {
        let _guard = self.writing()?;
        self.index.no_more_apart(
            &|chunk| wanted.contains(chunk),
            &|chunk| self.has_chunk(chunk),
            now,
        )
    }

    /// At most `most` of the chunks apart that `host` is recorded to hold and
    /// this machine has too: none, once it was told of all. One that is on
    /// hosts alone stays there: nothing else could bring it back.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn apart_with(&self, host: &DeviceId, most: usize) -> Result<Vec<ChunkId>> {
        let news = {
            let apart = self.apart_state();
            if apart.told.get(host) == Some(&apart.news) {
                return Ok(Vec::new());
            }
            apart.news
        };
        let mut found = Vec::new();
        let all: Vec<ChunkId> = self
            .index
            .all_apart()?
            .into_iter()
            .map(|(it, _)| it)
            .collect();
        for some in all.chunks(most.max(1)) {
            let theirs = self.with_record(some, host)?;
            found.extend(theirs.into_iter().filter(|one| self.has_chunk(one)));
            if found.len() >= most {
                found.truncate(most);
                return Ok(found);
            }
        }
        if found.is_empty() {
            self.apart_state().told.insert(*host, news);
        }
        Ok(found)
    }

    /// Destroy here, for good, what has been apart since `until` or before, but
    /// `needed` and what a protected delete keeps. The bytes given back. Asked by
    /// [`crate::catalogue::apart::destroy`], which knows what is needed.
    ///
    /// Only this machine's: what others hold is theirs to let go of. A machine
    /// that was away and still names one of these has it no more from here.
    ///
    /// # Errors
    ///
    /// When the store or the vault cannot be written.
    pub(crate) fn destroy_apart(
        &self,
        vault: &Vault,
        until: u64,
        needed: &BTreeSet<ChunkId>,
    ) -> Result<u64> {
        let _guard = self.writing()?;
        let protected = crate::deletion::protected_chunks(&self.root)
            .map_err(|error| StoreError::io(self.root.clone(), error))?;
        let mut doomed = Vec::new();
        for (chunk, since) in self.index.all_apart()? {
            let kept = since > until || protected.contains(&chunk) || needed.contains(&chunk);
            if !kept && self.index.is_apart(&chunk)? {
                doomed.push(chunk);
            }
        }
        let freed = self.blobs.destroy(&doomed)?;
        Ok(freed.saturating_add(vault.destroy_chunks(self.owner(), &doomed)?))
    }
}

/// Kept in a [`Store`].
pub(super) type Kept = Mutex<Apart>;
