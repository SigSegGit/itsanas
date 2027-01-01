//! Many files of the folder rewritten or gone at once: a program that encrypts
//! them, a script in the wrong place, or somebody's afternoon of work. Nothing
//! on the disk tells which, so past a number nobody changes by hand the pass
//! holds them, says so, and waits for a person ([`Held`]).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use itsanas_store::{LocalState, Store, always, deletion, freed, trash};

use crate::{DiskFile, Folder, FolderError, ReconcileReport, Result, scan};

/// Fewer deletions than this are never held, whatever the proportion.
///
/// Deleting two files out of three is a Tuesday. The guard is for the shape of
/// an accident -- a folder that emptied itself -- and a threshold without a
/// floor would hold a perfectly ordinary tidy-up on a small folder and teach
/// its owner to pass `--confirm` out of habit, which is how a guard becomes a
/// formality.
pub const DELETIONS_ALWAYS_ALLOWED: usize = 5;

/// Fewer files than this rewritten within `WINDOW` are never held, whatever
/// the proportion: an evening of edits.
pub const CHANGES_ALWAYS_ALLOWED: usize = 20;
/// More than this are held whatever the proportion.
const CHANGES_NEVER_ALLOWED: usize = 500;
/// The files rewritten this long count together, in seconds: a program that
/// goes through a folder is met by many passes, each with a few of them.
const WINDOW: u64 = 3600;
/// Beside the store: what is held, for the page, the icon and the answer.
const FILE: &str = "held-changes";
/// Beside it: the files being put back, each with the time to go back to.
const UNDOING: &str = "undoing-changes";
/// Beside it: what was taken in of files rewritten, within [`WINDOW`].
const LATELY: &str = "changed-lately";
/// What could not be put back is tried again this often, for so long, in
/// seconds: the machine that holds it may be off.
const TRY_AGAIN: u64 = 600;
const GIVE_UP: u64 = 7 * 86_400;

/// Whether `changed` files of `all`, within an hour, are too many to be somebody
/// at work.
#[must_use]
pub const fn is_a_rush(changed: usize, all: usize) -> bool {
    changed > CHANGES_ALWAYS_ALLOWED && (changed * 4 > all || changed > CHANGES_NEVER_ALLOWED)
}

/// An answer that comes while a pass writes what it holds is not lost.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn writing() -> std::sync::MutexGuard<'static, ()> {
    WRITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a person answered about the files held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// They are meant: into the account like any other.
    Apply,
    /// They are not: every file as it was before.
    Undo,
    /// Those gone were taken off this machine alone: the account keeps them.
    OnlyHere,
}

/// The files a pass holds, and since when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Just before the first of them changed, in Unix seconds.
    pub since: u64,
    pub answer: Option<Answer>,
    /// Rewritten on disk, the account having them as they were.
    pub rewritten: BTreeSet<String>,
    /// Gone from disk, the account having them still.
    pub gone: BTreeSet<String>,
    /// Rewritten since [`Self::since`] and already sent when it was noticed.
    /// One rewritten again since is in both.
    pub sent: BTreeSet<String>,
    /// What came in place of those that went, under another name.
    pub made: BTreeSet<String>,
}

/// The file `path` was made from by adding an ending to its name, as programs
/// that encrypt a folder do (`a.jpg` to `a.jpg.locked`), when it is in `known`.
#[must_use]
pub fn made_from(path: &str, known: impl Fn(&str) -> bool) -> Option<&str> {
    path.match_indices('.')
        .map(|(at, _)| &path[..at])
        .find(|from| known(from))
}

impl Held {
    /// What is held by the folder of the store at `root`, if anything.
    #[must_use]
    pub fn read(root: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(root.join(FILE)).ok()?;
        let mut held = Self::default();
        for line in text.lines() {
            let (what, of) = line.split_once(' ')?;
            match what {
                // Under a word of its own: an older version goes on holding.
                "since" => held.since = of.parse().ok()?,
                "answer" if of == "apply" => held.answer = Some(Answer::Apply),
                "gone-stay" if of == "only-here" => held.answer = Some(Answer::OnlyHere),
                "answer" => held.answer = Some(Answer::Undo),
                "rewritten" => drop(held.rewritten.insert(of.to_owned())),
                "gone" => drop(held.gone.insert(of.to_owned())),
                "sent" => drop(held.sent.insert(of.to_owned())),
                "made" => drop(held.made.insert(of.to_owned())),
                _ => {}
            }
        }
        Some(held)
    }

