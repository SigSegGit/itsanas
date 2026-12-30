//! Files and folders a person asked to have on this machine whatever its limit
//! says: opened on a train, with no network and no other machine up.
//!
//! A path names a file, or a folder and everything below it, what comes there
//! later included. Kept in a small text file beside the store, like
//! [`crate::freed`] and for the same reason: it is read while a round holds the
//! database. Losing it costs a download later, never a file.

use std::collections::BTreeSet;
use std::path::Path;

use crate::catalogue::Presence;
use crate::{Store, Vault};

/// One path per line.
const RECORD: &str = "always";

/// The files and folders always kept on this machine.
#[must_use]
pub fn list(dir: &Path) -> BTreeSet<String> {
    let text = std::fs::read(dir.join(RECORD)).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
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
            save(dir, &always)?;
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
    save(dir, &always)?;
    Ok(true)
}

/// A file or a folder has another name: what was kept by the old one is kept by
/// the new.
///
/// # Errors
///
/// When the record cannot be written.
pub fn renamed(dir: &Path, from: &str, to: &str) -> std::io::Result<()> {
    let _turn = crate::trash::edit();
    let always = list(dir);
    let (from, to) = (from.trim_matches('/'), to.trim_matches('/'));
    let next: BTreeSet<String> = always
        .iter()
        .map(|kept| match kept.strip_prefix(from) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{to}{rest}"),
            _ => kept.clone(),
        })
        .collect();
    if next == always {
        return Ok(());
    }
    save(dir, &next)
}

/// Whether a file always kept here is not here yet. A pull takes in what the
/// logs say anew, and this one may be old: a round has to go and fetch it.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn lacks(store: &Store, vault: &Vault) -> crate::Result<bool> {
    let always = list(store.root());
    if always.is_empty() {
        return Ok(false);
    }
    let freed = crate::freed::list(store.root());
    let files = crate::catalogue::catalogue(store, vault)?.files;
    Ok(files.iter().any(|file| {
        file.presence != Presence::Local
            && by(&always, &file.path).is_some()
            && !freed.contains(&file.path)
    }))
}

fn save(dir: &Path, always: &BTreeSet<String>) -> std::io::Result<()> {
    let mut text = String::new();
    for path in always {
        text.push_str(path);
        text.push('\n');
    }
    crate::whole::replace(dir, RECORD, &text)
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
