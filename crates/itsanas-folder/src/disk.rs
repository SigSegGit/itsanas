//! Reading the disk and writing it: hashing, importing, exporting atomically,
//! deleting, and keeping both sides of a conflict.

use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use itsanas_store::{LocalState, Store};

use crate::steady::Steady;
use crate::{Folder, FolderError, Result, STAGING_DIR, scan};

/// A file's size and date at one look: another look that differs says somebody
/// wrote to it in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    len: u64,
    modified: Option<SystemTime>,
}

/// Mark `file`, not written yet, as Windows marks what came from elsewhere when
/// `path` is in a folder another account shares: a program in it is asked about
/// before it runs. A disk that has no such marks goes without.
fn mark_received(path: &str, file: &Path) {
    let received = path.split('/').next() == Some(itsanas_store::sharing::SHARED_WITH_ME);
    if cfg!(windows) && received {
        let mut mark = file.as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        let _ = std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

impl Seen {
    fn of(metadata: &std::fs::Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }

    /// What is at `real` now; `None` when there is no file. A symlink is not a
    /// file as far as this folder is concerned: following one could reach
    /// anywhere on the disk.
    pub(crate) fn at(real: &Path) -> Result<Option<Self>> {
        match std::fs::symlink_metadata(real) {
            Ok(metadata) if metadata.is_symlink() || metadata.is_dir() => Ok(None),
            Ok(metadata) => Ok(Some(Self::of(&metadata))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            // Under what is a file now, where a folder was.
            Err(error) if error.kind() == std::io::ErrorKind::NotADirectory => Ok(None),
            Err(error) => Err(FolderError::io(real.to_owned(), error)),
        }
    }

    pub(crate) const fn len(&self) -> u64 {
        self.len
    }

    fn modified_unix(&self) -> u64 {
        self.modified
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_secs())
    }
}

impl Folder {
    /// A file on disk as it was before it was read, with its content hash, or
    /// `None` if it is not there.
    ///
    /// Uses the ledger's size and modification time as a pre-filter unless
    /// `deep` is set, because re-hashing a large folder on every pass would
    /// make watching it unusable.
    pub(crate) fn hash_on_disk(
        real: &Path,
        ledger: Option<&LocalState>,
        deep: bool,
    ) -> Result<Option<(Seen, [u8; 32])>> {
        match Seen::at(real)? {
            Some(seen) => Self::hash_seen(real, seen, ledger, deep).map(Some),
            None => Ok(None),
        }
    }

    /// [`Self::hash_on_disk`] of a file found as `seen` just before.
    pub(crate) fn hash_seen(
        real: &Path,
        seen: Seen,
        ledger: Option<&LocalState>,
        deep: bool,
    ) -> Result<(Seen, [u8; 32])> {
        if !deep
            && let Some(ledger) = ledger
            && ledger.probably_matches(seen.len, seen.modified_unix())
        {
            return Ok((seen, ledger.content_hash));
        }

        // Streamed, not slurped: a deep scan over a folder of videos would
        // otherwise read each one entirely into memory just to hash it.
        let file =
            std::fs::File::open(real).map_err(|error| FolderError::io(real.to_owned(), error))?;

        let mut hasher = blake3::Hasher::new();
        hasher
            .update_reader(file)
            .map_err(|error| FolderError::io(real.to_owned(), error))?;

        Ok((seen, *hasher.finalize().as_bytes()))
    }

    /// Take `real` into the store as `path`. False, with nothing taken, when
    /// the file changed while it was read: something is still writing it.
    pub(crate) fn import(store: &Store, path: &str, real: &Path) -> Result<bool> {
        let file =
            std::fs::File::open(real).map_err(|error| FolderError::io(real.to_owned(), error))?;

        // Asked before a byte is read. `write_stream` refuses too, but only as
        // the bytes go past, and a folder pass retries a refused file every
        // round: without this, each round re-reads and re-seals the part of it
        // that fits before throwing that work away.
        let opened = file
            .metadata()
            .map_err(|error| FolderError::io(real.to_owned(), error))?;
        store.check_room(path, opened.len())?;

        let steady = Steady::new(std::io::BufReader::new(file), real, &opened);
        let moved = steady.moved();
        // As old as it is, not as old as its import: a library copied in was all
        // of today in the gallery, on every machine.
        let made = Some(Seen::of(&opened).modified_unix());
        match store.write_stream_dated(path, steady, made) {
            Ok(entry) => {
                // As it was when opened, which `Steady` found it still was at
                // the end: an edit made since is not this content.
                Self::record(store, path, Seen::of(&opened), entry.content_hash)?;
                Ok(true)
            }
            // A file still being written (a database dumped, a large copy)
            // read half-way was a version of it that never existed, sent to
            // every machine until the next pass replaced it, and the only one
            // left if this machine went first. Nothing of it is recorded: the
            // error comes before `write_stream` writes its entry.
            Err(_) if moved.get() => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Write a file out of the store, streamed and atomically.
    ///
    /// Two properties, both load-bearing:
    ///
    /// * **Streamed.** One chunk at a time, so exporting a 6 GB video costs a
    ///   quarter of a megabyte rather than 6 GB.
    /// * **Atomic.** `read_stream` can only verify the whole-file hash once the
    ///   last byte has gone past, so bytes reach the staging file *before* they
    ///   are known to be correct. If verification fails the staging file is
    ///   discarded and the destination is never touched. Writing straight to
    ///   the destination would leave corrupt content in place, and the next
    ///   scan would hash it, import it as a genuine edit, and replicate the
    ///   corruption to every other machine.
    ///
    /// `wanted` is the version this was decided on, and `seen` what was at
    /// `real` then. False, with nothing written, when either is no longer so:
    /// the file was saved while its replacement was read from the store, which
    /// takes minutes for a film, or the account moved on. The next pass
    /// decides again, on what is there.
    pub(crate) fn export(
        &self,
        store: &Store,
        path: &str,
        real: &Path,
        wanted: [u8; 32],
        seen: Option<Seen>,
    ) -> Result<bool> {
        let named_in = make_parents(real)?;

        let temporary = self.staging_path()?;
        let file = std::fs::File::create(&temporary)
            .map_err(|error| FolderError::io(temporary.clone(), error))?;

        mark_received(path, &temporary);

        let produced = {
            let mut writer = std::io::BufWriter::new(&file);
            store.read_stream(path, &mut writer)
        };

        let produced = match produced {
            Ok(produced) => produced,
            Err(error) => {
                // Corrupt or incomplete. The destination keeps whatever it had.
                drop(file);
                let _ = std::fs::remove_file(&temporary);
                return Err(error.into());
            }
        };

        // Durable before it is visible: a crash after the rename must not
        // expose a file whose bytes never reached the disk.
        file.sync_all()
            .map_err(|error| FolderError::io(temporary.clone(), error))?;
        let written = file
            .metadata()
            .map_err(|error| FolderError::io(temporary.clone(), error))?;
        drop(file);

        let current = produced
            && store
                .stat(path)?
                .is_some_and(|entry| entry.content_hash == wanted);
        if !current || Seen::at(real)? != seen {
            let _ = std::fs::remove_file(&temporary);
            return Ok(false);
        }

        std::fs::rename(&temporary, real).map_err(|error| {
            let _ = std::fs::remove_file(&temporary);
            FolderError::io(real.to_owned(), error)
        })?;
        // And its name before the ledger says it is here: a power cut that kept
        // the one and not the other read as a delete made by the person, which
        // every machine then followed.
        settle_names(&named_in)?;

        Self::record(store, path, Seen::of(&written), wanted)?;
        Ok(true)
    }

    /// Remove what a pass that was cut short, by a crash or a power cut, left
    /// of a file it was writing. A name of this process is kept: a desk's
    /// button opens the folder while the daemon's loop may be writing to it.
    pub(crate) fn sweep_staging(staging: &Path) {
        let ours = format!("{}-", std::process::id());
        for entry in std::fs::read_dir(staging).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_file())
                && !entry.file_name().to_string_lossy().starts_with(&ours)
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// A unique name in the staging directory.
    ///
    /// Process id and a counter rather than the content hash, because with
    /// streaming the hash is not known until the bytes have already been
    /// written. Two processes against one folder would be a mistake anyway —
    /// the index lock prevents it — but the process id costs nothing and makes
    /// a leftover traceable.
    fn staging_path(&self) -> Result<PathBuf> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);

        let staging = self.root.join(STAGING_DIR);
        std::fs::create_dir_all(&staging)
            .map_err(|error| FolderError::io(staging.clone(), error))?;

        Ok(staging.join(format!(
            "{}-{}.part",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        )))
    }

    /// Copy a file within the folder without materialising it.
    fn copy_aside(&self, from: &Path, to: &Path) -> Result<()> {
        let named_in = make_parents(to)?;

        let temporary = self.staging_path()?;
        std::fs::copy(from, &temporary).map_err(|error| {
            let _ = std::fs::remove_file(&temporary);
            FolderError::io(from.to_owned(), error)
        })?;
        // The original is overwritten next: this is the only copy of it. One
        // copied read-only cannot be opened to be synced, on Windows.
        if let Ok(copy) = std::fs::OpenOptions::new().write(true).open(&temporary) {
            copy.sync_all()
                .map_err(|error| FolderError::io(temporary.clone(), error))?;
        }

        std::fs::rename(&temporary, to).map_err(|error| {
            let _ = std::fs::remove_file(&temporary);
            FolderError::io(to.to_owned(), error)
        })?;
        settle_names(&named_in)
    }

    /// Delete the plain copy that was decided on when it was `seen`. False,
    /// with nothing deleted, when it was written to since.
    pub(crate) fn delete_from_disk(&self, real: &Path, seen: Option<Seen>) -> Result<bool> {
        if Seen::at(real)? != seen {
            return Ok(false);
        }
        match std::fs::remove_file(real) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(error) => return Err(FolderError::io(real.to_owned(), error)),
        }

        self.prune_empty_parents(real);
        Ok(true)
    }

    /// Remove directories left empty by a deletion, up to but never including
    /// the folder root.
    ///
    /// Without this, deleting the last file from a deep tree leaves the tree
    /// behind on every machine forever, and the folder slowly fills with empty
    /// directories nobody put there.
    fn prune_empty_parents(&self, real: &Path) {
        let mut current = real.parent().map(Path::to_path_buf);

        while let Some(directory) = current {
            if directory == self.root || !directory.starts_with(&self.root) {
                return;
            }
            // Fails harmlessly if the directory is not empty, which is the
            // common case and the reason there is no emptiness check first.
            if std::fs::remove_dir(&directory).is_err() {
                return;
            }
            current = directory.parent().map(Path::to_path_buf);
        }
    }

    /// Move the local version aside and write the store's version out.
    ///
    /// Both survive. The local one is renamed rather than overwritten, because
    /// the alternative is destroying work somebody did on this machine — the
    /// exact thing this project refuses to do anywhere else.
    ///
    /// The copy's name, and whether the store's version took its place: not
    /// when the file was saved again meanwhile ([`Self::export`]).
    pub(crate) fn keep_both(
        &self,
        store: &Store,
        path: &str,
        real: &Path,
        disk: Option<(Seen, [u8; 32])>,
        wanted: [u8; 32],
    ) -> Result<(String, bool)> {
        let (seen, hash) = disk.ok_or_else(|| {
            FolderError::io(
                real.to_owned(),
                std::io::Error::other("a conflict was reported for a file that is not on disk"),
            )
        })?;

        // Named by content, so the same conflict resolved twice produces the
        // same name instead of a second copy.
        let marker = format!("local-{}", blake3::Hash::from(hash).to_hex().split_at(12).0);
        let sibling = itsanas_sync_naming::with_marker(path, &marker);
        let sibling_real = scan::to_filesystem(&self.root, &sibling)?;

        // Copy on disk first, then import from the copy. Both steps stream, so
        // a conflict on a large file does not need the file in memory — and
        // the original stays untouched until the copy has landed.
        self.copy_aside(real, &sibling_real)?;
        if !Self::import(store, &sibling, &sibling_real)? {
            return Err(FolderError::io(
                sibling_real,
                std::io::Error::other("the copy kept aside changed while it was read"),
            ));
        }

        // Now the incoming version takes the original path.
        let took = self.export(store, path, real, wanted, Some(seen))?;

        Ok((sibling, took))
    }

    /// Record what this pass read or wrote, so the next one does not re-examine
    /// it. `seen` is the look that goes with `hash`, never a new one: an edit
    /// made since would be recorded as already known, and overwritten later.
    pub(crate) fn record(store: &Store, path: &str, seen: Seen, hash: [u8; 32]) -> Result<()> {
        store.set_local_state(
            path,
            &LocalState {
                size: seen.len,
                modified_unix: seen.modified_unix(),
                content_hash: hash,
            },
        )?;
        Ok(())
    }
}

/// Sibling naming, borrowed from the sync engine so the rules cannot drift.
mod itsanas_sync_naming {
    pub use itsanas_sync::conflict::with_marker;
}

/// Make the folders `real` is in: those a new name was written to, the nearest
/// first.
fn make_parents(real: &Path) -> Result<Vec<PathBuf>> {
    let Some(parent) = real.parent() else {
        return Ok(Vec::new());
    };
    let mut named_in = Vec::new();
    for folder in parent.ancestors() {
        named_in.push(folder.to_owned());
        if folder.is_dir() {
            break;
        }
    }
    std::fs::create_dir_all(parent).map_err(|error| FolderError::io(parent.to_owned(), error))?;
    Ok(named_in)
}

/// Have the disk hold the names in each of `folders`.
fn settle_names(folders: &[PathBuf]) -> Result<()> {
    for folder in folders {
        itsanas_store::whole::settle_names(folder)
            .map_err(|error| FolderError::io(folder.clone(), error))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
    use itsanas_store::ChunkerConfig;

    fn fixture() -> (tempfile::TempDir, Store, Folder, PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
            ChunkerConfig::default(),
        )
        .expect("store");
        let folder = Folder::open(dir.path().join("folder")).expect("folder");
        let real = folder.root().join("notes.txt");
        (dir, store, folder, real)
    }

    /// Exporting a film takes minutes. A save made meanwhile was replaced by
    /// the version read from the store, with no copy kept; so was one made
    /// while its deletion was decided. The file stays, and the next pass keeps
    /// both. Sabotage: drop the `Seen::at` test in `export` or in
    /// `delete_from_disk`.
    #[test]
    fn red_team_a_save_made_during_an_export_is_not_replaced() {
        let (_dir, store, folder, real) = fixture();
        std::fs::write(&real, b"as synced").expect("write");
        folder.reconcile(&store, false).expect("pass");
        let theirs = store
            .write_file("notes.txt", b"from the laptop")
            .expect("write");
        let seen = Seen::at(&real).expect("look");
        std::fs::write(&real, b"saved while it was read").expect("save");

        let took = folder.export(&store, "notes.txt", &real, theirs.content_hash, seen);
        assert!(!took.expect("export"), "the save was replaced");
        assert!(!folder.delete_from_disk(&real, seen).expect("delete"));
        assert_eq!(std::fs::read(&real).unwrap(), b"saved while it was read");
        let staging = std::fs::read_dir(folder.root().join(STAGING_DIR)).unwrap();
        assert_eq!(staging.count(), 0, "the copy not used was left behind");

        let report = folder.reconcile(&store, false).expect("pass");
        assert_eq!(report.kept_both.len(), 1, "{report:?}");
        assert_eq!(std::fs::read(&real).unwrap(), b"from the laptop");
    }

    /// The account moved on while the file was read: what was read is not
    /// written, or the ledger would name the new version over the old bytes,
    /// and the next deep pass send them to every machine as an edit.
    /// Sabotage: drop the comparison with `wanted`.
    #[test]
    fn red_team_a_version_replaced_during_its_export_is_not_written() {
        let (_dir, store, folder, real) = fixture();
        let old = store.write_file("notes.txt", b"old").expect("write");
        store.write_file("notes.txt", b"new").expect("write");

        let took = folder.export(&store, "notes.txt", &real, old.content_hash, None);
        assert!(!took.expect("export"));
        assert!(!real.exists());
        assert_eq!(store.local_state("notes.txt").expect("ledger"), None);
    }

    /// The ledger holds the look that goes with the hash. Taken again at the
    /// time of writing it down, an edit made in between was recorded as known,
    /// and the next version of another machine was written over it. Sabotage:
    /// look at the file after hashing it in `hash_on_disk`.
    #[test]
    fn red_team_an_edit_made_before_the_ledger_is_written_is_still_seen() {
        let (_dir, store, folder, real) = fixture();
        std::fs::write(&real, b"first").expect("write");
        store.write_file("notes.txt", b"first").expect("write");
        let (seen, hash) = Folder::hash_on_disk(&real, None, false)
            .expect("hash")
            .expect("there");
        std::fs::write(&real, b"edited since").expect("edit");
        Folder::record(&store, "notes.txt", seen, hash).expect("record");

        let report = folder.reconcile(&store, false).expect("pass");
        assert_eq!(report.imported, vec!["notes.txt"]);
        assert_eq!(
            store.read_file("notes.txt").unwrap().unwrap(),
            b"edited since"
        );
    }

    /// A crash while a file is written into the folder left its partial copy
    /// in the staging directory for good, unseen. One of this very process is
    /// kept: another thread may be writing it. Sabotage: drop the sweep in
    /// `Folder::open`, or the test on the name.
    #[test]
    fn a_partial_copy_a_crash_left_is_removed_and_one_in_use_is_not() {
        let (_dir, _store, folder, _) = fixture();
        let staging = folder.root().join(STAGING_DIR);
        let ours = staging.join(format!("{}-9.part", std::process::id()));
        // No process is numbered 0 but the system's own.
        let left = staging.join("0-0.part");
        for file in [&ours, &left] {
            std::fs::write(file, b"half").expect("write");
        }
        Folder::open(folder.root()).expect("open");
        assert!(ours.exists(), "a copy being written was removed");
        assert!(!left.exists(), "a crash's partial copy stays for ever");
    }
}