    fn write(&self, root: &Path) -> std::io::Result<()> {
        let mut text = format!("since {}\n", self.since);
        match self.answer {
            Some(Answer::Apply) => text.push_str("answer apply\n"),
            Some(Answer::Undo) => text.push_str("answer undo\n"),
            Some(Answer::OnlyHere) => text.push_str("gone-stay only-here\n"),
            None => {}
        }
        for (what, paths) in [
            ("rewritten", &self.rewritten),
            ("gone", &self.gone),
            ("sent", &self.sent),
            ("made", &self.made),
        ] {
            for path in paths {
                text.extend([what, " ", path, "\n"]);
            }
        }
        itsanas_store::whole::replace(root, FILE, text.as_bytes())
    }

    /// Say `answer` about what is held; the next pass acts on it. False when
    /// nothing is held any more, or when files were rewritten too: that those
    /// were "taken off this machine" answers nothing.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn answer(root: &Path, answer: Answer) -> std::io::Result<bool> {
        Self::say(root, answer, answer == Answer::OnlyHere)
    }

    /// Delete the files gone, and nothing else: false, and nothing said, when
    /// any was rewritten since the person was asked.
    ///
    /// # Errors
    ///
    /// As [`Self::answer`].
    pub fn delete_gone(root: &Path) -> std::io::Result<bool> {
        Self::say(root, Answer::Apply, true)
    }

    fn say(root: &Path, answer: Answer, gone_alone: bool) -> std::io::Result<bool> {
        let _alone = writing();
        let Some(mut held) = Self::read(root) else {
            return Ok(false);
        };
        if gone_alone && held.changed() > 0 {
            return Ok(false);
        }
        held.answer = Some(answer);
        held.write(root)?;
        Ok(true)
    }

    /// Nothing is held any more.
    pub fn done(root: &Path) {
        let _ = std::fs::remove_file(root.join(FILE));
    }

    /// How many files it is about.
    #[must_use]
    pub fn count(&self) -> usize {
        self.gone.len() + self.changed()
    }

    /// How many of them are rewritten, sent already or not.
    #[must_use]
    pub fn changed(&self) -> usize {
        self.rewritten.union(&self.sent).count()
    }

    /// Whether the pass leaves `path` alone: it is one of them, or came in
    /// place of one of them.
    pub(crate) fn holds(&self, path: &str) -> bool {
        self.rewritten.contains(path)
            || self.made.contains(path)
            || made_from(path, |from| self.rewritten.contains(from)).is_some()
    }
}

/// Files being put back, and for each the time to go back to: written down
/// before a pass takes in what replaced them, since afterwards nothing tells
/// that moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Undoing {
    /// When each was as it should be, in Unix seconds.
    pub paths: BTreeMap<String, u64>,
    /// When somebody last asked for it: a file changed since is theirs.
    pub asked: u64,
}

impl Undoing {
    fn read(root: &Path) -> Self {
        let text = std::fs::read_to_string(root.join(UNDOING)).unwrap_or_default();
        let lines = text.lines().filter_map(|line| line.split_once(' '));
        let mut paths: BTreeMap<String, u64> = lines
            .filter_map(|(at, path)| Some((path.to_owned(), at.parse().ok()?)))
            .collect();
        // Under no name a file can have.
        let asked = paths.remove("").unwrap_or(0);
        Self { paths, asked }
    }

    /// What is to be put back by the pass that starts at `now`: what is held,
    /// once somebody said it was not meant. The time of a file already being
    /// put back stays: a pass that did not end may have taken it in.
    ///
    /// # Errors
    ///
    /// If it cannot be written; nothing held is taken in then.
    pub fn begin(root: &Path, now: u64) -> std::io::Result<Option<Self>> {
        let Some(held) = Held::read(root).filter(|held| held.answer == Some(Answer::Undo)) else {
            return Ok(None);
        };
        let mut undoing = Self::read(root);
        for path in held.sent.iter().chain(&held.made) {
            undoing.paths.entry(path.clone()).or_insert(held.since);
        }
        for path in held.rewritten.iter().chain(&held.gone) {
            undoing.paths.entry(path.clone()).or_insert(now - 1);
        }
        undoing.asked = now;
        undoing.keep(root)?;
        Ok(Some(undoing))
    }

