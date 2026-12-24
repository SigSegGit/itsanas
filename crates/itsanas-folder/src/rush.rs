//! Many files of the folder rewritten or gone at once: a program that encrypts
//! them, a script in the wrong place, or somebody's afternoon of work. Nothing
//! on the disk tells which, so past a number nobody changes by hand the pass
//! holds them, says so, and waits for a person ([`Held`]).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use itsanas_store::{LocalState, Store, deletion};

use crate::{DiskFile, Folder, FolderError, Result, scan};

/// Fewer deletions than this are never held, whatever the proportion.
///
/// Deleting two files out of three is a Tuesday. The guard is for the shape of
/// an accident -- a folder that emptied itself -- and a threshold without a
/// floor would hold a perfectly ordinary tidy-up on a small folder and teach
/// its owner to pass `--confirm` out of habit, which is how a guard becomes a
/// formality.
pub const DELETIONS_ALWAYS_ALLOWED: usize = 5;

/// Fewer files than this rewritten within [`WINDOW`] are never held, whatever
/// the proportion: an evening of edits.
pub const CHANGES_ALWAYS_ALLOWED: usize = 20;
/// More than this are held whatever the proportion.
const CHANGES_NEVER_ALLOWED: usize = 500;
/// The files rewritten this long count together, in seconds: a program that
/// goes through a folder is met by many passes, each with a few of them.
const WINDOW: u64 = 3600;
/// Beside the store: what is held, for the page, the icon and the answer.
const FILE: &str = "held-changes";

/// What a person answered about the files held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// They are meant: into the account like any other.
    Apply,
    /// They are not: every file as it was before.
    Undo,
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
    pub sent: BTreeSet<String>,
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
                "since" => held.since = of.parse().ok()?,
                "answer" if of == "apply" => held.answer = Some(Answer::Apply),
                "answer" => held.answer = Some(Answer::Undo),
                "rewritten" => drop(held.rewritten.insert(of.to_owned())),
                "gone" => drop(held.gone.insert(of.to_owned())),
                "sent" => drop(held.sent.insert(of.to_owned())),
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
            None => {}
        }
        for (what, paths) in [
            ("rewritten", &self.rewritten),
            ("gone", &self.gone),
            ("sent", &self.sent),
        ] {
            for path in paths {
                text.extend([what, " ", path, "\n"]);
            }
        }
        itsanas_store::whole::replace(root, FILE, text.as_bytes())
    }

    /// Say `answer` about what is held; the next pass acts on it. False when
    /// nothing is held any more.
    ///
    /// # Errors
    ///
    /// If it cannot be written.
    pub fn answer(root: &Path, answer: Answer) -> std::io::Result<bool> {
        let Some(mut held) = Self::read(root) else {
            return Ok(false);
        };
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
        self.rewritten.len() + self.gone.len() + self.sent.len()
    }

    /// Whether the pass leaves `path` alone: it is one of them, or made from
    /// one of them.
    pub(crate) fn holds(&self, path: &str) -> bool {
        self.rewritten.contains(path)
            || made_from(path, |from| self.rewritten.contains(from)).is_some()
    }
}

/// What a running folder remembers between two passes.
#[derive(Debug, Default)]
pub(crate) struct Rush {
    /// The files rewritten within [`WINDOW`], and when.
    recent: BTreeMap<String, u64>,
    /// Until when a person's yes holds: what they are doing goes on.
    allowed_until: u64,
}

impl Folder {
    fn rush(&self) -> std::sync::MutexGuard<'_, Rush> {
        self.rush
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A person said yes to what is held, and to what follows for a while.
    pub(crate) fn let_through(&self, store: &Store, now: u64) {
        *self.rush() = Rush {
            recent: BTreeMap::new(),
            allowed_until: now + WINDOW,
        };
        Held::done(store.root());
    }

    /// What was sent within the hour is about to be put back.
    pub(crate) fn forget_rush(&self) {
        *self.rush() = Rush::default();
    }

    /// Remember what this pass took in of files the account already had.
    pub(crate) fn remember(&self, rewritten: impl Iterator<Item = String>, now: u64) {
        let mut rush = self.rush();
        if now >= rush.allowed_until {
            rush.recent.extend(rewritten.map(|path| (path, now)));
        }
    }

