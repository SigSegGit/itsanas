//! Names that differ by case alone, on a disk that takes them for one: Windows,
//! a Mac, a USB disk.
//!
//! Such a disk keeps one spelling, the first, and the account may have another:
//! two folders of a Linux machine, `Photos` and `photos`, are one here. A file
//! met under a name the account does not have is then one of three things: a
//! file this machine wrote where the disk already had a spelling, which is
//! noted when it is written ([`Folder::settle`]) and keeps its own name; a name
//! changed by case on another machine, which the disk follows; or one a person
//! changed here, which the account follows.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use itsanas_store::{FileEntry, LocalState, Store, deletion, trash};

use crate::{DiskFile, Folder, FolderError, ReconcileReport, Result, STAGING_DIR, disk::Seen};

/// Beside the store: what this machine knows of the spellings on its disk. No
/// path holds a tab ([`itsanas_store::path::validate`]).
const FILE: &str = "folder-spelling";

/// What [`FILE`] holds.
#[derive(Debug, Default, PartialEq, Eq)]
struct Spelling {
    /// A file of the account, and how the disk spells it otherwise.
    on_disk: BTreeMap<String, String>,
    /// Names being changed in the account, written down before the first is: a
    /// pass cut short is ended by the next.
    renaming: BTreeMap<String, String>,
}

impl Spelling {
    fn read(root: &Path) -> Self {
        let mut spelling = Self::default();
        let text = std::fs::read_to_string(root.join(FILE)).unwrap_or_default();
        for line in text.lines() {
            let of = |rest: &str| {
                let (from, to) = rest.split_once('\t')?;
                Some((from.to_owned(), to.to_owned()))
            };
            if let Some((path, spelled)) = line.strip_prefix("= ").and_then(of) {
                spelling.on_disk.insert(path, spelled);
            } else if let Some((old, new)) = line.strip_prefix("> ").and_then(of) {
                spelling.renaming.insert(old, new);
            }
        }
        spelling
    }

    fn write(&self, root: &Path) -> Result<()> {
        let mut text = String::new();
        for (what, pairs) in [("= ", &self.on_disk), ("> ", &self.renaming)] {
            for (from, to) in pairs {
                text.extend([what, from, "\t", to, "\n"]);
            }
        }
        if text.is_empty() && !root.join(FILE).exists() {
            return Ok(());
        }
        itsanas_store::whole::replace(root, FILE, text.as_bytes())
            .map_err(|error| FolderError::io(root.join(FILE), error))
    }

    /// One more, at the end: thousands may come in one pass.
    fn note(root: &Path, path: &str, spelled: &str) -> std::io::Result<()> {
        use std::io::Write as _;
        let mut file = std::fs::File::options()
            .append(true)
            .create(true)
            .open(root.join(FILE))?;
        file.write_all(format!("= {path}\t{spelled}\n").as_bytes())
    }
}

/// The names changed by case alone before the files are looked at.
#[derive(Debug, Default)]
pub(crate) struct Recased {
    /// By a person here, `(from, to)`: so in the account now.
    here: Vec<(String, String)>,
    /// In the account by another machine: so on this disk now.
    elsewhere: Vec<(String, String)>,
    /// Those that could not be, with why.
    failed: Vec<(String, String)>,
}

impl Recased {
    pub(crate) fn any(&self) -> bool {
        !self.here.is_empty() || !self.elsewhere.is_empty()
    }

    /// Said as any other rename is: one gone, one come, and that they are one.
    pub(crate) fn say(self, report: &mut ReconcileReport) {
        report.failed.extend(self.failed);
        let imported: BTreeSet<String> = report.imported.iter().cloned().collect();
        for (from, to) in self.here {
            // Edited as well, it is already said to be taken in.
            if !imported.contains(&to) {
                report.imported.push(to.clone());
            }
            report.removed_from_store.push(from.clone());
            report.renamed_here.push((from, to));
        }
        let exported: BTreeSet<String> = report.exported.iter().cloned().collect();
        for (from, to) in self.elsewhere {
            if !exported.contains(&to) {
                report.exported.push(to.clone());
            }
            report.deleted_from_disk.push(from.clone());
            report.renamed_elsewhere.push((from, to));
        }
    }
}