    /// What is still to be put back.
    #[must_use]
    pub fn left(root: &Path) -> Self {
        Self::read(root)
    }

    /// How many files that is.
    #[must_use]
    pub fn waiting(root: &Path) -> usize {
        Self::read(root).paths.len()
    }

    /// What could not be put back before, when it is time to try again.
    #[must_use]
    pub fn again(root: &Path, now: u64) -> Option<Self> {
        let written = std::fs::metadata(root.join(UNDOING))
            .ok()?
            .modified()
            .ok()?;
        if written.elapsed().is_ok_and(|ago| ago.as_secs() < TRY_AGAIN) {
            return None;
        }
        let mut undoing = Self::read(root);
        if undoing.asked + GIVE_UP <= now {
            undoing.paths.clear();
        }
        if undoing.paths.is_empty() {
            let _ = std::fs::remove_file(root.join(UNDOING));
            return None;
        }
        Some(undoing)
    }

    /// Write down what is left to put back.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn keep(&self, root: &Path) -> std::io::Result<()> {
        if self.paths.is_empty() {
            return match std::fs::remove_file(root.join(UNDOING)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let mut text = format!("{} \n", self.asked);
        for (path, at) in &self.paths {
            text.extend([at.to_string().as_str(), " ", path, "\n"]);
        }
        itsanas_store::whole::replace(root, UNDOING, text.as_bytes())
    }

    /// Whether every file of `held` is written down here: only then may a pass
    /// take in what replaced them.
    pub(crate) fn covers(root: &Path, held: &Held) -> bool {
        let undoing = Self::read(root);
        let mut all = held.rewritten.iter().chain(&held.gone).chain(&held.sent);
        all.all(|path| undoing.paths.contains_key(path))
    }
}

/// What was taken in lately, kept beside the store: a program that goes slowly
/// does not get away with it because this machine restarted.
#[derive(Debug, Default)]
struct Lately {
    /// The files rewritten within [`WINDOW`], and when.
    recent: BTreeMap<String, u64>,
    /// What came in place of some of them, and when.
    made: BTreeMap<String, u64>,
    /// Until when a person's yes holds: what they are doing goes on.
    allowed_until: u64,
}

impl Lately {
    fn read(root: &Path, now: u64) -> Self {
        let mut lately = Self::default();
        let text = std::fs::read_to_string(root.join(LATELY)).unwrap_or_default();
        for line in text.lines() {
            let mut words = line.splitn(3, ' ');
            let (Some(what), Some(at)) = (words.next(), words.next()) else {
                continue;
            };
            let Ok(at) = at.parse::<u64>() else { continue };
            let path = words.next().unwrap_or_default().to_owned();
            // A date to come is a clock set back since: a yes without end, or
            // files counted for ever.
            match what {
                "allowed" if at <= now + WINDOW => lately.allowed_until = at,
                "rewritten" if at + WINDOW > now && at <= now => {
                    lately.recent.insert(path, at);
                }
                "made" if at + WINDOW > now && at <= now => {
                    lately.made.insert(path, at);
                }
                _ => {}
            }
        }
        lately
    }

    fn write(&self, root: &Path) -> Result<()> {
        let mut text = format!("allowed {}\n", self.allowed_until);
        for (what, paths) in [("rewritten", &self.recent), ("made", &self.made)] {
            for (path, at) in paths {
                text.extend([what, " ", &at.to_string(), " ", path, "\n"]);
            }
        }
        itsanas_store::whole::replace(root, LATELY, text.as_bytes())
            .map_err(|error| FolderError::io(root.join(LATELY), error))
    }
}

impl Folder {
    /// Whether many files rewritten at once are held. Not on a machine that
    /// backs up a program's data, all of it rewritten every night with nobody
    /// to ask.
    pub fn hold_changes(&self, hold: bool) {
        self.changes_go
            .store(!hold, std::sync::atomic::Ordering::Relaxed);
    }

    /// A person said yes to what is held, and to what follows for a while.
    pub(crate) fn let_through(store: &Store, now: u64) -> Result<()> {
        let lately = Lately {
            allowed_until: now + WINDOW,
            ..Lately::default()
        };
        lately.write(store.root())?;
        Held::done(store.root());
        Ok(())
    }

