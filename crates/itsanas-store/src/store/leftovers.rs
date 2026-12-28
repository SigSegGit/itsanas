//! What the store does of the copies no log names ([`crate::settle_leftovers`]).

use std::sync::atomic::Ordering;

use super::Store;
use crate::{
    conflict::{cut_from, originals},
    error::Result,
    index::now_unix,
    oplog::{FileEntry, Operation},
};

/// How often they are looked for: only a version before 0.1.34 made any.
const EVERY: u64 = 24 * 3600;
/// How soon again when the logs did not let one be judged.
const AGAIN: u64 = 3600;

impl Store {
    /// Whether it is time to look for them, as it is once after a start.
    pub(crate) fn leftovers_are_due(&self, now: u64) -> bool {
        let next = self.leftovers.load(Ordering::Relaxed);
        // A clock set back is no reason to wait for it.
        now >= next || next - now > EVERY
    }

    /// They were looked at, `all` of them or not.
    pub(crate) fn leftovers_seen(&self, now: u64, all: bool) {
        let wait = if all { EVERY } else { AGAIN };
        self.leftovers.store(now + wait, Ordering::Relaxed);
    }

    /// The files here that have the name of a conflict copy.
    pub(crate) fn copies_here(&self) -> Result<Vec<String>> {
        self.index.copies()
    }

    /// The paths `copy` may be the copy of, a name that was cut included.
    pub(crate) fn originals_of(&self, copy: &str) -> Result<Vec<String>> {
        let mut paths = originals(copy);
        for start in cut_from(copy) {
            paths.extend(self.index.paths_under(start)?);
        }
        paths.retain(|path| path != copy);
        Ok(paths)
    }

    /// Let go of the copies `over`, and put in the log those `alone`, each at
    /// the version it has: two machines that do so at once write the same.
    /// `None`, and nothing done, when `still` says the logs are no longer those
    /// they were judged by; a copy that changed since is left. How many of each
    /// were done.
    pub(crate) fn end_leftovers(
        &self,
        over: &[(String, FileEntry)],
        alone: Vec<(String, FileEntry)>,
        still: impl Fn() -> Result<bool>,
    ) -> Result<Option<(usize, usize)>> {
        let _guard = self.writing()?;
        if !still()? {
            return Ok(None);
        }
        let mut gone = Vec::new();
        for (copy, entry) in over {
            if self.index.get_file(copy)?.as_ref() == Some(entry) {
                gone.push(copy.as_str());
            }
        }
        if !gone.is_empty() {
            self.index.release_files(&gone)?;
            self.releases.fetch_add(1, Ordering::Release);
        }
        let mut named = 0;
        // Another disk writes under this machine's name: it says nothing now.
        if self.refuse_if_twin().is_err() {
            return Ok(Some((gone.len(), named)));
        }
        for (path, entry) in alone {
            let here = entry.chunks.iter().all(|chunk| self.has_chunk(chunk));
            if here && self.index.get_file(&path)?.as_ref() == Some(&entry) {
                let operation = Operation::Upsert { path, entry };
                self.announce(self.index.next_sequence()?, now_unix(), operation)?;
                named += 1;
            }
        }
        Ok(Some((gone.len(), named)))
    }
}