/// What a file on disk whose name the account and the ledger do not both have
/// is found to be.
enum Met {
    /// The file they have under this other spelling.
    Is(String),
    /// The same, not met before.
    IsNew(String),
    /// That one, renamed here.
    RenamedHere(String),
    /// Renamed to that one on another machine.
    RenamedElsewhere(String),
}

/// What the account and the ledger have, by name.
struct Names<'a> {
    held: BTreeMap<&'a str, &'a FileEntry>,
    known: BTreeMap<&'a str, &'a LocalState>,
}

/// `path` as a disk that folds names compares it. A Mac also takes an accent
/// written as one letter or as two for the same name: two files of the account
/// were one there, each written over the other in turn, for every machine.
fn folded(path: &str) -> String {
    if cfg!(target_os = "macos") {
        composed(path)
    } else {
        path.to_lowercase()
    }
}

/// `path` in lower case, whichever way its accents are written.
fn composed(path: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    let lower: String = path.nfc().flat_map(char::to_lowercase).collect();
    lower.nfc().collect()
}

impl Folder {
    /// Whether this disk takes two names that differ by case alone for one:
    /// asked of the disk, since a Mac may keep them apart and a USB disk on
    /// Linux may not.
    pub(crate) fn folds_case(&self) -> bool {
        if self.root.join(STAGING_DIR).exists() {
            self.root.join(STAGING_DIR.to_uppercase()).exists()
        } else {
            cfg!(any(windows, target_os = "macos"))
        }
    }

    /// End the renaming of a pass that was cut short.
    pub(crate) fn finish_renaming(store: &Store) -> Result<()> {
        let mut spelling = Spelling::read(store.root());
        if spelling.renaming.is_empty() {
            return Ok(());
        }
        for (old, new) in &spelling.renaming {
            carry(store, old, new)?;
        }
        spelling.renaming.clear();
        spelling.write(store.root())
    }