    /// What is held is about to be put back: what was sent with it is no longer
    /// to be counted, and what is gone from disk is written there again rather
    /// than deleted by this machine's rules.
    pub(crate) fn before_undo(
        store: &Store,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &[(String, LocalState)],
    ) -> Result<()> {
        Lately::default().write(store.root())?;
        for (path, _) in ledger {
            if !on_disk.contains_key(path) && !scan::is_ignored(path) {
                store.clear_local_state(path)?;
            }
        }
        Ok(())
    }

    /// Somebody emptied this folder to make room here: what is gone from the
    /// disk is freed here ([`freed`]) and stays in the account. Every file gone,
    /// not only those held when they answered: none is read as a delete. One
    /// kept here always is written back instead.
    ///
    /// The record before the ledger, as [`Folder::free`] does: a crash between
    /// the two leaves files that are held again, never a delete.
    pub(crate) fn only_here(
        store: &Store,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &mut Vec<(String, LocalState)>,
    ) -> Result<()> {
        let root = store.root();
        let mut trashed: BTreeSet<String> = trash::list(root).into_keys().collect();
        trashed.extend(deletion::shared_known_here(store)?.into_keys());
        let mut gone = Vec::new();
        for (path, _) in &*ledger {
            let left = !on_disk.contains_key(path) && !scan::is_ignored(path);
            if left && !trashed.contains(path) && store.stat(path)?.is_some() {
                gone.push(path.clone());
            }
        }
        let freeing = always::without(root, gone.iter().map(String::as_str));
        // A name the record cannot hold is written back like those.
        let freeing = freeing
            .into_iter()
            .filter(|path| !path.contains(['\n', '\r']));
        freed::add_many(root, freeing).map_err(|error| FolderError::io(root, error))?;
        for path in &gone {
            store.clear_local_state(path)?;
        }
        Held::done(root);
        // What is left is looked at as in any pass: a program that rewrites
        // files since the answer is still held.
        let gone: BTreeSet<String> = gone.into_iter().collect();
        ledger.retain(|(path, _)| !gone.contains(path));
        Ok(())
    }

    /// Remember what this pass took in of files the account already had, and
    /// those that went as others came in their place.
    pub(crate) fn remember(
        &self,
        store: &Store,
        report: &ReconcileReport,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &[(String, LocalState)],
        now: u64,
    ) -> Result<()> {
        if report.imported.is_empty() || self.changes_go() {
            return Ok(());
        }
        let had: BTreeSet<&str> = ledger.iter().map(|(path, _)| path.as_str()).collect();
        let moved: BTreeSet<&str> = report
            .renamed_here
            .iter()
            .flat_map(|(from, to)| [from.as_str(), to.as_str()])
            .collect();
        let left = |path: &&str| !moved.contains(path);
        let (again, new): (Vec<&str>, Vec<&str>) = report
            .imported
            .iter()
            .map(String::as_str)
            .filter(left)
            .partition(|path| had.contains(path));
        let went = report.removed_from_store.iter().map(String::as_str);
        let replaced = replaced(&went.filter(left).collect(), on_disk, &new);
        if again.is_empty() && replaced.is_empty() {
            return Ok(());
        }
        let mut lately = Lately::read(store.root(), now);
        if now < lately.allowed_until {
            return Ok(());
        }
        let dated = |path: &str| (path.to_owned(), now);
        lately.recent.extend(again.into_iter().map(dated));
        for (from, to) in replaced {
            lately.recent.insert(from.to_owned(), now);
            lately.made.insert(to.to_owned(), now);
        }
        lately.write(store.root())
    }

