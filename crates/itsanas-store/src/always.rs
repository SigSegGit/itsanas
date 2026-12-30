//! Files and folders a person asked to have on this machine whatever its limit
//! says: opened on a train, with no network and no other machine up.
//!
//! A path names a file, or a folder and everything below it, what comes there
//! later included. Kept in a small text file beside the store, like
//! [`crate::freed`] and for the same reason: it is read while a round holds the
//! database. Losing it costs a download later, never a file.

use std::collections::BTreeSet;
use std::path::Path;

/// One path per line.
const RECORD: &str = "always";

/// The files and folders always kept on this machine.
#[must_use]
pub fn list(dir: &Path) -> BTreeSet<String> {
    crate::path_record::list(dir, RECORD)
}

/// The entry of `always` that keeps `path` here: itself, or a folder it is in.
/// `Trip` does not keep `Trip-old/a`.
#[must_use]
pub fn by<'a>(always: &'a BTreeSet<String>, path: &str) -> Option<&'a String> {
    if always.is_empty() {
        return None;
    }
    let folders = path.match_indices('/').map(|(at, _)| &path[..at]);
    folders.chain([path]).find_map(|name| always.get(name))
}

/// Keep `path` here from now on, and what of it had been freed here. What is
/// kept already below it is one with it.
///
/// # Errors
///
/// When the path holds a line break or names nothing, or the record cannot be
/// written.
pub fn add(dir: &Path, path: &str) -> std::io::Result<()> {
    let path = path.trim_matches('/');
    if path.is_empty() || path.contains(['\n', '\r']) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "name a file or a folder of the account",
        ));
    }
    {
        let _turn = crate::trash::edit();
        let mut always = list(dir);
        if by(&always, path).is_none() {
            let below = format!("{path}/");
            always.retain(|kept| !kept.starts_with(&below));
            always.insert(path.to_owned());
            crate::path_record::save(dir, RECORD, &always)?;
        }
    }
    let one = BTreeSet::from([path.to_owned()]);
    let freed = crate::freed::list(dir);
    let back: Vec<&str> = freed
        .iter()
        .filter(|freed| by(&one, freed).is_some())
        .map(String::as_str)
        .collect();
    crate::freed::take_out_many(dir, &back)
}

/// `path` follows this machine's limit again. False when it was not in the
/// record by that name.
///
/// # Errors
///
/// When the record cannot be written.
pub fn take_out(dir: &Path, path: &str) -> std::io::Result<bool> {
    let _turn = crate::trash::edit();
    let mut always = list(dir);
    if !always.remove(path.trim_matches('/')) {
        return Ok(false);
    }
    crate::path_record::save(dir, RECORD, &always)?;
    Ok(true)
}

/// A file or a folder has another name: what was kept by the old one is kept by
/// the new.
///
/// # Errors
///
/// When the record cannot be written.
pub fn renamed(dir: &Path, from: &str, to: &str) -> std::io::Result<()> {
    crate::path_record::renamed(dir, RECORD, from, to)
}

/// The files of `from`, a folder kept here, are now in one that has others: each is kept by
/// itself, and what was there already is not.
pub(crate) fn joined(dir: &Path, from: &str, moves: &[(String, String)]) -> std::io::Result<()> {
    let _turn = crate::trash::edit();
    let always = list(dir);
    let mut next = always.clone();
    for (old, new) in moves {
        if by(&always, old).is_some() {
            if by(&next, new).is_none() {
                next.insert(new.clone());
            }
        }
    }
    if next == always {
        return Ok(());
    }
    // Nothing is left under the old name.
    let gone = BTreeSet::from([from.to_owned()]);
    next.retain(|kept| by(&gone, kept).is_none());
    crate::path_record::save(dir, RECORD, &next)
}

/// Those of `paths` nothing keeps here always: what a phone may let go of
/// because it has the original.
#[must_use]
pub fn without<'a>(dir: &Path, paths: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let always = list(dir);
    let paths = paths.into_iter();
    paths.filter(|path| by(&always, path).is_none()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder keeps what is in it and nothing that only begins like it;
    /// asked for whole, it takes the place of what was kept inside. Sabotage:
    /// compare with `starts_with` alone; keep the entries below.
    #[test]
    fn a_folder_always_here_keeps_what_is_in_it_and_nothing_that_begins_like_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dir = dir.path();
        add(dir, "Trip/tickets/a.pdf").expect("a file");
        add(dir, "Trip/").expect("a folder");
        add(dir, "Trip/tickets").expect("in it already");
        let always = list(dir);
        assert_eq!(always, BTreeSet::from(["Trip".to_owned()]));
        assert!(by(&always, "Trip/tickets/a.pdf").is_some());
        assert!(
            by(&always, "Trip-old/a.pdf").is_none(),
            "a folder nobody asked for fills this machine"
        );
        assert!(
            add(dir, "/").is_err(),
            "the whole account was taken for a folder"
        );
        assert!(add(dir, "a\nb").is_err());
        assert!(take_out(dir, "Trip").expect("take out"));
        assert!(!take_out(dir, "Trip").expect("take out twice"));
        assert!(list(dir).is_empty());
    }

    /// What was freed here comes back with the folder it is in, and only that.
    #[test]
    fn a_folder_always_here_takes_back_what_was_freed_in_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dir = dir.path();
        crate::freed::add_many(dir, ["Trip/a.jpg", "Trip-old/b.jpg"]).expect("freed");
        add(dir, "Trip").expect("always");
        assert_eq!(
            crate::freed::list(dir),
            BTreeSet::from(["Trip-old/b.jpg".to_owned()]),
            "a freed file stays away from a folder always here"
        );
    }

    /// Renamed, a file or a folder is kept by its new name.
    #[test]
    fn what_is_always_here_stays_so_under_its_new_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dir = dir.path();
        add(dir, "Trip/a.pdf").expect("a file");
        add(dir, "Tripod").expect("another");
        renamed(dir, "Trip", "Rome").expect("renamed");
        assert_eq!(
            list(dir),
            BTreeSet::from(["Rome/a.pdf".to_owned(), "Tripod".to_owned()])
        );
    }
}
