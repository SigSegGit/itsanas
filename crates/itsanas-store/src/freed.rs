//! Files freed on this machine: still the account's, held by its other
//! machines, and left off this disk until a person keeps them here again.
//!
//! A small text file beside the store, like the trash ([`crate::trash`]) and for
//! the same reason: it is read while a round holds the database. Losing it costs
//! a download, never a file: a freed path it no longer names is written back.

use std::collections::BTreeSet;
use std::path::Path;

/// One freed path per line.
const RECORD: &str = "freed";

/// The paths freed on this machine.
#[must_use]
pub fn list(dir: &Path) -> BTreeSet<String> {
    let text = std::fs::read(dir.join(RECORD)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Record `path` as freed here.
///
/// # Errors
///
/// When the path holds a line break, or the record cannot be written.
pub fn add(dir: &Path, path: &str) -> std::io::Result<()> {
    add_many(dir, [path])
}

/// [`add`] for many paths, the record written once, or not at all when it
/// names them all.
///
/// # Errors
///
/// As [`add`]; none of them is then recorded.
pub fn add_many<'a>(dir: &Path, paths: impl IntoIterator<Item = &'a str>) -> std::io::Result<()> {
    let _turn = crate::trash::edit();
    let mut freed = list(dir);
    let before = freed.len();
    for path in paths {
        if path.contains(['\n', '\r']) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a path with a line break cannot be freed",
            ));
        }
        freed.insert(path.to_owned());
    }
    if freed.len() == before {
        return Ok(());
    }
    save(dir, &freed)
}

/// `path` is kept here again.
///
/// # Errors
///
/// When the record cannot be written.
pub fn take_out(dir: &Path, path: &str) -> std::io::Result<()> {
    take_out_many(dir, &[path])
}

/// [`take_out`] for many paths, the record written once.
///
/// # Errors
///
/// As [`take_out`].
pub fn take_out_many(dir: &Path, paths: &[&str]) -> std::io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let _turn = crate::trash::edit();
    let mut freed = list(dir);
    let before = freed.len();
    for path in paths {
        freed.remove(*path);
    }
    if freed.len() == before {
        return Ok(());
    }
    save(dir, &freed)
}

fn save(dir: &Path, freed: &BTreeSet<String>) -> std::io::Result<()> {
    let mut text = String::new();
    for path in freed {
        text.push_str(path);
        text.push('\n');
    }
    crate::whole::replace(dir, RECORD, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files freed from many calls at once all stay freed: the phone's calls
    /// no longer wait for each other, and two edits of the record read the
    /// same list and the second write dropped the first's path (red team
    /// 2026-12-06).
    #[test]
    fn red_team_files_freed_at_once_all_stay_freed() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let dir = dir.path();
                scope.spawn(move || {
                    for n in 0..25 {
                        add(dir, &format!("{thread}/{n}")).expect("an add failed");
                        take_out(dir, &format!("{thread}/gone")).expect("a take out failed");
                    }
                });
            }
        });
        assert_eq!(list(dir.path()).len(), 200, "a freed file was lost");
    }
}