    fn changes_go(&self) -> bool {
        self.changes_go.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The files whose size and date are what this machine last saw, and whose
    /// content is not, or cannot be read: what a deep pass is for, looked at
    /// before anything is taken in.
    pub(crate) fn differing(
        &self,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &[(String, LocalState)],
    ) -> Result<BTreeSet<String>> {
        let mut found = BTreeSet::new();
        for (path, state) in ledger {
            let as_seen = on_disk
                .get(path)
                .is_some_and(|file| state.probably_matches(file.size, file.modified_unix));
            if as_seen && !self.holds_still(path, state)? {
                found.insert(path.clone());
            }
        }
        Ok(found)
    }

    /// Whether the file on disk at `path`, read, is what `state` says.
    fn holds_still(&self, path: &str, state: &LocalState) -> Result<bool> {
        let real = scan::to_filesystem(&self.root, path)?;
        let found = Self::hash_on_disk(&real, Some(state), true);
        Ok(found.is_ok_and(|one| one.is_some_and(|(_, hash)| hash == state.content_hash)))
    }

    /// What this pass must hold, written down for the page and the icon.
    /// `differing` are the files a deep pass found changed under the same size
    /// and date.
    pub(crate) fn hold(
        &self,
        store: &Store,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &[(String, LocalState)],
        differing: &BTreeSet<String>,
        now: u64,
    ) -> Result<Option<Held>> {
        let ledger: Vec<_> = ledger
            .iter()
            .filter(|(path, _)| !deletion::is_reserved(path) && !scan::is_ignored(path))
            .collect();
        let before = Held::read(store.root()).unwrap_or_default();
        let lately = Lately::read(store.root(), now);
        let mut held = self.held_now(&before, on_disk, &ledger, differing, &lately, now)?;
        let _alone = writing();
        let there = Held::read(store.root());
        match &mut held {
            Some(held) => {
                held.answer = there.as_ref().and_then(|there| there.answer);
                if there.as_ref() != Some(held) {
                    held.write(store.root())
                        .map_err(|error| FolderError::io(store.root().join(FILE), error))?;
                }
            }
            None if there.is_some() => Held::done(store.root()),
            None => {}
        }
        Ok(held)
    }

    fn held_now(
        &self,
        before: &Held,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &[&(String, LocalState)],
        differing: &BTreeSet<String>,
        lately: &Lately,
        now: u64,
    ) -> Result<Option<Held>> {
        let vanished: BTreeMap<&str, &LocalState> = ledger
            .iter()
            .filter(|(path, _)| !on_disk.contains_key(path))
            .map(|(path, state)| (path.as_str(), state))
            .collect();
        // The marker catches a storage that vanished whole. This catches the
        // other shape: the directory is there, the marker with it, and most of
        // what was in it is not -- a restore into the wrong place, a `rm -rf`
        // in the wrong terminal. What is held stays so while the folder grows
        // around it.
        let too_many_gone = vanished.len() > DELETIONS_ALWAYS_ALLOWED
            && (vanished.len() * 2 > ledger.len() || !before.gone.is_empty());

        let mut held = Held {
            since: before.since,
            sent: before.sent.clone(),
            ..Held::default()
        };
        if held.since == 0 {
            held.since = lately.recent.values().min().map_or(now - 1, |at| at - 1);
        }
        held.sent.extend(lately.recent.keys().cloned());
        let too_many = |held: &Held| {
            let all = held.changed();
            let goes_on = all > CHANGES_ALWAYS_ALLOWED && !before.rewritten.is_empty();
            !held.rewritten.is_empty() && (goes_on || is_a_rush(all, ledger.len()))
        };
        if now >= lately.allowed_until && !self.changes_go() {
            let new = new_names(&vanished, on_disk, ledger);
            held.rewritten = dated_anew(on_disk, ledger);
            held.rewritten.extend(differing.iter().cloned());
            let gone = vanished.keys().copied().collect();
            held.replace(&replaced(&gone, on_disk, &new));
            if too_many(&held) {
                // Read before anybody is asked: a copy put back with today's
                // dates changed nothing, and a file moved is not replaced. Once
                // each: what was held stays so unread.
                held.rewritten.clear();
                for (path, state) in ledger {
                    let on = on_disk.get(path);
                    if on.is_some_and(|file| !state.probably_matches(file.size, file.modified_unix))
                        && (before.rewritten.contains(path) || !self.holds_still(path, state)?)
                    {
                        held.rewritten.insert(path.clone());
                    }
                }
                held.rewritten.extend(differing.iter().cloned());
                let (gone, new) = self.not_moved(before, &vanished, on_disk, new)?;
                held.made.clear();
                held.replace(&replaced(&gone, on_disk, &new));
            }
        }
        let too_many_rewritten = too_many(&held);
        if !too_many_gone && !too_many_rewritten {
            return Ok(None);
        }
        if too_many_rewritten {
            held.made.extend(before.made.iter().cloned());
            held.made.extend(lately.made.keys().cloned());
        } else {
            held.rewritten.clear();
            held.sent.clear();
            held.made.clear();
        }
        held.gone = vanished
            .into_keys()
            .filter(|path| !held.rewritten.contains(*path))
            .map(str::to_owned)
            .collect();
        Ok(Some(held))
    }

    /// `vanished` and `new` without the files that only changed name: the same
    /// content is there.
    fn not_moved<'a>(
        &self,
        before: &Held,
        vanished: &BTreeMap<&'a str, &LocalState>,
        on_disk: &BTreeMap<String, DiskFile>,
        mut new: Vec<&'a str>,
    ) -> Result<(BTreeSet<&'a str>, Vec<&'a str>)> {
        let mut by_hash: BTreeMap<[u8; 32], Vec<&str>> = BTreeMap::new();
        let mut sizes = BTreeSet::new();
        for (path, state) in vanished {
            by_hash.entry(state.content_hash).or_default().push(path);
            sizes.insert(state.size);
        }
        let mut gone: BTreeSet<&str> = vanished.keys().copied().collect();
        let mut kept = Vec::new();
        for path in new.drain(..) {
            let alike = on_disk.get(path).is_some_and(|f| sizes.contains(&f.size));
            if alike && !before.made.contains(path) {
                let real = scan::to_filesystem(&self.root, path)?;
                let found = Self::hash_on_disk(&real, None, true).ok().flatten();
                if let Some(from) = found
                    .and_then(|(_, hash)| by_hash.get_mut(&hash))
                    .and_then(Vec::pop)
                {
                    gone.remove(from);
                    continue;
                }
            }
            kept.push(path);
        }
        Ok((gone, kept))
    }
}

impl Held {
    fn replace(&mut self, pairs: &[(&str, &str)]) {
        for (from, to) in pairs {
            self.rewritten.insert((*from).to_owned());
            self.made.insert((*to).to_owned());
        }
    }
}

/// The files of `ledger` whose size or date is not what this machine last saw.
fn dated_anew(
    on_disk: &BTreeMap<String, DiskFile>,
    ledger: &[&(String, LocalState)],
) -> BTreeSet<String> {
    let anew = |(path, state): &&&(String, LocalState)| {
        let file = on_disk.get(path);
        file.is_some_and(|file| !state.probably_matches(file.size, file.modified_unix))
    };
    ledger
        .iter()
        .filter(anew)
        .map(|(path, _)| path.clone())
        .collect()
}

/// The files on disk this machine never saw, looked for only when some went.
fn new_names<'a>(
    vanished: &BTreeMap<&str, &LocalState>,
    on_disk: &'a BTreeMap<String, DiskFile>,
    ledger: &[&(String, LocalState)],
) -> Vec<&'a str> {
    if vanished.is_empty() {
        return Vec::new();
    }
    let had: BTreeSet<&str> = ledger.iter().map(|(path, _)| path.as_str()).collect();
    let names = on_disk.keys().map(String::as_str);
    names
        .filter(|path| !had.contains(path) && !deletion::is_reserved(path))
        .collect()
}

