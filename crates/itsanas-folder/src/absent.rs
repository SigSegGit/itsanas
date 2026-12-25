//! Files absent on purpose: freed on this machine, or waiting in a trash.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use itsanas_store::{LocalState, Store, deletion, freed, trash};

use crate::{Folder, FolderError, Result, disk::Seen, scan};

/// The files whose marker, written in this folder, left the trash's directory:
/// somebody moved it out by hand. A marker carries the file's name and nothing
/// in it, so what they hold is an empty file.
pub(crate) fn taken_out(
    on_disk: &BTreeMap<String, scan::DiskFile>,
    ledger: &[(String, LocalState)],
) -> BTreeSet<String> {
    ledger
        .iter()
        .filter(|(marker, _)| !on_disk.contains_key(marker))
        .filter_map(|(marker, _)| deletion::parse_marker(marker))
        .map(|trashed| trashed.path)
        .collect()
}

impl Folder {
    /// Free `path` on this machine: its plain copy leaves this folder, the account
    /// keeps it, and later passes leave it absent instead of reading a delete.
    /// Only a file this folder holds as the account does: freeing an edit not yet
    /// imported would lose it.
    ///
    /// The record is written before the ledger is cleared and the file removed,
    /// so a crash between the steps leaves a file that syncs, never a delete.
    ///
    /// # Errors
    ///
    /// [`FolderError::NotSynced`] when the file is absent or differs from the
    /// account's version; an I/O or store error when a step cannot be written.
    pub fn free(&self, store: &Store, path: &str) -> Result<()> {
        let real = scan::to_filesystem(&self.root, path)?;
        let ledger = store.local_state(path)?.map(|state| state.content_hash);
        let (seen, disk) = Self::hash_on_disk(&real, None, true)?.unzip();
        let held = store.stat(path)?.map(|entry| entry.content_hash);
        // Looked at again: reading a film takes long enough to save it.
        if disk.is_none() || disk != held || disk != ledger || Seen::at(&real)? != seen {
            return Err(FolderError::NotSynced(path.to_owned()));
        }
        freed::add(store.root(), path).map_err(|error| FolderError::io(real.clone(), error))?;
        store.clear_local_state(path)?;
        std::fs::remove_file(&real).map_err(|error| FolderError::io(real, error))
    }

    /// Keep `path` on this machine again: the next pass writes the account's
    /// version into the folder. False when it was not freed here.
    ///
    /// # Errors
    ///
    /// When the record cannot be written.
    pub fn keep_here(store: &Store, path: &str) -> Result<bool> {
        if !freed::list(store.root()).contains(path) {
            return Ok(false);
        }
        freed::take_out(store.root(), path).map_err(|error| FolderError::io(path, error))?;
        Ok(true)
    }

    /// A trashed path found on disk again: out of the trash, and the ledger set to
    /// the version that was deleted, so what is on disk now reads as an edit of
    /// it rather than a conflict with it. The time is left at zero so the file
    /// is hashed, never trusted on its size.
    pub(crate) fn put_back(store: &Store, path: &str) -> Result<()> {
        trash::take_out(store.root(), path).map_err(|error| FolderError::io(path, error))?;
        if let Some(entry) = store.stat(path)? {
            store.set_local_state(
                path,
                &LocalState {
                    size: entry.size,
                    modified_unix: 0,
                    content_hash: entry.content_hash,
                },
            )?;
        }
        Ok(())
    }

    /// A path in this machine's trash: true when this pass has nothing more to do
    /// with it. Gone from disk, it stays gone. As the ledger last saw it, it was
    /// deleted by a command or the page, which do not touch this folder: the
    /// plain copy goes too. Otherwise a person put it back by hand.
    pub(crate) fn still_to_go(&self, store: &Store, path: &str, deep: bool) -> Result<bool> {
        let real = scan::to_filesystem(&self.root, path)?;
        let ledger = store.local_state(path)?;
        let Some((seen, disk)) = Self::hash_on_disk(&real, ledger.as_ref(), deep)? else {
            return Ok(true);
        };
        if ledger.is_none_or(|state| state.content_hash != disk) {
            return Ok(false);
        }
        if self.delete_from_disk(&real, Some(seen))? {
            store.clear_local_state(path)?;
        }
        Ok(true)
    }

