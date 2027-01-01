//! A real directory, mirrored into a store and back.
//!
//! This is the layer that turns ITSaNAS from something you drive with commands
//! into a folder that syncs. Files put in it are imported; files deleted from
//! it go to this machine's trash (`itsanas_store::trash`), and are deleted
//! everywhere when its delay runs out; changes arriving from a peer are
//! written out. A file restored from the trash is written back here.
//!
//! # The dangerous case, and what stops it
//!
//! A file missing from disk means one of two opposite things: the user deleted
//! it, or this device never downloaded it. Acting on the wrong one is
//! catastrophic in a way that is worth stating plainly — a brand-new device
//! that treated "absent" as "deleted" would, on its first sync, announce the
//! deletion of every file the user owns, and every other device would obey.
//!
//! What separates them is [`itsanas_store::LocalState`]: the record
//! of what this device last put on disk. A delete is only ever acted on for a
//! path the ledger says this device genuinely had. That guard is tested
//! exhaustively over every combination of the three views in [`decision`].
//!
//! # What is not attempted
//!
//! Empty directories are not synced — only files are. Permissions, ownership
//! and extended attributes are not preserved: they mean different things on a
//! Windows laptop and a Raspberry Pi, and syncing them would create conflicts
//! that cannot be resolved. Symlinks are skipped rather than followed, which is
//! a security property; see [`scan`].

mod absent;
pub mod decision;
mod disk;
pub mod error;
mod guard;
mod renames;
mod report;
mod rush;
pub mod scan;
mod spelling;
mod steady;
mod taken_back;
pub mod watch;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use disk::Seen;
use itsanas_store::{LocalState, MAX_FILE_SIZE, Store, deletion, freed, trash};

pub use decision::{Decision, decide};
pub use error::{FolderError, Result};
pub use report::{LINES_IN_A_LOG, ReconcileReport};
pub use rush::{
    Answer, CHANGES_ALWAYS_ALLOWED, DELETIONS_ALWAYS_ALLOWED, Held, Undoing, is_a_rush, made_from,
};
pub use scan::{DiskFile, STAGING_DIR};
pub use watch::{Change, Watcher};

use renames::{Contents, pair_renames};
use spelling::Recased;

/// Whether `path` is one of the account's own files: its rules, its shares, its
/// trash, its private folders. None is written here, and none is read from
/// here: what lies there under such a name was put there by somebody else.
fn is_own(path: &str) -> bool {
    deletion::looks_reserved(path)
}

/// Whether a pass may write the deletions it found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deletions {
    /// Ordinary: what is gone from disk is gone from the account.
    Apply,
    /// Somebody said so out loud, with `itsanas folder --confirm`.
    ApplyWhateverTheCount,
    /// They were taken off this machine alone ([`Answer::OnlyHere`]): none is
    /// a deletion.
    OnlyHere,
}

/// How one pass goes, the same for every file of it.
struct Pass {
    /// The files read again and found changed under the same size and date.
    differing: BTreeSet<String>,
    /// Write no deletion: there are too many to do without somebody looking.
    hold_deletions: bool,
    /// What this machine does with a file deleted from disk.
    rules: deletion::Rules,
    /// As [`Views::account`].
    account: Option<BTreeSet<String>>,
}

/// What a pass goes by: the disk, the account and the ledger, without what this
/// machine could not look into.
struct Views {
    on_disk: BTreeMap<String, DiskFile>,
    ledger: Vec<(String, LocalState)>,
    /// Every path any of the three knows about. Missing one would mean never
    /// noticing a file that exists in only one place, which is exactly the
    /// interesting case.
    paths: BTreeSet<String>,
    /// The names the account has, where the disk takes two that differ by case
    /// alone for one.
    account: Option<BTreeSet<String>>,
}

/// A directory kept in step with a store.
#[derive(Debug)]
pub struct Folder {
    root: PathBuf,
    /// Many files rewritten at once are not held ([`Folder::hold_changes`]).
    changes_go: std::sync::atomic::AtomicBool,
    /// How many chunks the store had lost when the folder was last searched
    /// for them ([`Folder::take_back`]).
    losses_tried: std::sync::atomic::AtomicU64,
}