    /// What this pass must hold, written down for the page and the icon.
    pub(crate) fn hold(
        &self,
        store: &Store,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &[(String, LocalState)],
        now: u64,
    ) -> Result<Option<Held>> {
        let ledger: Vec<_> = ledger
            .iter()
            .filter(|(path, _)| !deletion::is_reserved(path) && !scan::is_ignored(path))
            .collect();
        let before = Held::read(store.root());
        let held = self.held_now(before.as_ref(), on_disk, &ledger, now)?;
        match &held {
            Some(held) if before.as_ref() != Some(held) => held
                .write(store.root())
                .map_err(|error| FolderError::io(store.root().join(FILE), error))?,
            None if before.is_some() => Held::done(store.root()),
            _ => {}
        }
        Ok(held)
    }

    fn held_now(
        &self,
        before: Option<&Held>,
        on_disk: &BTreeMap<String, DiskFile>,
        ledger: &[&(String, LocalState)],
        now: u64,
    ) -> Result<Option<Held>> {
        let vanished: BTreeSet<&str> = ledger
            .iter()
            .filter(|(path, _)| !on_disk.contains_key(path))
            .map(|(path, _)| path.as_str())
            .collect();
        // The marker catches a storage that vanished whole. This catches the
        // other shape: the directory is there, the marker with it, and most of
        // what was in it is not -- a restore into the wrong place, a `rm -rf`
        // in the wrong terminal.
        let too_many_gone =
            vanished.len() > DELETIONS_ALWAYS_ALLOWED && vanished.len() * 2 > ledger.len();

        let mut sent = before.map(|held| held.sent.clone()).unwrap_or_default();
        let mut since = before.map(|held| held.since);
        let mut rewritten = BTreeSet::new();
        {
            let mut rush = self.rush();
            rush.recent.retain(|_, at| *at + WINDOW > now);
            if now >= rush.allowed_until {
                rewritten = maybe_rewritten(on_disk, ledger, &vanished);
                since = since.or_else(|| rush.recent.values().min().map(|at| at - 1));
                sent.extend(rush.recent.keys().cloned());
            }
        }
        let too_many = |rewritten: &BTreeSet<String>| {
            let all = rewritten.union(&sent).count();
            !rewritten.is_empty()
                && all > CHANGES_ALWAYS_ALLOWED
                && (all * 4 > ledger.len() || all > CHANGES_NEVER_ALLOWED)
        };
        if too_many(&rewritten) {
            // Read before anybody is asked: a copy put back with today's dates
            // changed nothing. Once each: what was held stays so unread.
            let known = |path: &str| before.is_some_and(|held| held.rewritten.contains(path));
            for (path, state) in ledger {
                if rewritten.contains(path) && !known(path) && !vanished.contains(path.as_str()) {
                    let real = scan::to_filesystem(&self.root, path)?;
                    let same = Self::hash_on_disk(&real, Some(state), true).is_ok_and(|found| {
                        found.is_some_and(|(_, hash)| hash == state.content_hash)
                    });
                    if same {
                        rewritten.remove(path);
                    }
                }
            }
        }
        let too_many_rewritten = too_many(&rewritten);
        if !too_many_gone && !too_many_rewritten {
            return Ok(None);
        }
        if !too_many_rewritten {
            rewritten.clear();
            sent.clear();
        }
        let gone = vanished
            .into_iter()
            .filter(|path| !rewritten.contains(*path))
            .map(str::to_owned)
            .collect();
        sent.retain(|path| !rewritten.contains(path));
        Ok(Some(Held {
            since: since.unwrap_or(now - 1),
            answer: None,
            rewritten,
            gone,
            sent,
        }))
    }
}

/// The files of `ledger` whose size or date is not what this machine last saw,
/// and those gone with another in their place named after them.
fn maybe_rewritten(
    on_disk: &BTreeMap<String, DiskFile>,
    ledger: &[&(String, LocalState)],
    vanished: &BTreeSet<&str>,
) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = ledger
        .iter()
        .filter(|(path, state)| {
            on_disk
                .get(path)
                .is_some_and(|file| !state.probably_matches(file.size, file.modified_unix))
        })
        .map(|(path, _)| path.clone())
        .collect();
    if !vanished.is_empty() {
        let replaced = on_disk
            .keys()
            .filter_map(|path| made_from(path, |from| vanished.contains(from)));
        found.extend(replaced.map(str::to_owned));
    }
    found
}
