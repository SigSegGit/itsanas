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

use std::collections::BTreeSet;

use itsanas_crypto::ChunkId;

use super::Store;
use crate::{
    conflict::{self, Standing},
    error::Result,
    index::{SetAside, now_unix},
    oplog::{FileEntry, Operation},
    version::{CausalOrder, VersionVector},
};

/// What a version that arrives at a path, made apart from the one there, needs
/// of its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Nothing: another has seen it, or its copy was edited or deleted since.
    Over,
    /// Nothing: what another version made here holds the same.
    Alike,
    /// Its content, for the path itself.
    Path,
    /// Its content, for the copy of this name.
    Copy(String),
}

impl Store {
    /// Note that `entry` lost `path` to another version made apart from it.
    ///
    /// # Errors
    ///
    /// When the index cannot be read or written.
    pub fn note_set_aside(&self, path: &str, entry: &FileEntry) -> Result<()> {
        let _guard = self.writing()?;
        let rows = self.index.set_aside(path)?.into_iter();
        let known = joined(rows.map(|row| row.entry).collect(), entry);
        let settled = self.drop_settled(path, &mut known.clone(), &known)?;
        self.keep_rows(path, &known, &settled)
    }

    /// `entry`, a version of `path` whose copy was edited or deleted, is about
    /// to be left out of a replay: note it when a version known here, made
    /// apart from it, holds the same. That one is over with it, and nothing
    /// else would ever say so to this machine.
    ///
    /// # Errors
    ///
    /// When the index cannot be read or written.
    pub fn note_over(&self, path: &str, entry: &FileEntry) -> Result<()> {
        let known = self.known_at(path, self.index.get_file(path)?.as_ref())?;
        let apart = |one: &FileEntry| one.version.compare(&entry.version);
        let same =
            |one: &FileEntry| conflict::alike(one, entry) && apart(one) == CausalOrder::Concurrent;
        if known.iter().any(same) {
            self.note_set_aside(path, entry)?;
        }
        Ok(())
    }

    /// The index as a version before 0.1.34 left it at `path`: nothing says
    /// which versions are settled.
    ///
    /// # Errors
    ///
    /// When the index cannot be written.
    #[doc(hidden)]
    pub fn forget_set_aside_for_testing(&self, path: &str) -> Result<()> {
        self.index.keep_set_aside(path, &[])
    }

    /// The files renamed here from the log alone ([`crate::follow_edits`]).
    pub(crate) fn renamed(&self) -> Result<Vec<(String, crate::index::Renamed)>> {
        self.index.renamed()
    }

    /// `known`, listed at `old` and not here, is about to be named `new`.
    pub(crate) fn note_renamed(&self, new: &str, old: &str, known: &FileEntry) -> Result<()> {
        self.index
            .note_renamed(new, &(old.to_owned(), known.clone()))
    }

    pub(crate) fn forget_renamed(&self, new: &[String]) -> Result<()> {
        if new.is_empty() {
            return Ok(());
        }
        self.index.forget_renamed(new)
    }

    /// The version what is written next at `path` comes after: the one here
    /// ([`Self::version_at`]) and those set aside from it. Their copies are put
    /// in the log first, unless an edit or a delete of the copy already is.
    ///
    /// The caller holds the store's turn, takes its own sequence number after
    /// this, and once its write is in the log says so to [`Self::came_after`]:
    /// one that failed is tried again after the same versions.
    pub(super) fn base_of_next(&self, path: &str) -> Result<VersionVector> {
        self.base_of_content(path, None)
    }

    /// [`Self::base_of_next`], for a write whose content has this hash and size.
    pub(super) fn base_of_content(
        &self,
        path: &str,
        content: Option<([u8; 32], u64)>,
    ) -> Result<VersionVector> {
        let seen = self.base_of_known(path)?;
        self.beside_unread(path, seen, content)
    }

