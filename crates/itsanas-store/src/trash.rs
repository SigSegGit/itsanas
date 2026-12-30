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
//!
//! # Whose word a line is
//!
//! A line that comes due deletes a file on every machine, and any program of
//! this person can write the file. So each line carries a proof made with a key
//! of the account (`Store::trash_proof`), which a program without the
//! passphrase cannot make: [`due`] leaves
//! out the lines without one. Up to 0.1.30 no line had a proof; [`prove_all`] gives them one.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::{Known, Store, error::StoreError, vault::Vault};

/// One line per trashed file, `due_unix<TAB>path<TAB>proof`; without the last
/// field when it was written before the proofs.
const RECORD: &str = "trash";

/// What each of them held when it was put there, `content<TAB>path`, in a file
/// of its own: a version before 0.1.35 reads the record's lines as they were.
const CONTENT: &str = "trash-content";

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

/// What the record says of one path.
struct Line {
    due: u64,
    /// The proof as it was read, right or wrong.
    proof: Option<blake3::Hash>,
}

type Lines = BTreeMap<String, Line>;

fn read(dir: &Path) -> Lines {
    let text = std::fs::read(dir.join(RECORD)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| {
            let (due, rest) = line.split_once('\t')?;
            let proved = rest
                .rsplit_once('\t')
                .and_then(|(path, proof)| Some((path, blake3::Hash::from_hex(proof).ok()?)));
            let (path, proof) = proved.map_or((rest, None), |(path, proof)| (path, Some(proof)));
            let due = due.parse().ok()?;
            Some((path.to_owned(), Line { due, proof }))
        })
        .collect()
}

/// Trashed paths, each with when it is really deleted.
#[must_use]
pub fn list(dir: &Path) -> BTreeMap<String, u64> {
    let lines = read(dir).into_iter();
    lines.map(|(path, line)| (path, line.due)).collect()
}

impl Store {
    /// What proves this account's program on this machine put `path` in the
    /// trash until `due`.
    fn trash_proof(&self, path: &str, due: u64) -> blake3::Hash {
        blake3::Hasher::new_keyed(self.trash_key().expose())
            .update(self.device_id().as_bytes())
            .update(&due.to_le_bytes())
            .update(path.as_bytes())
            .finalize()
    }

    fn wrote(&self, path: &str, line: &Line) -> bool {
        // Compared in constant time, by blake3.
        line.proof == Some(self.trash_proof(path, line.due))
    }
}

/// Paths in the record whose line nothing proves: written before the proofs,
/// or by another program.
#[must_use]
pub fn unproved(store: &Store) -> BTreeSet<String> {
    read(store.root())
        .into_iter()
        .filter(|(path, line)| !store.wrote(path, line))
        .map(|(path, _)| path)
        .collect()
}

/// Give every line of the record a proof: for a machine where another program
/// could delete the files anyway, so the lines of an older version count.
///
/// # Errors
///
/// When the record cannot be written.
pub fn prove_all(store: &Store) -> std::io::Result<()> {
    let _turn = edit();
    let mut lines = read(store.root());
    let mut any = false;
    for (path, line) in &mut lines {
        if !store.wrote(path, line) {
            line.proof = Some(store.trash_proof(path, line.due));
            any = true;
        }
    }
    if any {
        save(store.root(), &lines)?;
    }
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

fn save(dir: &Path, trashed: &Lines) -> std::io::Result<()> {
    let mut text = String::new();
    for (path, line) in trashed {
        text.push_str(&line.due.to_string());
        text.push('\t');
        text.push_str(path);
        if let Some(proof) = &line.proof {
            text.push('\t');
            text.push_str(&proof.to_hex());
        }
        text.push('\n');
    }
    crate::whole::replace(dir, RECORD, &text)
}

/// Put `path` in the trash for `days` days from `now`.
///
/// # Errors
///
/// When the record cannot be written, or `path` holds a line break, which
/// would make one line say two things. The file then stays where it was.
pub fn put(store: &Store, path: &str, now: u64, days: u64) -> std::io::Result<()> {
    put_many(store, [path], now, days)
}

/// [`put`] for many paths, the record written once. None is put when one of
/// them holds a line break.
///
/// # Errors
///
/// As [`put`].
pub fn put_many<'a>(
    store: &Store,
    paths: impl IntoIterator<Item = &'a str>,
    now: u64,
    days: u64,
) -> std::io::Result<()> {
    let held = |path: &'a str| {
        let entry = store.stat(path).ok().flatten();
        (path, entry.map(|entry| entry.content_hash))
    };
    put_known(store, paths.into_iter().map(held), now, days)
}