/// What came in place of the files `gone`, each with the one it replaced: a
/// name made from theirs, then the same name with another ending, then any of
/// the `new` ones of the same directory, since a program that hides what it did
/// gives random names.
fn replaced<'a>(
    gone: &BTreeSet<&'a str>,
    on_disk: &'a BTreeMap<String, DiskFile>,
    new: &[&'a str],
) -> Vec<(&'a str, &'a str)> {
    if gone.is_empty() {
        return Vec::new();
    }
    let mut pairs: Vec<(&str, &str)> = on_disk
        .keys()
        .filter_map(|path| Some((made_from(path, |from| gone.contains(from))?, path.as_str())))
        .collect();
    let mut left: BTreeSet<&str> = gone.clone();
    let mut free: BTreeSet<&str> = new.iter().copied().collect();
    for (from, to) in &pairs {
        left.remove(from);
        free.remove(to);
    }
    let directory = |path: &'a str| path.rsplit_once('/').map_or("", |(directory, _)| directory);
    let stem = |path: &'a str| match path.rsplit_once('.') {
        Some((stem, ending)) if !ending.contains('/') => stem,
        _ => path,
    };
    for key in [&stem as &dyn Fn(&'a str) -> &'a str, &directory] {
        let mut came: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for to in &free {
            came.entry(key(to)).or_default().push(to);
        }
        for from in left.clone() {
            if let Some(to) = came.get_mut(key(from)).and_then(Vec::pop) {
                pairs.push((from, to));
                left.remove(from);
                free.remove(to);
            }
        }
    }
    pairs
}
