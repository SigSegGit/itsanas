//! Applies to the account what the folder reports, once each path has gone
//! quiet, in order, and again what was refused for a moment.

use std::collections::HashMap;

use crate::writes::{self, Change, Deletions, Settling, Target};

/// How many times a change is tried: a file an editor still holds open
/// refuses a read for a moment, and one that always refuses is reported.
const TRIES: u32 = 5;

/// The changes on their way to the account.
#[derive(Debug, Default)]
pub struct Keeper {
    settling: Settling,
    deletions: Deletions,
    tries: HashMap<Change, u32>,
}

impl Keeper {
    pub fn push(&mut self, change: Change, now: u64) {
        self.settling.push(change, now);
    }

    /// Apply what is due at `now`, `say` being told what a person should read.
    pub fn turn(&mut self, target: &impl Target, now: u64, mut say: impl FnMut(String)) {
        // What is tried again, before what came after it.
        let mut again = Vec::new();
        let mut due = self.settling.due(now).into_iter();
        let mut wrote = false;
        let mut looked: Option<Vec<String>> = None;
        for change in due.by_ref() {
            // What follows a rename or a deletion is about what it leaves: done
            // before it, it would be undone by it.
            let is_write = matches!(change, Change::Written(_));
            // Thousands may be saved at once: read again only for what goes by
            // what is there.
            let known = match looked
                .take()
                .filter(|_| is_write)
                .map_or_else(|| target.known(), Ok)
            {
                Ok(known) => known,
                Err(error) => {
                    say(format!("could not read the account: {error}"));
                    again.push(change);
                    break;
                }
            };
            let count = writes::deleted_by(&change, &known);
            let is_rename = matches!(change, Change::Renamed { .. });
            if !is_rename && !self.deletions.allow(count, known.len(), now) {
                say(format!(
                    "refused: {change:?} would make too many deletions in an hour. The account keeps these files; stop this program if that is not you."
                ));
                continue;
            }
            match writes::apply(&change, &known, target) {
                Ok(()) => {
                    wrote |= is_write;
                    self.tries.remove(&change);
                    // Said only of what went in: a scratch file was not kept.
                    if !matches!(&change, Change::Written(p) if !writes::may_keep(p)) {
                        say(format!("kept: {change:?}"));
                    }
                }
                Err(error) => {
                    let attempts = self.tries.entry(change.clone()).or_insert(0);
                    *attempts += 1;
                    if *attempts < TRIES && writes::worth_retrying(&error) {
                        again.push(change);
                        if !is_write {
                            break;
                        }
                    } else {
                        say(format!("NOT KEPT in your account: {change:?}: {error}"));
                        self.tries.remove(&change);
                    }
                }
            }
            looked = is_write.then_some(known);
        }
        if wrote && let Err(error) = target.seal() {
            say(format!("what was saved is not sent yet: {error}"));
        }
        again.extend(due);
        self.settling.put_back(again, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io;

    /// An account whose answers are given, and a disk where `held` is open in a
    /// program.
    #[derive(Default)]
    struct Account {
        unreadable: RefCell<u32>,
        /// How many renames it refuses first.
        busy: RefCell<u32>,
        held: RefCell<Vec<String>>,
        done: RefCell<Vec<String>>,
    }

    impl Target for Account {
        fn known(&self) -> io::Result<Vec<String>> {
            let mut left = self.unreadable.borrow_mut();
            if *left > 0 {
                *left -= 1;
                return Err(io::Error::other("the store is busy"));
            }
            Ok(vec!["a".to_owned()])
        }
        fn keep(&self, path: &str) -> io::Result<()> {
            if self.held.borrow().iter().any(|held| held == path) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            self.done.borrow_mut().push(format!("keep {path}"));
            Ok(())
        }
        fn is_folder(&self, _path: &str) -> bool {
            false
        }
        fn remove(&self, paths: &[String]) -> io::Result<()> {
            let paths = paths.join(" ");
            self.done.borrow_mut().push(format!("remove {paths}"));
            Ok(())
        }
        fn rename(&self, moves: &[(String, String)]) -> io::Result<()> {
            let mut left = self.busy.borrow_mut();
            if *left > 0 {
                *left -= 1;
                return Err(io::Error::other("the store is busy"));
            }
            for (from, to) in moves {
                self.done.borrow_mut().push(format!("rename {from}>{to}"));
            }
            Ok(())
        }
    }

    fn written(path: &str) -> Change {
        Change::Written(path.to_owned())
    }

    /// Third audit, 2026-12-27: a save read while the account could not be was
    /// dropped, with every other one due that second. Sabotage: go on to the
    /// next change when the account cannot be read.
    #[test]
    fn red_team_a_save_is_not_dropped_when_the_account_cannot_be_read() {
        let account = Account::default();
        *account.unreadable.borrow_mut() = 2;
        let mut keeper = Keeper::default();
        let gone = Change::Deleted("a".to_owned());
        for change in [written("x"), gone, written("y")] {
            keeper.push(change, 0);
        }
        for now in (2..20).step_by(2) {
            keeper.turn(&account, now, drop);
        }
        assert_eq!(*account.done.borrow(), ["keep x", "remove a", "keep y"]);
    }

    /// A file renamed then saved, the account refusing the rename for a moment:
    /// tried again after the save, it put the old content over it. Sabotage: go
    /// on to the next change when a rename fails.
    #[test]
    fn red_team_a_rename_tried_again_does_not_come_after_the_save_that_followed() {
        let account = Account::default();
        *account.busy.borrow_mut() = 2;
        let mut keeper = Keeper::default();
        let (from, to) = ("a".to_owned(), "b".to_owned());
        keeper.push(Change::Renamed { from, to }, 0);
        keeper.push(written("b"), 0);
        for now in (2..20).step_by(2) {
            keeper.turn(&account, now, drop);
        }
        assert_eq!(*account.done.borrow(), ["rename a>b", "keep b"]);
    }

    /// Sabotage: try for ever, or once.
    #[test]
    fn a_file_that_always_refuses_is_said_after_a_few_tries() {
        let account = Account::default();
        account.held.borrow_mut().push("a".to_owned());
        let mut keeper = Keeper::default();
        keeper.push(written("a"), 0);
        let mut said = Vec::new();
        for now in 0..60 {
            keeper.turn(&account, now, |line| said.push((now, line)));
        }
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].0 >= 8 && said[0].1.starts_with("NOT KEPT"),
            "{said:?}"
        );
    }
}