/// [`put_many`], with what each file holds as the account's listing shows it.
fn put_known<'a>(
    store: &Store,
    files: impl IntoIterator<Item = (&'a str, Option<[u8; 32]>)>,
    now: u64,
    days: u64,
) -> std::io::Result<()> {
    let due = now.saturating_add(days.min(MAX_DAYS).saturating_mul(DAY));
    let _turn = edit();
    let mut trashed = read(store.root());
    let mut content = contents(store.root());
    content.retain(|path, _| trashed.contains_key(path));
    for (path, holds) in files {
        if path.contains(['\n', '\r', '\t']) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a path in the trash holds no tab or line break",
            ));
        }
        let proof = Some(store.trash_proof(path, due));
        trashed.insert(path.to_owned(), Line { due, proof });
        content.remove(path);
        content.extend(holds.map(|holds| (path.to_owned(), holds.into())));
    }
    let mut text = String::new();
    for (path, holds) in &content {
        let _ = writeln!(text, "{}\t{path}", holds.to_hex());
    }
    // First: a line whose content is not known is the one of an older version.
    crate::whole::replace(store.root(), CONTENT, &text)?;
    save(store.root(), &trashed)
}

fn contents(dir: &Path) -> BTreeMap<String, blake3::Hash> {
    let text = std::fs::read(dir.join(CONTENT)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| {
            let (holds, path) = line.split_once('\t')?;
            Some((path.to_owned(), blake3::Hash::from_hex(holds).ok()?))
        })
        .collect()
}

/// Take out of the trash each file that is another than the one put there,
/// `now_holds` saying what one holds: written since, here or elsewhere. Left
/// there, the new file was shown nowhere on this machine, and confirming the
/// old delete deleted it from every one.
///
/// # Errors
///
/// When the record cannot be written.
pub fn take_out_changed(
    dir: &Path,
    now_holds: impl Fn(&str) -> Option<[u8; 32]>,
) -> std::io::Result<()> {
    let content = contents(dir);
    if content.is_empty() {
        return Ok(());
    }
    let changed: Vec<String> = list(dir)
        .into_keys()
        .filter(|path| {
            let put = content.get(path);
            put.is_some_and(|put| now_holds(path).is_some_and(|now| *put != now))
        })
        .collect();
    take_out_many(dir, changed.iter().map(String::as_str))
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
    let mut trashed = read(dir);
    let before = trashed.len();
    for path in paths {
        trashed.remove(path);
    }
    if trashed.len() != before {
        save(dir, &trashed)?;
    }
    Ok(())
}