    /// A path freed on this machine: true when this pass has nothing more to do
    /// with it. A ledger entry left says its plain copy is still to go: it was
    /// deleted here only, from the page or a command, which do not touch this
    /// folder ([`trash::delete`]). Changed since, or with no entry, a person
    /// put it back by hand: it is a file here again, and syncs.
    pub(crate) fn freed_here(&self, store: &Store, path: &str, deep: bool) -> Result<bool> {
        let real = scan::to_filesystem(&self.root, path)?;
        let ledger = store.local_state(path)?;
        let disk = Self::hash_on_disk(&real, ledger.as_ref(), deep)?;
        if let Some((_, disk)) = disk
            && ledger.is_none_or(|state| state.content_hash != disk)
        {
            freed::take_out(store.root(), path)
                .map_err(|error| FolderError::io(real.clone(), error))?;
            return Ok(false);
        }
        if let Some((seen, _)) = disk
            && !self.delete_from_disk(&real, Some(seen))?
        {
            // Written to just now: the next pass looks again.
            return Ok(true);
        }
        // Even when the copy was gone already: kept here again later, an entry
        // left behind would read its absence as a delete.
        if ledger.is_some() {
            store.clear_local_state(path)?;
        }
        Ok(true)
    }

    /// A path in the account's trash: true when this pass has nothing more to
    /// do with it. Gone from disk, it stays gone. On disk as the ledger last
    /// saw it, the trash was emptied of it elsewhere: the plain copy goes, and
    /// the ledger with it, so its absence is never read as a delete. On disk
    /// changed, a person put it back by hand: out of the trash, and it syncs.
    /// Empty and among `taken_out`, it is the marker they put back: the empty
    /// file goes, and the account's own version is written in its place.
    pub(crate) fn trashed_in_account(
        &self,
        store: &Store,
        path: &str,
        deep: bool,
        taken_out: &BTreeSet<String>,
    ) -> Result<bool> {
        let real = scan::to_filesystem(&self.root, path)?;
        let ledger = store.local_state(path)?;
        let Some((seen, disk)) = Self::hash_on_disk(&real, ledger.as_ref(), deep)? else {
            return Ok(true);
        };
        if ledger.is_some_and(|state| state.content_hash == disk) {
            if self.delete_from_disk(&real, Some(seen))? {
                store.clear_local_state(path)?;
            }
            return Ok(true);
        }
        if seen.len() == 0 && taken_out.contains(path) {
            if !self.delete_from_disk(&real, Some(seen))? {
                return Ok(true);
            }
            store.clear_local_state(path)?;
            deletion::restore_shared_known(store, path)?;
            return Ok(false);
        }
        deletion::restore_shared_known(store, path)?;
        Self::put_back(store, path)?;
        Ok(false)
    }

    /// A file the person deleted from disk, by this machine's `rules`
    /// ([`deletion::rules_known_here`]): into the account's trash, waiting here
    /// for a confirmation, gone from this machine only, or out of the store at
    /// once.
    pub(crate) fn trash_or_remove(
        store: &Store,
        path: &str,
        real: &Path,
        rules: &deletion::Rules,
    ) -> Result<()> {
        let now = itsanas_store::now_unix();
        let off = trash::days(store.root()) == 0;
        match rules.mode {
            deletion::Mode::Direct if rules.ask_auth && !off => {
                trash::put(store, path, now, trash::MAX_DAYS)
                    .map_err(|error| FolderError::io(real.to_owned(), error))?;
                // Found on disk again, it was put back by hand ([`Self::still_to_go`]).
                Ok(store.clear_local_state(path)?)
            }
            _ if off || rules.mode == deletion::Mode::Direct => {
                store.remove_file(path)?;
                Ok(())
            }
            deletion::Mode::Local => freed::add(store.root(), path)
                .map_err(|error| FolderError::io(real.to_owned(), error)),
            deletion::Mode::Trash | deletion::Mode::Direct => {
                deletion::trash_shared(store, path, now, rules.days)?;
                Ok(())
            }
        }
    }
}
