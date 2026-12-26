//! When this machine first saw each file of the account's trash.
//!
//! The day a file leaves the trash is written by the machine that put it
//! there, by its own clock. One a month late, as a Raspberry Pi with no clock
//! of its own and no network time has it, put files in a trash that was over
//! before anybody saw them, and the next machine to look deleted them for good.
//! So a file another machine put there is kept until this machine too has
//! counted the days.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use super::{Trashed, markers, rules_here};
use crate::{Store, trash::DAY, vault::Vault};

/// One line per marker, `first_seen_unix<TAB>marker`. Losing it costs days in
/// the trash, never a file.
const SEEN: &str = "trash-seen";

fn read(dir: &Path) -> BTreeMap<String, u64> {
    let text = std::fs::read(dir.join(SEEN)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| {
            let (first, marker) = line.split_once('\t')?;
            Some((marker.to_owned(), first.parse().ok()?))
        })
        .collect()
}

fn write(dir: &Path, seen: &BTreeMap<String, u64>) -> std::io::Result<()> {
    let mut text = String::new();
    for (marker, first) in seen {
        // Writing to a string does not fail.
        let _ = writeln!(text, "{first}\t{marker}");
    }
    crate::whole::replace(dir, SEEN, &text)
}

/// The files of the account's trash whose wait is over at `now`, here: past the
/// day they were given, and, for those another machine put there, seen by this
/// one for as many days as its own rules give. Notes those it sees first.
///
/// # Errors
///
/// When the store or the vault cannot be read, or the note cannot be written.
pub fn due_here(store: &Store, vault: &Vault, now: u64) -> crate::Result<Vec<String>> {
    let here = store.device_id().to_hex();
    let known = read(store.root());
    let mut seen = BTreeMap::new();
    let mut over: BTreeMap<String, bool> = BTreeMap::new();
    let wait = rules_here(store, vault)?.days.saturating_mul(DAY);
    for (marker, Trashed { path, due, by, .. }) in markers(store, vault)? {
        let mut is_over = due <= now;
        if by != here {
            // A clock set back starts the count again.
            let first = known.get(&marker).copied().unwrap_or(now).min(now);
            is_over &= first.saturating_add(wait) <= now;
            seen.insert(marker, first);
        }
        // Put there twice: over when both are.
        *over.entry(path).or_insert(true) &= is_over;
    }
    if seen != known {
        write(store.root(), &seen).map_err(|source| crate::StoreError::io(store.root(), source))?;
    }
    let over = over.into_iter().filter(|(_, over)| *over);
    Ok(over.map(|(path, _)| path).collect())
}
