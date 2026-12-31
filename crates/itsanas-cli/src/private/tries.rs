//! How often a password may be tried, so that nobody finds one by typing at
//! random: kept in the home, or closing the app would give the tries back.
//!
//! This stops a person at a keyboard. A program that reads the home has the
//! locks themselves, and what stops that one is what each try costs.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use itsanas_crypto::folder::RandomId;
use itsanas_store::private::id_text;
use serde_json::{Value, json};

use crate::failure::Failure;

const FILE: &str = "private-tries";

/// The wrong passwords that cost no wait; each one after doubles it.
const FREE: u32 = 5;
const FIRST_WAIT: u64 = 30;
const MOST_WAIT: u64 = 3600;

/// After this without one, a try typed in a search is forgotten.
const FORGOTTEN: u64 = 3600;

static ONE: Mutex<()> = Mutex::new(());

/// The wrong ones, and when the last was.
type Count = (u32, u64);

#[derive(Debug, Default)]
struct Tries {
    /// Typed in a search set to open hidden folders. One count for all of them:
    /// nobody can say which was meant.
    searched: Count,
    /// By folder.
    wrong: BTreeMap<String, Count>,
}

impl Tries {
    fn read(home: &Path) -> Self {
        let read = std::fs::read(home.join(FILE)).unwrap_or_default();
        let value: Value = serde_json::from_slice(&read).unwrap_or_default();
        let count = |pair: &Value| {
            let wrong = pair[0].as_u64().unwrap_or(0);
            let wrong = u32::try_from(wrong).unwrap_or(u32::MAX - 1);
            (wrong, pair[1].as_u64().unwrap_or(0))
        };
        let wrong = value["wrong"].as_object().into_iter().flatten();
        Self {
            searched: count(&value["searched"]),
            wrong: wrong.map(|(id, one)| (id.clone(), count(one))).collect(),
        }
    }

    fn write(&self, home: &Path) -> std::io::Result<()> {
        let value = json!({ "searched": self.searched, "wrong": self.wrong }).to_string();
        itsanas_store::whole::replace_quick(home, FILE, value.as_bytes())
    }
}

fn with<T>(home: &Path, body: impl FnOnce(&mut Tries) -> T) -> Result<T, Failure> {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut tries = Tries::read(home);
    let done = body(&mut tries);
    // Not written, a try would be free: refused then.
    let written = tries.write(home);
    written.map_err(|error| Failure::Usage(error.to_string()))?;
    Ok(done)
}

/// The count with one more try, or how many seconds to wait before it.
fn once_more((wrong, at): Count, now: u64) -> Result<Count, u64> {
    let wait = match wrong.checked_sub(FREE) {
        Some(more) => (FIRST_WAIT << more.min(16)).min(MOST_WAIT),
        None => 0,
    };
    let left = (at.min(now) + wait).saturating_sub(now);
    if left > 0 {
        return Err(left);
    }
    Ok((wrong.saturating_add(1), now))
}

/// A try counted, which [`give_back`] takes off.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Counted {
    before: Count,
    after: Count,
}

/// Count a password typed in a search, or how many seconds to wait first. The
/// same whatever hidden folders there are, none included: the wait is said, and
/// would tell.
pub(crate) fn search(home: &Path, now: u64) -> Result<Result<Counted, u64>, Failure> {
    with(home, |tries| {
        let before = tries.searched;
        let hours = now.saturating_sub(before.1) / FORGOTTEN;
        let forgotten = u32::try_from(hours).unwrap_or(u32::MAX);
        let after = once_more((before.0.saturating_sub(forgotten), before.1), now)?;
        tries.searched = after;
        Ok(Counted { before, after })
    })
}

/// That try was none: it opened a folder, or was half a word. Those before it
/// still count, or a folder made for it would give them all back.
pub(crate) fn give_back(home: &Path, counted: Counted) -> Result<(), Failure> {
    with(home, |tries| {
        if tries.searched == counted.after {
            tries.searched = counted.before;
        }
    })
}

/// Count a try of the password of `id`, or how many seconds to wait first.
pub(crate) fn begin(home: &Path, id: &RandomId, now: u64) -> Result<Result<(), u64>, Failure> {
    with(home, |tries| {
        let count = tries.wrong.get(&id_text(id)).copied().unwrap_or_default();
        // Counted before it is tried: ended meanwhile, it was one.
        tries.wrong.insert(id_text(id), once_more(count, now)?);
        Ok(())
    })
}

/// The folder `id` was opened: what was tried before is forgotten.
pub(crate) fn opened(home: &Path, id: &RandomId) -> Result<(), Failure> {
    with(home, |tries| {
        tries.wrong.remove(&id_text(id));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// THE ATTACK: a code of four digits, typed until one opens. Three days
    /// of it try 84 of the ten thousand. Sabotage: count nothing, or forget all at once.
    #[test]
    fn red_team_typing_every_code_in_a_search_takes_a_year() {
        let home = tempfile::tempdir().expect("tempdir");
        let home = home.path();
        let mut now = 1_000_000;
        let mut tried = 0;
        while now < 1_000_000 + 3 * 86_400 {
            match search(home, now).expect("counted") {
                Ok(_) => tried += 1,
                Err(wait) => now += wait,
            }
            assert!(tried < 90, "far too many");
        }
        assert!(tried >= 72, "{tried}");
        // A person who mistyped is free again the next day.
        let later = now + 86_400;
        for _ in 0..5 {
            assert!(search(home, later).expect("counted").is_ok());
        }
        assert_eq!(search(home, later).expect("counted").err(), Some(30));
    }

    /// Sabotage: one that opens gives all of them back.
    #[test]
    fn red_team_opening_one_folder_gives_back_no_try_of_another() {
        let home = tempfile::tempdir().expect("tempdir");
        let home = home.path();
        for _ in 0..4 {
            assert!(search(home, 5_000).expect("counted").is_ok());
        }
        for _ in 0..3 {
            let opened = search(home, 5_000).expect("counted").expect("may");
            give_back(home, opened).expect("given back");
        }
        assert!(search(home, 5_000).expect("counted").is_ok());
        assert_eq!(search(home, 5_000).expect("counted").err(), Some(30));
        // Another window tried meanwhile: that one stays counted.
        let one = search(home, 5_030).expect("counted").expect("may");
        assert!(search(home, 5_090).expect("counted").is_ok());
        give_back(home, one).expect("given back");
        assert_eq!(search(home, 5_090).expect("counted").err(), Some(120));
    }

    /// Sabotage: keep the count in memory; or a wait that does not grow.
    #[test]
    fn red_team_wrong_passwords_of_a_folder_wait_longer_and_longer() {
        let home = tempfile::tempdir().expect("tempdir");
        let (home, id) = (home.path(), [7; 16]);
        let mut now = 5_000;
        for _ in 0..5 {
            assert_eq!(begin(home, &id, now).expect("counted"), Ok(()));
        }
        for wait in [30, 60, 120, 240, 480, 960, 1920, 3600, 3600] {
            assert_eq!(begin(home, &id, now).expect("counted"), Err(wait));
            assert_eq!(begin(home, &[8; 16], now).expect("counted"), {
                // Another folder is another count.
                opened(home, &[8; 16]).expect("opened");
                Ok(())
            });
            now += wait;
            assert_eq!(begin(home, &id, now).expect("counted"), Ok(()));
        }
        // A clock set back does not make the wait longer than it was.
        assert_eq!(begin(home, &id, 1_000).expect("counted"), Err(3600));
        opened(home, &id).expect("opened");
        assert_eq!(begin(home, &id, now).expect("counted"), Ok(()));
    }
}