impl Folder {
    /// Open (creating if needed) a folder at `root`.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_owned();
        std::fs::create_dir_all(&root).map_err(|error| FolderError::io(root.clone(), error))?;
        let staging = root.join(STAGING_DIR);
        std::fs::create_dir_all(&staging).map_err(|error| FolderError::io(root.clone(), error))?;
        Self::sweep_staging(&staging);
        Ok(Self {
            root,
            changes_go: std::sync::atomic::AtomicBool::new(false),
            losses_tried: std::sync::atomic::AtomicU64::new(0),
        })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Bring disk and store into agreement.
    ///
    /// `deep` re-hashes every file rather than trusting size and modification
    /// time. The fast path misses a file rewritten within the same second at
    /// exactly the same size; a periodic deep pass closes that gap.
    ///
    /// Anything imported or deleted is **sealed into a log segment before this
    /// returns**. `Store::write_file` only queues a pending entry; until it is
    /// flushed, peers asking what changed are told nothing, and the file sits
    /// on this machine looking perfectly synced while existing nowhere else.
    /// Flushing here rather than leaving it to the caller means no path that
    /// mutates the store through a folder can forget to announce it — which is
    /// exactly the bug this call was added to fix.
    pub fn reconcile(&self, store: &Store, deep: bool) -> Result<ReconcileReport> {
        let answer = Held::read(store.root()).and_then(|held| held.answer);
        let deletions = if answer == Some(Answer::OnlyHere) {
            Deletions::OnlyHere
        } else {
            Deletions::Apply
        };
        self.reconcile_with(store, deep, deletions)
    }

    /// The same, the files gone having been taken off this machine alone:
    /// what `itsanas folder --only-here` runs, whether or not a pass held them.
    ///
    /// # Errors
    ///
    /// As [`Self::reconcile`].
    pub fn reconcile_only_here(&self, store: &Store) -> Result<ReconcileReport> {
        self.reconcile_with(store, false, Deletions::OnlyHere)
    }

    /// The same, applying deletions however many there are.
    ///
    /// What `itsanas folder --confirm` runs. A person looked at the folder and
    /// said the files really are gone; the guard is for the case where nobody
    /// looked.
    ///
    /// # Errors
    ///
    /// As [`Self::reconcile`].
    pub fn reconcile_confirmed(&self, store: &Store, deep: bool) -> Result<ReconcileReport> {
        self.reconcile_with(store, deep, Deletions::ApplyWhateverTheCount)
    }

