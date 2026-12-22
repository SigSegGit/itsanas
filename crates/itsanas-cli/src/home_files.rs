//! The small files a node's home carries between its processes, each replaced
//! whole ([`itsanas_store::whole`]). A home that is gone, erased with its
//! account or on a key pulled out, is never made again by one of them.

use std::io::{ErrorKind, Result};
use std::path::Path;

use itsanas_store::whole;

/// Put `bytes` in the file `name` of `home`, on the disk before the name shows
/// them.
pub(crate) fn replace(home: &Path, name: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    there(home)?;
    whole::replace(home, name, bytes)
}

/// [`replace`] without waiting for the disk, for what is only shown or written
/// again soon.
pub(crate) fn replace_quick(home: &Path, name: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    there(home)?;
    whole::replace_quick(home, name, bytes)
}

fn there(home: &Path) -> Result<()> {
    if home.is_dir() {
        Ok(())
    } else {
        Err(ErrorKind::NotFound.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A snapshot or a job's result written after the home was erased brings
    /// nothing back. Sabotage: drop the check that the home is there.
    #[test]
    fn a_file_of_an_erased_home_does_not_bring_it_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("me");
        assert!(replace(&home, "control", "x").is_err());
        assert!(replace_quick(&home, "status.snapshot", "x").is_err());
        assert!(!home.exists(), "an erased home came back");
    }
}