    /// Give each file of `on_disk` the account's name for it, or the account the
    /// name a person gave it here. What a caller read of the store and of the
    /// ledger is old when the answer is not empty.
    pub(crate) fn one_spelling(
        &self,
        store: &Store,
        on_disk: &mut BTreeMap<String, DiskFile>,
        in_store: &[(String, FileEntry)],
        ledger: &[(String, LocalState)],
        hidden: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Recased> {
        let names = Names {
            held: in_store.iter().map(|(p, e)| (p.as_str(), e)).collect(),
            known: ledger.iter().map(|(p, s)| (p.as_str(), s)).collect(),
        };
        let mut spelling = Spelling::read(store.root());
        let before = spelling.on_disk.len();
        // Spelled as it is again, or gone; not one that was not looked at.
        spelling.on_disk.retain(|path, _| {
            !on_disk.contains_key(path) && (names.known.contains_key(path.as_str()) || hidden(path))
        });
        let mut write = spelling.on_disk.len() != before;

        let mut recased = Recased::default();
        let mut renaming = BTreeMap::new();
        let account: BTreeSet<String> = names.held.keys().map(|&path| path.to_owned()).collect();
        for (disk, met) in self.strangers(on_disk, &names, &spelling)? {
            let path = match met {
                Met::Is(path) => path,
                Met::IsNew(path) => {
                    spelling.on_disk.insert(path.clone(), disk.clone());
                    write = true;
                    path
                }
                Met::RenamedHere(path) => {
                    renaming.insert(path, disk);
                    continue;
                }
                Met::RenamedElsewhere(path) => {
                    move_ledger(store, &disk, &path)?;
                    // With the others: written here, those read before take its place.
                    if let Some(spelled) = self.settled(&path, &account) {
                        spelling.on_disk.insert(path.clone(), spelled);
                        write = true;
                    }
                    recased.elsewhere.push((disk.clone(), path.clone()));
                    path
                }
            };
            if let Some(file) = on_disk.remove(&disk) {
                on_disk.insert(path, file);
            }
        }
        if !renaming.is_empty() {
            // In a trash, it goes where it was going: not renamed out of it.
            let trashed = trash::list(store.root());
            let shared = deletion::shared_known_here(store)?;
            renaming.retain(|old, disk| {
                let goes = trashed.contains_key(old) || shared.contains_key(old);
                if goes && let Some(file) = on_disk.remove(disk) {
                    on_disk.insert(old.clone(), file);
                }
                !goes
            });
        }
        spelling.renaming = renaming;
        if write || !spelling.renaming.is_empty() {
            spelling.write(store.root())?;
        }
        if spelling.renaming.is_empty() {
            return Ok(recased);
        }
        for (old, new) in std::mem::take(&mut spelling.renaming) {
            match carry(store, &old, &new) {
                Ok(()) => recased.here.push((old, new)),
                Err(error) => {
                    // Under its old name for this pass, or it reads as gone.
                    if let Some(file) = on_disk.remove(&new) {
                        on_disk.insert(old.clone(), file);
                    }
                    recased.failed.push((old, error.to_string()));
                }
            }
        }
        spelling.write(store.root())?;
        Ok(recased)
    }

    /// The files of `on_disk` that are, spelled otherwise, one of `names`.
    fn strangers(
        &self,
        on_disk: &BTreeMap<String, DiskFile>,
        names: &Names<'_>,
        spelling: &Spelling,
    ) -> Result<Vec<(String, Met)>> {
        let strange: Vec<&String> = on_disk
            .keys()
            .filter(|path| {
                !names.held.contains_key(path.as_str()) || !names.known.contains_key(path.as_str())
            })
            .collect();
        if strange.is_empty() {
            return Ok(Vec::new());
        }
        let mut by_case: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for path in names.held.keys().chain(names.known.keys()) {
            if !on_disk.contains_key(*path) {
                by_case.entry(folded(path)).or_default().insert(path);
            }
        }
        let mut met = Vec::new();
        for disk in strange {
            let Some(others) = by_case.get(&folded(disk)) else {
                continue;
            };
            let same: Vec<&str> = others
                .iter()
                .copied()
                .filter(|path| self.opens(path))
                .collect();
            if let Some(one) = self.met(disk, &same, names, spelling)? {
                met.push((disk.clone(), one));
            }
        }
        Ok(met)
    }

    /// What the file spelled `disk` is, `same` being the other names that open it.
    fn met(
        &self,
        disk: &str,
        same: &[&str],
        names: &Names<'_>,
        spelling: &Spelling,
    ) -> Result<Option<Met>> {
        let held = names.held.contains_key(disk);
        let known = |path: &&&str| names.known.contains_key(**path);
        if names.known.contains_key(disk) {
            let other = same.iter().find(|path| !known(path));
            return Ok(other.map(|path| Met::RenamedElsewhere((*path).to_owned())));
        }
        let said = |path: &&&str| spelling.on_disk.get(**path).is_some_and(|as_| as_ == disk);
        let synced = same.iter().filter(known);
        if let Some(path) = synced.clone().find(said).or_else(|| synced.clone().next()) {
            // Another file has this name already, or the account no longer has
            // this one: nothing to rename.
            let renamed = !held
                && names.held.contains_key(path)
                && !said(&path)
                && !deletion::is_reserved(path);
            let path = (*path).to_owned();
            return Ok(Some(if renamed {
                Met::RenamedHere(path)
            } else {
                Met::Is(path)
            }));
        }
        if held || same.is_empty() {
            return Ok(None);
        }
        // Never synced here: one file only if it is the same content.
        let real = crate::scan::to_filesystem(&self.root, disk)?;
        let Ok(Some((_, hash))) = Self::hash_on_disk(&real, None, true) else {
            return Ok(None);
        };
        let alike = same.iter().find(|path| {
            names
                .held
                .get(**path)
                .is_some_and(|e| e.content_hash == hash)
        });
        Ok(alike.map(|path| Met::IsNew((*path).to_owned())))
    }

    /// Whether a file of the disk opens under `path`, whatever its spelling.
    fn opens(&self, path: &str) -> bool {
        crate::scan::to_filesystem(&self.root, path)
            .and_then(|real| Seen::at(&real))
            .is_ok_and(|seen| seen.is_some())
    }

    /// Have the disk spell `path`, just written, as the account does, where the
    /// account has nothing under the spelling the disk had; else note it.
    pub(crate) fn settle(&self, store: &Store, path: &str, account: &BTreeSet<String>) {
        if let Some(spelled) = self.settled(path, account) {
            // Not noted, it reads as renamed here: a name changed, no more.
            let _ = Spelling::note(store.root(), path, &spelled);
        }
    }

    /// [`Self::settle`], answering what is to be noted.
    fn settled(&self, path: &str, account: &BTreeSet<String>) -> Option<String> {
        let mut spelled = self.spelled(path)?;
        let wanted: Vec<&str> = path.split('/').collect();
        for depth in 0..wanted.len() {
            if spelled.get(depth).is_none_or(|name| name == wanted[depth]) {
                continue;
            }
            let from = spelled[..=depth].join("/");
            let under = format!("{from}/");
            let next = account.range(under.clone()..).next();
            let to = wanted[..=depth].join("/");
            if account.contains(&from)
                || next.is_some_and(|next| next.starts_with(&under))
                || std::fs::rename(self.root.join(from), self.root.join(to)).is_err()
            {
                break;
            }
            wanted[depth].clone_into(&mut spelled[depth]);
        }
        let spelled = spelled.join("/");
        (spelled != path).then_some(spelled)
    }

    /// The names the disk has for `path` and the folders it is in; `None` when
    /// it cannot say.
    fn spelled(&self, path: &str) -> Option<Vec<String>> {
        let root = self.root.canonicalize().ok()?;
        let real = self.root.join(path).canonicalize().ok()?;
        let names: Option<Vec<String>> = real
            .strip_prefix(root)
            .ok()?
            .components()
            .map(|name| name.as_os_str().to_str().map(str::to_owned))
            .collect();
        names.filter(|names| folded(&names.join("/")) == folded(path))
    }

    /// On a disk that folds case, `IMG.JPG` and `img.jpg` from a machine that
    /// keeps them apart are one file here. Reconciled both, the second spelling
    /// reads as the first one edited, and this machine rewrites it for the whole
    /// account. So one is kept here (the one on the disk, else one this folder
    /// already synced, else the first) and the others are left in the account
    /// untouched and reported: no export, no copy, no delete read from their
    /// absence, now or once the one kept is deleted.
    pub(crate) fn skip_case_twins(
        &self,
        store: &Store,
        views: &mut crate::Views,
        report: &mut ReconcileReport,
    ) -> Result<()> {
        let mut groups: BTreeMap<String, Vec<&String>> = BTreeMap::new();
        for path in &views.paths {
            groups.entry(folded(path)).or_default().push(path);
        }
        groups.retain(|_, group| group.len() > 1);
        if groups.is_empty() {
            return Ok(());
        }
        let known: BTreeSet<&String> = views.ledger.iter().map(|(path, _)| path).collect();
        let mut skipped = BTreeSet::new();
        for group in groups.into_values() {
            let here = group.iter().any(|path| views.on_disk.contains_key(*path));
            let first = group.iter().find(|path| known.contains(**path));
            let first = *first.unwrap_or(&group[0]);
            for path in group {
                let kept = if here {
                    // One that opens nothing is another file even here: Windows
                    // can keep the names of a single folder apart.
                    views.on_disk.contains_key(path) || !self.opens(path)
                } else {
                    path == first
                };
                if !kept {
                    skipped.insert(path.clone());
                }
            }
        }
        for path in &skipped {
            if known.contains(path) {
                store.clear_local_state(path)?;
            }
            views.paths.remove(path);
            if views.account.as_ref().is_some_and(|all| all.contains(path)) {
                let why = "differs only in case from another file, and this disk cannot hold both; it stays in the account";
                report.failed.push((path.clone(), why.to_owned()));
            }
        }
        views.ledger.retain(|(path, _)| !skipped.contains(path));
        Ok(())
    }
}

/// `old` is `new` in the account and in the ledger. Cut anywhere, done again it
/// ends the same; and in no order between the two is the file on disk under
/// `new` one the account deleted.
fn carry(store: &Store, old: &str, new: &str) -> Result<()> {
    if store.rename_held(old, new)? {
        move_ledger(store, old, new)?;
    }
    Ok(())
}

/// What the ledger says of `old`, said of `new`. The old goes first: with both,
/// a crash would leave a file synced and gone, which reads as deleted.
fn move_ledger(store: &Store, old: &str, new: &str) -> Result<()> {
    if let Some(state) = store.local_state(old)? {
        store.clear_local_state(old)?;
        if store.local_state(new)?.is_none() {
            store.set_local_state(new, &state)?;
        }
    }
    Ok(())
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
    use itsanas_store::ChunkerConfig;

    fn synced(name: &str) -> (tempfile::TempDir, Store, Folder) {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::open_for_testing(
            dir.path().join("store"),
            UserKeys::derive(&MasterSecret::from_bytes([0xA1; 32])),
            DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
            ChunkerConfig::default(),
        )
        .expect("store");
        let folder = Folder::open(dir.path().join("folder")).expect("folder");
        let real = folder.root().join(name);
        std::fs::create_dir_all(real.parent().expect("parent")).expect("folder");
        std::fs::write(real, "photo").expect("write");
        folder.reconcile(&store, false).expect("pass");
        (dir, store, folder)
    }

    /// A power cut anywhere in a renaming by case: the next passes end it, and
    /// none of what is left half-way reads as a file deleted or made twice.
    /// Sabotage: do not end the renaming noted before the cut, or note none.
    #[test]
    fn red_team_a_renaming_by_case_cut_half_way_ends_in_one_file() {
        let (old, new) = ("photos/a.jpg", "Photos/a.jpg");
        // Written under the new name; gone from the old one; out of the ledger.
        for cut in 0..4 {
            let (_dir, store, folder) = synced(old);
            let root = folder.root();
            std::fs::rename(root.join("photos"), root.join("Photos")).expect("rename");
            let renaming = BTreeMap::from([(old.to_owned(), new.to_owned())]);
            let spelling = Spelling {
                renaming,
                ..Spelling::default()
            };
            spelling.write(store.root()).expect("noted");
            if cut >= 1 {
                store.write_file(new, b"photo").expect("write");
            }
            if cut >= 2 {
                store.remove_file(old).expect("remove");
            }
            if cut >= 3 {
                store.clear_local_state(old).expect("ledger");
            }
            for _ in 0..3 {
                folder.reconcile(&store, false).expect("pass");
                assert_eq!(store.list().expect("list"), [new], "cut {cut}");
                assert!(root.join(new).exists(), "cut {cut}: gone from the disk");
            }
            assert_eq!(Spelling::read(store.root()), Spelling::default());
        }
    }

    /// The same for one that came from another machine, cut once the ledger
    /// let go of the old name: the file on disk is the one the account has.
    /// Sabotage: take what the account has in another case for another file.
    #[test]
    fn red_team_a_renaming_heard_of_and_cut_deletes_nothing() {
        let (_dir, store, folder) = synced("photos/a.jpg");
        store.write_file("Photos/a.jpg", b"photo").expect("write");
        store.remove_file("photos/a.jpg").expect("remove");
        store.clear_local_state("photos/a.jpg").expect("ledger");
        for _ in 0..3 {
            folder.reconcile(&store, false).expect("pass");
            assert_eq!(store.list().expect("list"), ["Photos/a.jpg"]);
            assert!(folder.root().join("photos/a.jpg").exists());
        }
    }

    /// Sabotage: compare without `nfc`.
    #[test]
    fn an_accent_is_one_letter_however_it_is_written() {
        assert_eq!(
            composed("Caf\u{e9}/\u{c5}"),
            composed("cafe\u{301}/A\u{30a}")
        );
        assert_ne!(composed("cafe"), composed("caf\u{e9}"));
    }
}
