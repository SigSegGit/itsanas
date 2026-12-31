//! What the search fields are for: finding files, or opening a hidden private
//! folder by its password. A person says which in Settings: guessed from what is
//! typed, an ordinary search would be a try of a password.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde_json::json;

use super::{Door, Result, kept, usage};

/// In a node's home, once "private" is to outlive the session.
const KEPT: &str = "search-private";

/// Unused for this long, the session is over. A phone keeps the application in
/// memory for days, so its end cannot be waited for.
pub(crate) const SESSION: u64 = 15 * 60;

/// The homes whose searches open hidden folders, and when one last did.
static PRIVATE: Mutex<Vec<(PathBuf, u64)>> = Mutex::new(Vec::new());

fn session(home: &Path, now: Option<u64>) {
    let mut homes = PRIVATE.lock().unwrap_or_else(PoisonError::into_inner);
    homes.retain(|(known, _)| known != home);
    homes.extend(now.map(|now| (home.to_owned(), now)));
}

/// Whether what is typed in a search is the password of a hidden folder.
pub(crate) fn is_private(home: &Path, now: u64) -> bool {
    let homes = PRIVATE.lock().unwrap_or_else(PoisonError::into_inner);
    let used = homes.iter().find(|(known, _)| known == home);
    used.is_some_and(|(_, at)| now.checked_sub(*at).is_some_and(|gone| gone < SESSION))
        || home.join(KEPT).is_file()
}

/// Say what searches are for; `keep`: past the session too, for "private" alone.
pub(crate) fn choose(home: &Path, private: bool, keep: bool, now: u64) -> Result<()> {
    let file = home.join(KEPT);
    if private && keep {
        std::fs::write(&file, b"").map_err(usage)?;
    } else if file.is_file() {
        std::fs::remove_file(&file).map_err(usage)?;
    }
    session(home, private.then_some(now));
    Ok(())
}

/// The session is over in `home`: the account closed.
pub(crate) fn ended(home: &Path) {
    session(home, None);
}

/// What Settings shows of it: `{"private","keep"}`.
pub(crate) fn to_json(home: &Path, now: u64) -> String {
    json!({ "private": is_private(home, now), "keep": home.join(KEPT).is_file() }).to_string()
}

/// What was typed in a search, tried on the hidden folders when searches are for
/// that: `{"private","found":[{"id","title"}],"wait"}`, `wait` in seconds.
pub(crate) fn typed(home: &Path, door: Door<'_>, typed: &str, now: u64) -> Result<String> {
    if !is_private(home, now) {
        return Ok(json!({ "private": false, "found": [], "wait": 0 }).to_string());
    }
    session(home, Some(now));
    let (found, wait) = match kept::look(home, door, typed)? {
        Ok(found) => (found, 0),
        Err(wait) => (Vec::new(), wait),
    };
    let row = |open: &std::sync::Arc<super::Open>| json!({ "id": super::id_text(open.id()), "title": open.title });
    let found: Vec<_> = found.iter().map(row).collect();
    Ok(json!({ "private": true, "found": found, "wait": wait }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sabotage: "private" kept though nobody asked, or never left.
    #[test]
    fn a_search_is_for_files_until_said_otherwise_and_again_after_the_session() {
        let home = tempfile::tempdir().expect("tempdir");
        let home = home.path();
        let now = 1_000_000;
        assert!(!is_private(home, now));
        choose(home, true, false, now).expect("chosen");
        assert!(is_private(home, now + SESSION - 1));
        assert!(!is_private(home, now + SESSION), "the session never ends");
        assert!(!is_private(home, now - 1), "a clock set back prolongs it");
        choose(home, true, true, now).expect("chosen");
        assert!(is_private(home, now + 10 * SESSION), "not kept");
        assert_eq!(to_json(home, now), r#"{"keep":true,"private":true}"#);
        // Back to files, there is nothing to keep.
        choose(home, false, true, now).expect("chosen");
        assert!(!is_private(home, now));
        assert_eq!(to_json(home, now), r#"{"keep":false,"private":false}"#);
    }

    /// THE ANNOYANCE THIS IS FOR: a search in words counted as a password.
    /// Sabotage: `typed` without `is_private`.
    #[test]
    fn red_team_a_search_for_files_never_tries_a_password() {
        let home = tempfile::tempdir().expect("tempdir");
        let home = home.path();
        let nobody = |_: &crate::desk::Ask| -> crate::failure::Answer { panic!("asked") };
        for word in 0..50 {
            let said = typed(home, &nobody, &format!("holiday {word}"), 1_000).expect("said");
            assert_eq!(said, r#"{"found":[],"private":false,"wait":0}"#);
        }
        assert!(!home.join("private-tries").exists(), "a try was counted");
    }
}
