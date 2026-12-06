//! The trash: what a person deleted on this machine, and when it is really deleted.
//!
//! # The same on every machine
//!
//! A delete made here, from a phone's screen, a synced folder, the virtual drive
//! or `itsanas rm`, does not write a tombstone. The file stays a live file of the
//! account: same path, same content, same copies, counted in the same space. Only
//! this machine hides it, and only the delay running out, or the person, sends
//! the real delete. So the log and the other machines learn nothing until then,
//! and losing this record loses no file: the failure costs room, never data.
//!
//! # A file next to the store, not a table in it
//!
//! A phone's screen reads the trash while a round holds the store's database,
//! which a second open would refuse. So the record is a small text file in the
//! store's directory, rewritten whole and renamed into place.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use crate::{Store, error::StoreError, vault::Vault};

/// One line per trashed file, `due_unix<TAB>path`.
const RECORD: &str = "trash";

/// How many days a file waits, as a decimal number, when a person set it. Zero
/// turns the trash off: a delete is written at once, as before it existed.
const DAYS: &str = "trash-days";

/// The wait when nobody set one.
pub const DEFAULT_DAYS: u64 = 30;

/// The longest wait a person may set: a little over 27 years, far past any use,
/// and short enough that `days * DAY` never overflows.
pub const MAX_DAYS: u64 = 9_999;

/// Seconds in a day.
pub const DAY: u64 = 24 * 60 * 60;

/// Trashed paths, each with when it is really deleted.
#[must_use]
pub fn list(dir: &Path) -> BTreeMap<String, u64> {
    let text = std::fs::read(dir.join(RECORD)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| {
            let (due, path) = line.split_once('\t')?;
            Some((path.to_owned(), due.parse().ok()?))
        })
        .collect()
}

pub(crate) fn write_all(dir: &Path, name: &str, text: impl AsRef<[u8]>) -> std::io::Result<()> {
    use std::io::Write as _;
    // Renamed into place: a torn file would hide or show the wrong files. The
    // bytes reach the disk before the rename publishes them, or a power cut
    // can leave the new name on an empty file.
    // A name of its own per write: two writers sharing one temporary name
    // each renamed it, and the second found nothing to rename (phone e2e,
    // 2026-12-06, once the phone's calls stopped waiting for each other).
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::fs::create_dir_all(dir)?;
    let temporary = dir.join(format!("{name}.{}-{n}.new", std::process::id()));
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(text.as_ref())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, dir.join(name))?;
    // The rename itself is in the directory, which Unix syncs apart.
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    Ok(())
}

/// One edit of a record at a time in this process: two read the record, each
/// changed it, and the second write dropped the first's change. Shared by
/// every record kept beside the store (the trash, the protected files, the
/// noted trash, the freed files): none of them takes it twice.
pub(crate) fn edit() -> std::sync::MutexGuard<'static, ()> {
    static EDITS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    EDITS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn save(dir: &Path, trashed: &BTreeMap<String, u64>) -> std::io::Result<()> {
    let mut text = String::new();
    for (path, due) in trashed {
        text.push_str(&due.to_string());
        text.push('\t');
        text.push_str(path);
        text.push('\n');
    }
    write_all(dir, RECORD, &text)
}

/// Put `path` in the trash for `days` days from `now`.
///
/// # Errors
///
/// When the record cannot be written, or `path` holds a line break, which
/// would make one line say two things. The file then stays where it was.
pub fn put(dir: &Path, path: &str, now: u64, days: u64) -> std::io::Result<()> {
    put_many(dir, [path], now, days)
}

