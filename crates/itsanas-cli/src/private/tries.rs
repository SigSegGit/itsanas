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

/// What is typed in a search is tried this many times at once, then once every
/// [`EVERY`]: 720 a day, and whoever only searches notices nothing.
const SEARCHES: u64 = 20;
const EVERY: u64 = 120;

/// The wrong passwords of a folder that cost no wait; each one after doubles it.
const FREE: u32 = 5;
const FIRST_WAIT: u64 = 30;
const MOST_WAIT: u64 = 3600;

static ONE: Mutex<()> = Mutex::new(());

#[derive(Debug, Default)]
struct Tries {
    /// The searches that tried a password, and when that was last counted.
    searches: (u64, u64),
    /// By folder: the wrong ones in a row, and when the last was.
    wrong: BTreeMap<String, (u32, u64)>,
}

impl Tries {
    fn read(home: &Path) -> Self {
        let read = std::fs::read(home.join(FILE)).unwrap_or_default();
        let value: Value = serde_json::from_slice(&read).unwrap_or_default();
        let pair = |pair: &Value| (pair[0].as_u64().unwrap_or(0), pair[1].as_u64().unwrap_or(0));
        let wrong = value["wrong"].as_object().into_iter().flatten();
        let wrong = wrong.map(|(id, tries)| {
            let (wrong, at) = pair(tries);
            (
                id.clone(),
                (u32::try_from(wrong).unwrap_or(u32::MAX - 1), at),
            )
        });
        Self {
            searches: pair(&value["searches"]),
            wrong: wrong.collect(),
        }
    }

    fn write(&self, home: &Path) -> std::io::Result<()> {
        let value = json!({ "searches": self.searches, "wrong": self.wrong }).to_string();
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

/// Whether what was typed in a search may be tried now; this counts it.
pub(crate) fn search(home: &Path, now: u64) -> Result<bool, Failure> {
    with(home, |tries| {
        let (used, at) = tries.searches;
        // A clock set back gives nothing, and holds nothing for ever.
        let back = now.saturating_sub(at) / EVERY;
        let used = used.saturating_sub(back);
        let at = if used == 0 || at > now {
            now
        } else {
            at + back * EVERY
        };
        let may = used < SEARCHES;
        tries.searches = (used + u64::from(may), at);
        may
    })
}

/// Count a try of the password of `id`, or how many seconds to wait first.
pub(crate) fn begin(home: &Path, id: &RandomId, now: u64) -> Result<Result<(), u64>, Failure> {
    with(home, |tries| {
        let (wrong, at) = tries.wrong.get(&id_text(id)).copied().unwrap_or_default();
        let wait = match wrong.checked_sub(FREE) {
            Some(more) => (FIRST_WAIT << more.min(16)).min(MOST_WAIT),
            None => 0,
        };
        let left = (at.min(now) + wait).saturating_sub(now);
        if left > 0 {
            return Err(left);
        }
        // Counted before it is tried: ended meanwhile, it was one.
        tries.wrong.insert(id_text(id), (wrong + 1, now));
        Ok(())
    })
}

/// The folder `id` was opened: what was tried before is forgotten.
pub(crate) fn opened(home: &Path, id: &RandomId) -> Result<(), Failure> {
    with(home, |tries| {
        tries.wrong.remove(&id_text(id));
    })
}

/// A search opened the folder `id`: that try was none. Those before it still
/// count, or a folder made for it would give them all back.
pub(crate) fn found(home: &Path, id: &RandomId) -> Result<(), Failure> {
    with(home, |tries| {
        tries.wrong.remove(&id_text(id));
        tries.searches.0 = tries.searches.0.saturating_sub(1);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sabotage: do not count a search, give all back at once, or when any
    /// folder opens.
    #[test]
    fn red_team_typing_at_random_in_a_search_soon_tries_nothing() {
        let home = tempfile::tempdir().expect("tempdir");
        let home = home.path();
        let half_a_day = (1_000_000..1_043_200).step_by(30);
        let tried = half_a_day.filter(|now| search(home, *now).expect("counted"));
        assert_eq!(tried.count(), 20 + 359);
        // Opening another folder gives no try back.
        opened(home, &[1; 16]).expect("opened");
        assert!(!search(home, 1_043_160).expect("counted"));
        // One that opened something was not a guess.
        assert!(search(home, 1_043_280).expect("counted"));
        found(home, &[1; 16]).expect("found");
        assert!(search(home, 1_043_280).expect("counted"));
        assert!(!search(home, 1_043_280).expect("counted"));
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