/// The trashed paths whose delay has run out, those nothing proves left out.
#[must_use]
pub fn due(store: &Store, now: u64) -> Vec<String> {
    read(store.root())
        .into_iter()
        .filter(|(path, line)| line.due <= now && store.wrote(path, line))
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
    crate::whole::replace(dir, DAYS, days.min(MAX_DAYS).to_string())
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
/// One segment per file, as each delete wrote its own, made a few hundred
/// deletes a few hundred segments, which every listing after has to open.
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
    let known: BTreeMap<String, Known> = crate::catalogue(store, vault)?
        .files
        .into_iter()
        .map(|file| (file.path.clone(), file))
        .collect();
    let is_known = |path: &str| known.contains_key(path) && !crate::deletion::is_reserved(path);
    let chosen: BTreeMap<&str, &Known> = paths
        .iter()
        .filter(|path| is_known(path))
        .map(|path| (path.as_str(), &known[path]))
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

/// Whether a delete made here passes by no trash, by the rules of this machine
/// ([`crate::deletion::rules_here`]). `trash days 0` before the rules existed
/// meant "no trash": it still does. A machine that lets go for itself never
/// deletes elsewhere, whatever its trash was set to before.
#[must_use]
pub fn has_no_trash(store: &Store, rules: &crate::deletion::Rules) -> bool {
    use crate::deletion::Mode;
    rules.mode != Mode::Local
        && (rules.mode == Mode::Direct || rules.days == 0 || days(store.root()) == 0)
}

/// Delete files the account has, all by this machine's rules, which are the
/// same for each.
fn delete_chosen(
    store: &Store,
    vault: &Vault,
    chosen: &BTreeMap<&str, &Known>,
    now: u64,
) -> crate::Result<Deleted> {
    let rules = crate::deletion::rules_here(store, vault)?;
    let off = days(store.root()) == 0;
    let direct = has_no_trash(store, &rules);
    let failed = |error| StoreError::io(chosen.keys().next().copied().unwrap_or_default(), error);
    if direct && rules.ask_auth && !off {
        let files = chosen
            .iter()
            .map(|(path, known)| (*path, Some(known.content_hash)));
        put_known(store, files, now, MAX_DAYS).map_err(failed)?;
        return Ok(Deleted::Waiting);
    }
    if direct {
        crate::remove_known_many(store, vault, chosen.keys().copied())?;
        store.flush_segment()?;
        return Ok(Deleted::Everywhere);
    }
    if rules.mode == crate::deletion::Mode::Local {
        crate::freed::add_many(store.root(), chosen.keys().copied()).map_err(failed)?;
        // The ledger keeps its entry: that is how the synced folder's next pass
        // knows the plain copy is still to be removed.
        let going = store.letting_go(chosen.keys().copied(), now)?;
        for path in chosen.keys() {
            going.release(path)?;
        }
        return Ok(Deleted::HereOnly);
    }
    // As listed, its content here or not: the version deleted goes with it, or
    // an edit another machine made meanwhile would be deleted with the file.
    for known in chosen.values() {
        crate::deletion::trash_shared_known(store, known, now, rules.days)?;
    }
    store.flush_segment()?;
    Ok(Deleted::Trashed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().expect("tempdir");
        let user = UserKeys::derive(&MasterSecret::from_bytes([7; 32]));
        let device = DeviceKeys::from_seed(&SecretBytes::new([8; 32]));
        let store = Store::open(dir.path(), user, device).expect("store");
        (dir, store)
    }

    #[test]
    fn red_team_records_written_at_once_all_land() {
        let (dir, store) = store();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let (dir, store) = (dir.path(), &store);
                scope.spawn(move || {
                    for n in 0..25 {
                        put(store, &format!("{thread}/{n}"), 1_000, 30).expect("a put failed");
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
        let (_dir, store) = store();
        put(&store, "a/b.jpg", 1_000, 30).expect("put");
        assert!(
            due(&store, 1_000 + 30 * DAY - 1).is_empty(),
            "deleted before its delay ran out"
        );
        assert_eq!(
            due(&store, 1_000 + 30 * DAY),
            ["a/b.jpg"],
            "never deleted: the space stays taken"
        );
    }

    /// A line keeps its proof when another path is put in or taken out, one
    /// without is not due until it is given one, and a proof made for a date
    /// proves no other. Sabotage: a proof that leaves the date out.
    #[test]
    fn red_team_a_line_nothing_proves_is_never_due() {
        let (dir, store) = store();
        put(&store, "a", 0, 1).expect("put");
        put(&store, "b", 0, 1).expect("put");
        put(&store, "c", 0, 1).expect("put");
        take_out(dir.path(), "c").expect("take out");
        assert_eq!(due(&store, DAY), ["a", "b"]);

        let record = dir.path().join(RECORD);
        let written = std::fs::read_to_string(&record).expect("record");
        let sooner = written.replace(&DAY.to_string(), "5");
        std::fs::write(&record, format!("{sooner}5\told.jpg\n")).expect("write");
        assert!(due(&store, u64::MAX).is_empty(), "deleted on a file's word");
        assert_eq!(list(dir.path()).len(), 3, "a line is no longer shown");
        assert_eq!(unproved(&store).len(), 3);

        prove_all(&store).expect("prove");
        assert_eq!(due(&store, 5), ["a", "b", "old.jpg"]);
    }

    #[test]
    fn a_restored_file_never_comes_due() {
        let (dir, store) = store();
        put(&store, "a.jpg", 0, 1).expect("put");
        take_out(dir.path(), "a.jpg").expect("take out");
        assert!(
            due(&store, u64::MAX).is_empty(),
            "a restored file was deleted when the delay ran out"
        );
    }

    #[test]
    fn the_wait_is_thirty_days_until_a_person_sets_it_and_stays_in_bounds() {
        let (dir, store) = store();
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
            put(&store, "a\nb", 0, 1).is_err(),
            "a line break in a path would trash another file than the one deleted"
        );
    }
}