/// [`put`] for many paths, the record written once. None is put when one of
/// them holds a line break.
///
/// # Errors
///
/// As [`put`].
pub fn put_many<'a>(
    dir: &Path,
    paths: impl IntoIterator<Item = &'a str>,
    now: u64,
    days: u64,
) -> std::io::Result<()> {
    let due = now.saturating_add(days.min(MAX_DAYS).saturating_mul(DAY));
    let _turn = edit();
    let mut trashed = list(dir);
    for path in paths {
        if path.contains(['\n', '\r', '\t']) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a path in the trash holds no tab or line break",
            ));
        }
        trashed.insert(path.to_owned(), due);
    }
    save(dir, &trashed)
}

/// Take `path` out of the trash: it is a file like any other again.
///
/// # Errors
///
/// When the record cannot be written; the file then stays in the trash.
pub fn take_out(dir: &Path, path: &str) -> std::io::Result<()> {
    take_out_many(dir, [path])
}

/// [`take_out`] for many paths, the record written once.
///
/// # Errors
///
/// As [`take_out`].
pub fn take_out_many<'a>(
    dir: &Path,
    paths: impl IntoIterator<Item = &'a str>,
) -> std::io::Result<()> {
    let _turn = edit();
    let mut trashed = list(dir);
    let before = trashed.len();
    for path in paths {
        trashed.remove(path);
    }
    if trashed.len() != before {
        save(dir, &trashed)?;
    }
    Ok(())
}

/// The trashed paths whose delay has run out.
#[must_use]
pub fn due(dir: &Path, now: u64) -> Vec<String> {
    list(dir)
        .into_iter()
        .filter(|(_, due)| *due <= now)
        .map(|(path, _)| path)
        .collect()
}

/// How many days a file waits on this machine.
#[must_use]
pub fn days(dir: &Path) -> u64 {
    std::fs::read_to_string(dir.join(DAYS))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .map_or(DEFAULT_DAYS, |days: u64| days.min(MAX_DAYS))
}

/// Set how many days a file waits, up to [`MAX_DAYS`]; zero turns the trash
/// off. Files already in the trash keep the date they were given.
///
/// # Errors
///
/// When the setting cannot be written; the previous one then stands.
pub fn set_days(dir: &Path, days: u64) -> std::io::Result<()> {
    write_all(dir, DAYS, days.min(MAX_DAYS).to_string())
}

/// What a delete made on this machine became.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    /// The account has no such file: nothing was done.
    Unknown,
    /// Into the account's trash, restorable from any machine until it is due.
    Trashed,
    /// Deleted from every machine.
    Everywhere,
    /// Waiting here for the person to confirm a definitive delete
    /// ([`crate::deletion::Rules::ask_auth`]); hidden on this machine only.
    Waiting,
    /// Gone from this machine only; the account keeps it.
    HereOnly,
}

/// Delete `path` as a person on this machine does, by this machine's rules
/// ([`crate::deletion::rules_here`]): into the account's trash, deleted from
/// every machine, waiting for a confirmation, or let go here only.
///
/// # Errors
///
/// When the log cannot be read, or the trash or the store cannot be written.
pub fn delete(store: &Store, vault: &Vault, path: &str, now: u64) -> crate::Result<Deleted> {
    Ok(delete_many(store, vault, &[path.to_owned()], now)?
        .pop()
        .unwrap_or(Deleted::Unknown))
}

/// [`delete`] for many paths at once: the catalogue built once, the rules read
/// once, and at most one segment sealed for all of them. What each path
/// became, in the order given.
///
/// One segment per file, as each delete wrote its own, pushed a few hundred
/// deletes past the segments a listing walks
/// ([`crate::catalogue::MAX_SEGMENTS_WALKED`]): every listing after came out
/// short.
///
/// # Errors
///
/// When the log cannot be read, or the trash or the store cannot be written.
pub fn delete_many(
    store: &Store,
    vault: &Vault,
    paths: &[String],
    now: u64,
) -> crate::Result<Vec<Deleted>> {
    let known: HashSet<String> = crate::catalogue(store, vault)?
        .files
        .into_iter()
        .map(|file| file.path)
        .collect();
    let is_known = |path: &str| known.contains(path) && !crate::deletion::is_reserved(path);
    let chosen: BTreeSet<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|path| is_known(path))
        .collect();
    let became = if chosen.is_empty() {
        Deleted::Unknown
    } else {
        delete_chosen(store, vault, &chosen, now)?
    };
    Ok(paths
        .iter()
        .map(|path| {
            if is_known(path) {
                became
            } else {
                Deleted::Unknown
            }
        })
        .collect())
}

