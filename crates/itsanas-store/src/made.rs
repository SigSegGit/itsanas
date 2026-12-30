//! Folders a person made here before any file is in them. The account knows
//! paths of files and nothing else, so a folder exists once one goes through
//! it: until then it is this machine's word, and no other machine shows it.

use std::collections::BTreeSet;
use std::path::Path;

/// One path per line.
const RECORD: &str = "made";

/// The folders made here.
#[must_use]
pub fn list(dir: &Path) -> BTreeSet<String> {
    crate::path_record::list(dir, RECORD)
}

/// Have the folder `path` here, empty until a file is put in it.
///
/// # Errors
///
/// When no machine could hold a folder of that name, or the record cannot be
/// written.
pub fn add(dir: &Path, path: &str) -> crate::Result<()> {
    crate::path::validate(path)?;
    let _turn = crate::trash::edit();
    let mut made = list(dir);
    if made.insert(path.to_owned()) {
        crate::path_record::save(dir, RECORD, &made)?;
    }
    Ok(())
}

/// The folder `path` was deleted, and those made below it. False when none was
/// made here.
///
/// # Errors
///
/// When the record cannot be written.
pub fn take_out(dir: &Path, path: &str) -> std::io::Result<bool> {
    let _turn = crate::trash::edit();
    let mut made = list(dir);
    let before = made.len();
    let below = format!("{path}/");
    made.retain(|folder| folder != path && !folder.starts_with(&below));
    if made.len() == before {
        return Ok(false);
    }
    crate::path_record::save(dir, RECORD, &made)?;
    Ok(true)
}

/// A folder has another name, with what was made below it.
///
/// # Errors
///
/// When the record cannot be written.
pub fn renamed(dir: &Path, from: &str, to: &str) -> std::io::Result<()> {
    crate::path_record::renamed(dir, RECORD, from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder made here goes with what was made below it, and nothing that
    /// only begins like it. Sabotage: compare without the slash; take any name.
    #[test]
    fn a_folder_made_here_goes_with_what_is_below_it_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let dir = dir.path();
        for folder in ["Trip", "Trip/day", "Tripod"] {
            add(dir, folder).expect("make");
        }
        for bad in ["", "/", "a//b", "../out", "a\nb"] {
            assert!(add(dir, bad).is_err(), "{bad:?} was taken for a folder");
        }
        renamed(dir, "Trip", "Rome").expect("rename");
        let named = |names: &[&str]| -> BTreeSet<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        assert_eq!(list(dir), named(&["Rome", "Rome/day", "Tripod"]));
        add(dir, "Romeo").expect("make");
        assert!(take_out(dir, "Rome").expect("delete"));
        assert!(!take_out(dir, "Rome").expect("delete twice"));
        assert_eq!(list(dir), named(&["Romeo", "Tripod"]));
    }
}
