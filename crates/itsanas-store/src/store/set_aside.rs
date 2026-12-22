//! What an edit or a delete says of a conflict it comes after.
//!
//! Two machines edited one file apart: every machine keeps one version at the
//! name and the other in a copy beside it ([`crate::conflict`]), worked out from
//! the two logs, with nothing written in any. The next edit was made over the
//! version at the name alone, so the other was as new as the edit and could
//! take the name back, over the edit or over a delete; and a machine that met
//! the logs later had no copy.
//!
//! So this device keeps, for each path, the versions it set aside. What it next
//! writes at the path comes after them too, and its log first names their
//! copies, which are files like any other from then on.

use super::Store;
use crate::{
    error::Result,
    index::{SetAside, now_unix},
    oplog::{FileEntry, Operation},
    version::{CausalOrder, VersionVector},
};

impl Store {
    /// Note that `entry` lost `path` to another version made apart from it.
    ///
    /// # Errors
    ///
    /// When the index cannot be read or written.
    pub fn note_set_aside(&self, path: &str, entry: &FileEntry) -> Result<()> {
        let _guard = self.writing()?;
        let mut rows = self.index.set_aside(path)?;
        if rows.iter().any(|row| row.entry.version == entry.version) {
            return Ok(());
        }
        rows.push(SetAside::of(path, entry));
        self.index.keep_set_aside(path, &rows)
    }

    /// The version what is written next at `path` comes after: the one here
    /// ([`Self::version_at`]) and those set aside from it. Their copies are put
    /// in the log first, unless an edit or a delete of the copy already is.
    ///
    /// The caller holds the store's turn, takes its own sequence number after
    /// this, and once its write is in the log says so to [`Self::came_after`]:
    /// one that failed is tried again after the same versions.
    pub(super) fn base_of_next(&self, path: &str) -> Result<VersionVector> {
        let mut seen = self.version_at(path)?;
        let rows = self.index.set_aside(path)?;
        for SetAside { copy, entry } in &rows {
            if seen.dominates(&entry.version) {
                continue;
            }
            seen.merge(&entry.version);
            if self.version_at(copy)?.compare(&entry.version) != CausalOrder::After {
                let operation = Operation::Upsert {
                    path: copy.clone(),
                    entry: entry.clone(),
                };
                self.announce(self.index.next_sequence()?, now_unix(), operation)?;
            }
        }
        Ok(seen)
    }

    /// What was written at `path` after [`Self::base_of_next`] is in the log:
    /// nothing is set aside from it any more.
    pub(super) fn came_after(&self, path: &str) -> Result<()> {
        if self.index.set_aside(path)?.is_empty() {
            return Ok(());
        }
        self.index.keep_set_aside(path, &[])
    }

    /// Something made at `version` was applied at `path`: put right the copies
    /// of what was set aside there, as they would be had everything come at
    /// once. The copy of a version it came after goes. Of what is left, the
    /// version that wins has the name: another than the one that lost to a
    /// version edited or, as `deleted` says of the one here, deleted since.
    ///
    /// A copy that `named` says a log holds is a file like any other, and so
    /// is one edited or deleted here: neither is touched.
    ///
    /// # Errors
    ///
    /// When the index cannot be read or written.
    pub fn settle_copies(
        &self,
        path: &str,
        version: &VersionVector,
        deleted: bool,
        named: impl Fn(&str) -> bool,
    ) -> Result<()> {
        if self.index.set_aside(path)?.is_empty() {
            return Ok(());
        }
        let _guard = self.writing()?;
        let here = self.index.get_file(path)?;
        let is_over = |row: &SetAside| {
            version.compare(&row.entry.version) == CausalOrder::After
                || here
                    .as_ref()
                    .is_some_and(|here| here.version == row.entry.version)
        };
        let before = self.index.set_aside(path)?;
        let (over, mut open): (Vec<_>, Vec<_>) = before.iter().cloned().partition(is_over);
        let untouched = |row: &SetAside| -> Result<bool> {
            let copy = self.index.get_file(&row.copy)?;
            Ok(!named(&row.copy) && copy.is_some_and(|copy| copy.version == row.entry.version))
        };
        for row in &over {
            if untouched(row)? {
                self.index.release_file(&row.copy)?;
            }
        }
        if let Some(at) = first_in_line(&open)
            && (here.is_some() || deleted)
            && here.as_ref().is_none_or(|here| wins(&open[at].entry, here))
            && untouched(&open[at])?
        {
            let next = open.swap_remove(at);
            if let Some(here) = here {
                let row = SetAside::of(path, &here);
                // Before the name changes hands: stopped in between, both are
                // here, and the next replay finds the conflict again.
                self.index.put_file(&row.copy, &here)?;
                open.push(row);
            }
            self.index.put_file(path, &next.entry)?;
            self.index.release_file(&next.copy)?;
        }
        if open == before {
            return Ok(());
        }
        self.index.keep_set_aside(path, &open)
    }
}

/// Whether `one` keeps the name over `other`, made apart from it.
fn wins(one: &FileEntry, other: &FileEntry) -> bool {
    crate::conflict::wins_original_path(one.authorship(), other.authorship())
}

/// Which of `rows` keeps the name when nothing else does.
fn first_in_line(rows: &[SetAside]) -> Option<usize> {
    (0..rows.len()).reduce(|best, at| {
        if wins(&rows[at].entry, &rows[best].entry) {
            at
        } else {
            best
        }
    })
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    use super::*;

    /// A delete that failed on the way (a full disk, a power cut) and is tried
    /// again still comes after the version set aside, or that one takes the
    /// name back over the delete. Sabotage: forget the versions as they are
    /// read.
    #[test]
    fn red_team_a_write_cut_short_still_comes_after_what_was_set_aside() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open_for_testing(
            dir.path(),
            UserKeys::derive(&MasterSecret::from_bytes([0xE7; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
            crate::ChunkerConfig::default(),
        )
        .expect("store");
        let here = store.write_file("notes.txt", b"here").expect("write");
        let other = DeviceKeys::from_seed(&SecretBytes::new([2; 32])).device_id();
        let lost = FileEntry {
            version: VersionVector::default().advanced(other, 1),
            author: other,
            ..here
        };
        store.note_set_aside("notes.txt", &lost).expect("note");

        store.base_of_next("notes.txt").expect("a write cut short");
        assert!(store.remove_file("notes.txt").expect("tried again"));
        let gone = store.tombstone("notes.txt").expect("read").expect("trace");
        assert!(
            gone.version.dominates(&lost.version),
            "the version set aside may take the name back over the delete"
        );
        assert_eq!(
            store.index.set_aside("notes.txt").expect("rows"),
            Vec::<SetAside>::new()
        );
    }
}