/// Delete files the account has, all by this machine's rules, which are the
/// same for each.
fn delete_chosen(
    store: &Store,
    vault: &Vault,
    chosen: &BTreeSet<&str>,
    now: u64,
) -> crate::Result<Deleted> {
    let rules = crate::deletion::rules_here(store, vault)?;
    let off = days(store.root()) == 0;
    // `trash days 0` before the rules existed meant "no trash": it still does.
    let direct = rules.mode == crate::deletion::Mode::Direct || rules.days == 0 || off;
    let failed = |error| StoreError::io(chosen.first().copied().unwrap_or_default(), error);
    if direct && rules.ask_auth && !off {
        put_many(store.root(), chosen.iter().copied(), now, MAX_DAYS).map_err(failed)?;
        return Ok(Deleted::Waiting);
    }
    if direct {
        crate::remove_known_many(store, vault, chosen.iter().copied())?;
        store.flush_segment()?;
        return Ok(Deleted::Everywhere);
    }
    if rules.mode == crate::deletion::Mode::Local {
        for path in chosen {
            crate::freed::add(store.root(), path).map_err(|error| StoreError::io(path, error))?;
            store.clear_local_state(path)?;
            store.release(path, now)?;
        }
        return Ok(Deleted::HereOnly);
    }
    for path in chosen {
        crate::deletion::trash_shared(store, path, now, rules.days)?;
    }
    store.flush_segment()?;
    Ok(Deleted::Trashed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_team_records_written_at_once_all_land() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let dir = dir.path();
                scope.spawn(move || {
                    for n in 0..25 {
                        put(dir, &format!("{thread}/{n}"), 1_000, 30).expect("a put failed");
                    }
                    // Records written apart from one another: no turn between
                    // them, only their temporary names.
                    for n in 0..200 {
                        set_days(dir, n).expect("a write failed");
                    }
                });
            }
        });
        assert_eq!(list(dir.path()).len(), 200, "a put was lost");
    }

    #[test]
    fn a_trashed_file_comes_due_after_its_days_and_not_before() {
        let dir = tempfile::tempdir().expect("tempdir");
        put(dir.path(), "a/b.jpg", 1_000, 30).expect("put");
        assert!(
            due(dir.path(), 1_000 + 30 * DAY - 1).is_empty(),
            "deleted before its delay ran out"
        );
        assert_eq!(
            due(dir.path(), 1_000 + 30 * DAY),
            ["a/b.jpg"],
            "never deleted: the space stays taken"
        );
    }

    #[test]
    fn a_restored_file_never_comes_due() {
        let dir = tempfile::tempdir().expect("tempdir");
        put(dir.path(), "a.jpg", 0, 1).expect("put");
        take_out(dir.path(), "a.jpg").expect("take out");
        assert!(
            due(dir.path(), u64::MAX).is_empty(),
            "a restored file was deleted when the delay ran out"
        );
    }

    #[test]
    fn the_wait_is_thirty_days_until_a_person_sets_it_and_stays_in_bounds() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(days(dir.path()), DEFAULT_DAYS);
        set_days(dir.path(), 0).expect("set");
        assert_eq!(
            days(dir.path()),
            0,
            "a person who turned the trash off still has it"
        );
        set_days(dir.path(), u64::MAX).expect("set");
        assert_eq!(days(dir.path()), MAX_DAYS);
        assert!(
            put(dir.path(), "a\nb", 0, 1).is_err(),
            "a line break in a path would trash another file than the one deleted"
        );
    }
}