    fn reconcile_with(
        &self,
        store: &Store,
        deep: bool,
        deletions: Deletions,
    ) -> Result<ReconcileReport> {
        let mut report = ReconcileReport::default();
        let now = itsanas_store::now_unix();

        let (views, recased) = self.look(store, deletions, &mut report)?;
        let Views {
            on_disk,
            mut ledger,
            paths,
            account,
        } = views;
        self.take_back(store, &on_disk, deep, &mut report)?;

        // Decided once for the whole pass, before anything is written: a
        // guard applied file by file would let the first half of an accident
        // through before noticing the shape of it.
        let differing = if deep {
            self.differing(&on_disk, &ledger)?
        } else {
            BTreeSet::new()
        };
        let asked = Held::read(store.root());
        let answer = asked.as_ref().and_then(|held| held.answer);
        if deletions == Deletions::OnlyHere {
            Self::only_here(store, &on_disk, &mut ledger)?;
        }
        let hold = match (deletions, answer) {
            (Deletions::ApplyWhateverTheCount, _) | (_, Some(Answer::Apply)) => {
                Self::let_through(store, now)?;
                None
            }
            // In too, so that nothing of it is lost; whoever wrote down when
            // to go back to ([`Undoing::begin`]) puts back what was there
            // before, then says [`Held::done`].
            (_, Some(Answer::Undo))
                if asked
                    .as_ref()
                    .is_some_and(|held| Undoing::covers(store.root(), held)) =>
            {
                Self::before_undo(store, &on_disk, &ledger)?;
                None
            }
            _ => self.hold(store, &on_disk, &ledger, &differing, now)?,
        };
        report.holds(hold.as_ref());

        self.let_go_of_changed(store)?;
        let trashed = trash::list(store.root());
        let freed = freed::list(store.root());
        let shared = deletion::shared_known_here(store)?;
        let how = Pass {
            differing,
            hold_deletions: hold.is_some(),
            rules: deletion::rules_known_here(store)?,
            account,
        };
        let mut contents = Contents::default();
        for path in paths {
            if hold.as_ref().is_some_and(|held| held.holds(&path)) {
                continue;
            }
            // In the account's trash, from this machine or another: no plain
            // copy anywhere until it is restored, and no delete read from its
            // absence. A copy edited by hand meanwhile takes it out instead.
            if shared.contains_key(&path) {
                match self.trashed_in_account(store, &path, deep) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => {
                        report.failed.push((path, error.to_string()));
                        continue;
                    }
                }
            }
            // In this machine's trash: still the account's, hidden here, left
            // alone until its delay runs out or a person restores it, which
            // takes it out and lets the next pass write it back. Put back on
            // disk by hand, it leaves the trash and syncs like any file.
            if trashed.contains_key(&path) {
                match self.still_to_go(store, &path, deep) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => {
                        report.failed.push((path, error.to_string()));
                        continue;
                    }
                }
                if let Err(error) = Self::put_back(store, &path) {
                    report.failed.push((path, error.to_string()));
                    continue;
                }
            }
            // Freed on this machine: absent on purpose, its bytes on the account's
            // other machines, and no ledger entry, so it never reads as a delete.
            // Back on disk, by hand or by `keep_here`, it is a file here again.
            if freed.contains(&path) {
                match self.freed_here(store, &path, deep) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => {
                        report.failed.push((path, error.to_string()));
                        continue;
                    }
                }
            }
            if let Err(error) = self.reconcile_one(store, &path, &how, &mut report, &mut contents) {
                // One unreadable file must not stop the rest of the folder.
                report.failed.push((path, error.to_string()));
            }
        }
        self.pair_moves(store, &contents, &mut report)?;
        recased.say(&mut report);
        if answer.is_none() {
            self.remember(store, &report, &on_disk, &ledger, now)?;
        }

        // One segment per pass, rather than one per file: a folder of ten
        // thousand files should announce itself once, not ten thousand times.
        store.flush_segment()?;
        #[cfg(windows)]
        scan::hide(&self.root);

        Ok(report)
    }

    /// Read the three views a pass compares, each file under one name.
    fn look(
        &self,
        store: &Store,
        deletions: Deletions,
        report: &mut ReconcileReport,
    ) -> Result<(Views, Recased)> {
        let mut scanned = scan::scan_with_refused(&self.root)?;
        report.refused = std::mem::take(&mut scanned.refused);
        // Before anything is written: is this directory the folder, or is it a
        // mount point with nothing mounted on it?
        self.check_storage(store, &scanned.found, deletions)?;
        Self::finish_renaming(store)?;
        let folds = self.folds_case();
        let mut on_disk = std::mem::take(&mut scanned.found);
        let mut in_store = store.entries()?;
        let mut ledger = store.local_states()?;
        self.let_go_of_own(store, &ledger)?;
        on_disk.retain(|path, _| !is_own(path));
        in_store.retain(|(path, _)| !is_own(path));
        ledger.retain(|(path, _)| !is_own(path));
        let mut unseen = scanned.unseen(folds);
        on_disk.retain(|path, _| !unseen.hides(path));
        in_store.retain(|(path, _)| !unseen.hides(path));
        ledger.retain(|(path, _)| !unseen.hides(path));

        let mut recased = Recased::default();
        if folds {
            recased = self.one_spelling(store, &mut on_disk, &in_store, &ledger, &mut |path| {
                unseen.hides(path)
            })?;
            if recased.any() {
                in_store = store.entries()?;
                ledger = store.local_states()?;
                in_store.retain(|(path, _)| !unseen.hides(path) && !is_own(path));
                ledger.retain(|(path, _)| !unseen.hides(path));
            }
        }
        report.failed.extend(unseen.said());

        let mut paths: BTreeSet<String> = on_disk.keys().cloned().collect();
        paths.extend(ledger.iter().map(|(path, _)| path.clone()));
        let names = in_store.into_iter().map(|(path, _)| path);
        let account: BTreeSet<String> = names.collect();
        paths.extend(account.iter().cloned());
        let mut views = Views {
            on_disk,
            ledger,
            paths,
            account: folds.then_some(account),
        };
        if folds {
            self.skip_case_twins(store, &mut views, report)?;
        }
        Ok((views, recased))
    }

    /// The account's own files a version before 0.1.38 wrote here, of no use to
    /// anybody: the store has them. Only those it wrote, and the directories
    /// left empty.
    fn let_go_of_own(&self, store: &Store, ledger: &[(String, LocalState)]) -> Result<()> {
        for (path, _) in ledger.iter().filter(|(path, _)| is_own(path)) {
            match std::fs::remove_file(self.root.join(path)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {}
                _ => store.clear_local_state(path)?,
            }
            let mut above = Path::new(path).parent();
            while let Some(dir) = above.filter(|dir| !dir.as_os_str().is_empty()) {
                if std::fs::remove_dir(self.root.join(dir)).is_err() {
                    break;
                }
                above = dir.parent();
            }
        }
        Ok(())
    }

    /// [`trash::take_out_changed`], by what the store has now.
    fn let_go_of_changed(&self, store: &Store) -> Result<()> {
        let now_holds = |path: &str| Some(store.stat(path).ok()??.content_hash);
        trash::take_out_changed(store.root(), now_holds)
            .map_err(|error| FolderError::io(self.root.clone(), error))
    }

    /// Say as one move what went under one name and came under another, and
    /// take the old name of those made here out of the trash.
    fn pair_moves(
        &self,
        store: &Store,
        contents: &Contents,
        report: &mut ReconcileReport,
    ) -> Result<()> {
        if !contents.could_pair() {
            return Ok(());
        }
        // How many live paths carry each content after the pass. Read
        // only when there is a pair to judge, so an ordinary pass pays
        // nothing for it.
        // A trashed path is not a live copy: counting it would make every
        // move look like a copy, and leave the old name in the trash.
        let trashed = trash::list(store.root());
        let mut live: BTreeMap<[u8; 32], usize> = BTreeMap::new();
        let shared = deletion::shared_known_here(store)?;
        for (path, entry) in store.entries()? {
            if !trashed.contains_key(&path)
                && !shared.contains_key(&path)
                && !deletion::is_reserved(&path)
            {
                *live.entry(entry.content_hash).or_default() += 1;
            }
        }
        report.renamed_here = pair_renames(&contents.gone_here, &contents.came_here, &live);
        report.renamed_elsewhere =
            pair_renames(&contents.gone_elsewhere, &contents.came_elsewhere, &live);
        // A move is no delete to wait on: the bytes are still here under the
        // new name, and the old one would fill the trash with every rename.
        for (from, _) in &report.renamed_here {
            store.remove_file(from)?;
            trash::take_out(store.root(), from)
                .map_err(|error| FolderError::io(self.root.clone(), error))?;
            deletion::restore_shared_known(store, from)?;
            freed::take_out(store.root(), from)
                .map_err(|error| FolderError::io(self.root.clone(), error))?;
        }
        Ok(())
    }

    fn reconcile_one(
        &self,
        store: &Store,
        path: &str,
        how: &Pass,
        report: &mut ReconcileReport,
        contents: &mut Contents,
    ) -> Result<()> {
        let ledger = store.local_state(path)?;
        // An error is not an absence: read as one, a disk failing under the
        // index had the plain copy deleted too.
        let entry = store.stat(path)?;
        let real = scan::to_filesystem(&self.root, path)?;
        // Said from its size: reading it all to be refused took minutes of
        // disk on every pass.
        let seen = Seen::at(&real)?;
        if seen.is_some_and(|seen| seen.len() > MAX_FILE_SIZE) {
            return Err(itsanas_store::StoreError::FileTooLarge(path.to_owned()).into());
        }

        let store_hash = entry.as_ref().map(|entry| entry.content_hash);
        let ledger_hash = ledger.as_ref().map(|state| state.content_hash);
        let hashed = |again: bool| {
            seen.map(|seen| Self::hash_seen(&real, seen, ledger.as_ref(), again))
                .transpose()
        };
        let mut disk = hashed(how.differing.contains(path))?;
        // Read before it is written over or deleted: an edit of the same size
        // within the same second looks as the ledger last saw it.
        let decided = decide(disk.map(|(_, hash)| hash), store_hash, ledger_hash);
        if matches!(
            decided,
            Decision::Export | Decision::DeleteFromDisk | Decision::KeepBoth
        ) {
            disk = hashed(true)?;
        }
        let (seen, disk_hash) = disk.unzip();

        match decide(disk_hash, store_hash, ledger_hash) {
            Decision::Nothing => {}

            Decision::RecordOnly => {
                match disk {
                    Some((seen, hash)) => Self::record(store, path, seen, hash)?,
                    None => store.clear_local_state(path)?,
                }
                report.recorded += 1;
            }

            Decision::Import => {
                if !Self::import(store, path, &real)? {
                    report.still_writing.push(path.to_owned());
                    return Ok(());
                }
                report.imported.push(path.to_owned());
                if let Some(hash) = disk_hash {
                    contents.came_here.push((path.to_owned(), hash));
                }
            }

            Decision::RemoveFromStore => {
                // Held, not dropped: the ledger keeps saying this machine has
                // the file, so the next pass sees the same disappearance and
                // asks the same question. Writing the deletion is the one step
                // that cannot be taken back, because it replicates.
                if how.hold_deletions {
                    return Ok(());
                }
                Self::trash_or_remove(store, path, &real, &how.rules)?;
                store.clear_local_state(path)?;
                report.removed_from_store.push(path.to_owned());
                if let Some(hash) = ledger_hash {
                    contents.gone_here.push((path.to_owned(), hash));
                }
            }

            Decision::Export => {
                let Some(wanted) = store_hash else {
                    return Ok(());
                };
                if !self.export(store, path, &real, wanted, seen)? {
                    report.still_writing.push(path.to_owned());
                    return Ok(());
                }
                if let Some(account) = &how.account {
                    self.settle(store, path, account);
                }
                report.exported.push(path.to_owned());
                contents.came_elsewhere.push((path.to_owned(), wanted));
            }

            Decision::DeleteFromDisk => {
                if !self.delete_from_disk(&real, seen)? {
                    report.still_writing.push(path.to_owned());
                    return Ok(());
                }
                store.clear_local_state(path)?;
                // A delete leaves a trace in the store; a file let go of
                // ([`Store::release`]) leaves none, and is nobody's delete.
                if store.tombstone(path)?.is_none() {
                    report.let_go.push(path.to_owned());
                    return Ok(());
                }
                report.deleted_from_disk.push(path.to_owned());
                if let Some(hash) = ledger_hash {
                    contents.gone_elsewhere.push((path.to_owned(), hash));
                }
            }

            Decision::KeepBoth => {
                let Some(wanted) = store_hash else {
                    return Ok(());
                };
                let (sibling, took) = self.keep_both(store, path, &real, disk, wanted)?;
                if let Some(account) = &how.account {
                    self.settle(store, &sibling, account);
                }
                report.kept_both.push((path.to_owned(), sibling));
                if !took {
                    report.still_writing.push(path.to_owned());
                }
            }
        }

        Ok(())
    }
}