    fn base_of_known(&self, path: &str) -> Result<VersionVector> {
        let mut seen = self.version_at(path)?;
        let rows = self.index.set_aside(path)?;
        if rows.is_empty() {
            return Ok(seen);
        }
        let before: Vec<_> = rows.into_iter().map(|row| row.entry).collect();
        let mut latest = unseen(&before);
        latest.retain(|one| !seen.dominates(&one.version));
        self.drop_settled(path, &mut latest, &before)?;
        let here = self.index.get_file(path)?;
        for entry in conflict::standing(&latest).map_or_else(Vec::new, Standing::into_files) {
            if here
                .as_ref()
                .is_some_and(|had| conflict::alike(had, &entry))
            {
                continue;
            }
            let operation = Operation::Upsert {
                path: sibling(path, &entry),
                entry,
            };
            self.announce(self.index.next_sequence()?, now_unix(), operation)?;
        }
        for one in &before {
            seen.merge(&one.version);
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
        let before = self.known_at(path, here.as_ref())?;
        let mut latest = unseen(&before);
        latest.retain(|one| version.compare(&one.version) != CausalOrder::After);
        let settled = self.drop_settled(path, &mut latest, &before)?;
        let known = [&latest[..], &settled].concat();
        let mut kept = BTreeSet::new();
        if here.is_some() || deleted {
            if let Some(standing) = conflict::standing(&latest) {
                kept.extend(standing.copies.iter().map(|copy| sibling(path, copy)));
                self.put_standing(path, (&known, &settled), &standing, &|_| false)?;
            } else {
                self.keep_rows(path, &settled, &settled)?;
            }
        } else {
            kept.extend(latest.iter().map(|one| sibling(path, one)));
            self.keep_rows(path, &known, &settled)?;
        }
        for one in &before {
            let copy = sibling(path, one);
            if !kept.contains(&copy)
                && !named(&copy)
                && self
                    .index
                    .get_file(&copy)?
                    .is_some_and(|held| conflict::is_made_of(&held.version, one, &before))
            {
                self.index.release_file(&copy)?;
            }
        }
        Ok(())
    }

    /// The paths `copy` may be the copy of: [`conflict::originals`], and of a
    /// name that was cut, those here that begin as it does.
    fn originals(&self, copy: &str) -> Result<BTreeSet<String>> {
        let mut paths: BTreeSet<String> = conflict::originals(copy).into_iter().collect();
        for start in conflict::cut_from(copy) {
            paths.extend(self.index.paths_under(start)?);
            paths.extend(self.index.set_aside_from(start)?);
        }
        paths.remove(copy);
        Ok(paths)
    }

    /// The file at `copy` was edited or deleted, at `version`: when it is the
    /// copy of a version that still has its first name here, or may have it
    /// back, that version is over there. It got the name once the one that had
    /// won it was deleted, before this was heard; nothing else would ever take
    /// it away. `version` is told and not looked up: a machine with a limit
    /// leaves the copy out, and has nothing of it.
    ///
    /// # Errors
    ///
    /// When the index cannot be read or written.
    pub fn end_first_name(&self, copy: &str, version: &VersionVector) -> Result<()> {
        for path in self.originals(copy)? {
            let _guard = self.writing()?;
            let here = self.index.get_file(&path)?;
            let known = self.known_at(&path, here.as_ref())?;
            let mut latest = unseen(&known);
            let before = latest.len();
            let settled =
                |one: &FileEntry| sibling(&path, one) == copy && is_past(version, one, &known);
            let over: Vec<_> = latest.iter().filter(|one| settled(one)).cloned().collect();
            let over = drop_alike(&mut latest, &over);
            if latest.len() == before {
                continue;
            }
            let known = [&latest[..], &over].concat();
            let Some(here) = here else {
                self.keep_rows(&path, &known, &over)?;
                continue;
            };
            if let Some(standing) = conflict::standing(&latest) {
                self.put_standing(&path, (&known, &over), &standing, &|_| false)?;
            } else {
                self.keep_rows(&path, &over, &over)?;
            }
            // Gone too when what takes the name is not on this disk yet.
            let stays = latest.iter().any(|one| conflict::alike(one, &here));
            if !stays && self.index.get_file(&path)?.as_ref() == Some(&here) {
                self.index.release_file(&path)?;
            }
        }
        Ok(())
    }

    /// Whether `file`, at `copy`, is a conflict copy as it was made, and
    /// `version` comes after the one it is named from: an edit or a delete of
    /// that copy. It is over then, though the content of others was found alike
    /// since and their versions merged into it, which `version` never heard of.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn copy_is_over(
        &self,
        copy: &str,
        file: &FileEntry,
        version: &VersionVector,
    ) -> Result<bool> {
        for path in self.originals(copy)? {
            let known = self.known_at(&path, self.index.get_file(&path)?.as_ref())?;
            let named_from =
                |one: &&FileEntry| conflict::alike(one, file) && sibling(&path, one) == copy;
            let mut from = known.iter().filter(named_from);
            if conflict::is_made_of(&file.version, file, &known)
                && from.any(|from| is_past(version, from, &known))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Where `remote` goes, which was made apart from the version at `path`.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn place_of(&self, path: &str, remote: &FileEntry) -> Result<Place> {
        let here = self.index.get_file(path)?;
        let before = self.known_at(path, here.as_ref())?;
        let mut latest = unseen(&joined(before.clone(), remote));
        self.drop_settled(path, &mut latest, &before)?;
        if !latest.iter().any(|one| one.version == remote.version) {
            return Ok(Place::Over);
        }
        let Some(standing) = conflict::standing(&latest) else {
            return Ok(Place::Over);
        };
        let is_remote = |file: &FileEntry| file.authorship() == remote.authorship();
        let place = if is_remote(&standing.at_path) {
            Place::Path
        } else if standing.copies.iter().any(is_remote) {
            let copy = sibling(path, remote);
            if self.version_at(&copy)?.dominates(&remote.version) {
                return Ok(Place::Alike);
            }
            Place::Copy(copy)
        } else {
            return Ok(Place::Alike);
        };
        let held = self.chunks_alike(path, here.as_ref(), &before, remote)?;
        Ok(if held.is_some() && place == Place::Path {
            Place::Alike
        } else {
            place
        })
    }

    /// Take `remote` in at `path`, beside the version that was there at `seen`
    /// and those set aside: each where [`conflict::standing`] puts it, but for
    /// the copies `leaves_out` names. Answers whether a file changed, or `None`
    /// when what is at the path is no longer `seen`.
    ///
    /// # Errors
    ///
    /// When the index cannot be read or written.
    pub fn take_beside(
        &self,
        path: &str,
        seen: &VersionVector,
        remote: &FileEntry,
        leaves_out: &dyn Fn(&str) -> bool,
    ) -> Result<Option<bool>> {
        crate::path::validate(path)?;
        let _guard = self.writing()?;
        if self.version_at(path)? != *seen {
            return Ok(None);
        }
        let here = self.index.get_file(path)?;
        let before = self.known_at(path, here.as_ref())?;
        let mut remote = remote.clone();
        if let Some(chunks) = self.chunks_alike(path, here.as_ref(), &before, &remote)? {
            remote.chunks = chunks;
        }
        let known = joined(before, &remote);
        let mut latest = unseen(&known);
        let settled = self.drop_settled(path, &mut latest, &known)?;
        let Some(standing) = conflict::standing(&latest) else {
            return Ok(Some(false));
        };
        self.put_standing(path, (&known, &settled), &standing, leaves_out)
            .map(Some)
    }

    /// The versions of `path` this device knows: those set aside, whether one
    /// that came since has seen them or not, and the one `here` unless it is
    /// made of some of them.
    fn known_at(&self, path: &str, here: Option<&FileEntry>) -> Result<Vec<FileEntry>> {
        let rows = self.index.set_aside(path)?.into_iter();
        let mut known: Vec<_> = rows.map(|row| row.entry).collect();
        if let Some(here) = here
            && !conflict::is_made_of(&here.version, here, &known)
        {
            known.push(here.clone());
        }
        Ok(known)
    }

    /// Leave out of `latest` each version whose copy was edited or deleted
    /// since, and those of the same content with it: whoever did it had that
    /// content before them, and settled it. A copy as it was made of `before`
    /// was not. Answers those left out.
    fn drop_settled(
        &self,
        path: &str,
        latest: &mut Vec<FileEntry>,
        before: &[FileEntry],
    ) -> Result<Vec<FileEntry>> {
        let rows = self.index.set_aside(path)?;
        let noted = |one: &FileEntry| {
            let settled = |row: &SetAside| row.is_settled() && row.entry.version == one.version;
            rows.iter().any(settled)
        };
        let mut over = Vec::new();
        for one in &*latest {
            if noted(one) || is_past(&self.version_at(&sibling(path, one))?, one, before) {
                over.push(one.clone());
            }
        }
        Ok(drop_alike(latest, &over))
    }

    /// The chunks of a file here of the same content as `remote`, all of them
    /// on this disk: cut otherwise, a content is still the same.
    fn chunks_alike(
        &self,
        path: &str,
        here: Option<&FileEntry>,
        latest: &[FileEntry],
        remote: &FileEntry,
    ) -> Result<Option<Vec<ChunkId>>> {
        let mut held: Vec<FileEntry> = here.cloned().into_iter().collect();
        for one in latest {
            held.extend(self.index.get_file(&sibling(path, one))?);
        }
        Ok(held
            .into_iter()
            .find(|file| conflict::alike(file, remote) && self.has_all_of(file))
            .map(|file| file.chunks))
    }

    fn has_all_of(&self, file: &FileEntry) -> bool {
        file.chunks.iter().all(|chunk| self.has_chunk(chunk))
    }

    /// Note `known` for `path`, those `settled` or noted so before as such.
    fn keep_rows(&self, path: &str, known: &[FileEntry], settled: &[FileEntry]) -> Result<()> {
        let had = self.index.set_aside(path)?;
        let noted = had.iter().filter(|row| row.is_settled());
        let settled: Vec<_> = noted.map(|row| &row.entry).chain(settled).collect();
        let row = |one: &FileEntry| {
            let mut row = SetAside::of(path, one);
            if settled.iter().any(|over| over.version == one.version) {
                row.copy.clear();
            }
            row
        };
        let rows: Vec<_> = known.iter().map(row).collect();
        if had == rows {
            return Ok(());
        }
        self.index.keep_set_aside(path, &rows)
    }

    /// Put each file of `standing`, worked out of `known` without those
    /// `settled`, where it goes, when its content is here. Answers whether a
    /// file appeared or changed.
    ///
    /// The versions are noted first, then the copies made, then the name
    /// changes hands: stopped in between, each is still somewhere, and the next
    /// replay finds the rest to do.
    fn put_standing(
        &self,
        path: &str,
        (known, settled): (&[FileEntry], &[FileEntry]),
        standing: &Standing,
        leaves_out: &dyn Fn(&str) -> bool,
    ) -> Result<bool> {
        let comes = self.has_all_of(&standing.at_path);
        let alone = |one: &FileEntry| comes && one.version == standing.at_path.version;
        let rows: Vec<_> = known.iter().filter(|one| !alone(one)).cloned().collect();
        self.keep_rows(path, &rows, settled)?;
        let mut changed = false;
        for file in &standing.copies {
            let copy = sibling(path, file);
            if self.version_at(&copy)? != file.version && !leaves_out(&copy) {
                changed |= self.put_held(&copy, file)?;
            }
        }
        if self.index.get_file(path)?.as_ref() != Some(&standing.at_path) {
            changed |= self.put_held(path, &standing.at_path)?;
        }
        Ok(changed)
    }

    /// Put `file` at `path` when its content is here; whether what one reads
    /// there changed.
    fn put_held(&self, path: &str, file: &FileEntry) -> Result<bool> {
        if !self.has_all_of(file) {
            return Ok(false);
        }
        let had = self.index.get_file(path)?;
        self.index.put_file(path, file)?;
        Ok(had.is_none_or(|had| !conflict::alike(&had, file)))
    }
}

/// Whether the copy of `one`, at `copy`, was edited or deleted since it was
/// made of `known`.
fn is_past(copy: &VersionVector, one: &FileEntry, known: &[FileEntry]) -> bool {
    copy.compare(&one.version) == CausalOrder::After && !conflict::is_made_of(copy, one, known)
}

/// Take out of `latest` those `over`, and those of the same content with them.
fn drop_alike(latest: &mut Vec<FileEntry>, over: &[FileEntry]) -> Vec<FileEntry> {
    let (gone, stay) = std::mem::take(latest)
        .into_iter()
        .partition(|one| over.iter().any(|gone| conflict::alike(gone, one)));
    *latest = stay;
    gone
}

/// The name of the copy of `file`, should `path` go to another.
fn sibling(path: &str, file: &FileEntry) -> String {
    let (author, sequence) = file.authorship();
    conflict::sibling_path(path, author, sequence)
}

/// `known` and `remote`, unless one of them has seen it.
fn joined(mut known: Vec<FileEntry>, remote: &FileEntry) -> Vec<FileEntry> {
    if !known
        .iter()
        .any(|one| one.version.dominates(&remote.version))
    {
        known.push(remote.clone());
    }
    known
}

/// Those of `known` no other of them has seen.
fn unseen(known: &[FileEntry]) -> Vec<FileEntry> {
    let seen = |one: &&FileEntry| {
        let after = |other: &FileEntry| other.version.compare(&one.version) == CausalOrder::After;
        !known.iter().any(after)
    };
    known.iter().filter(seen).cloned().collect()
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

    /// A copy whose name was cut is still known for the copy of its file: once
    /// edited, the version it was made of no longer has the file's own name.
    /// Sabotage: do not look for the files the cut name begins as.
    #[test]
    fn red_team_a_copy_whose_name_was_cut_is_known_for_its_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open_for_testing(
            dir.path(),
            UserKeys::derive(&MasterSecret::from_bytes([0xE7; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
            crate::ChunkerConfig::default(),
        )
        .expect("store");
        for path in ["notes.txt".to_owned(), format!("{}.txt", "n".repeat(250))] {
            let entry = store.write_file(&path, b"first").expect("write");
            let copy = sibling(&path, &entry);
            let edited = entry.version.advanced(entry.author, 99);
            store.end_first_name(&copy, &edited).expect("end");
            assert_eq!(store.stat(&path).expect("stat"), None, "{path}");
        }
    }
}
