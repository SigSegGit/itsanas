//! The files a node keeps in its home, each replaced whole
//! ([`itsanas_store::whole`]). The keystore is not one of them: its pending
//! file must be its owner's alone, so `Node` writes it itself.

use std::io::ErrorKind;
use std::path::Path;

use itsanas_store::whole;

use crate::{NodeError, Result};

/// Put `bytes` at `path`, on the disk before the name shows them.
///
/// # Errors
///
/// When it cannot be written; the file that was there stays as it was.
pub(crate) fn replace(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    in_place(path, bytes.as_ref(), |home, name, bytes| {
        whole::replace(home, name, bytes)
    })
}

/// [`replace`] without waiting for the disk, for a figure that is only shown.
///
/// # Errors
///
/// As [`replace`].
pub(crate) fn replace_quick(path: &Path, bytes: impl AsRef<[u8]>) -> Result<()> {
    in_place(path, bytes.as_ref(), |home, name, bytes| {
        whole::replace_quick(home, name, bytes)
    })
}

fn in_place(
    path: &Path,
    bytes: &[u8],
    write: fn(&Path, &str, &[u8]) -> std::io::Result<()>,
) -> Result<()> {
    let written = match (path.parent(), path.file_name().and_then(|n| n.to_str())) {
        // `whole` makes a missing directory. A home that is gone, erased with
        // its account or on a key pulled out, must not come back.
        (Some(home), Some(name)) if home.is_dir() => write(home, name, bytes),
        _ => Err(ErrorKind::NotFound.into()),
    };
    written.map_err(|source| NodeError::Io {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A round that ends after the home was erased brings nothing back.
    /// Sabotage: drop the `is_dir` guard.
    #[test]
    fn a_home_that_is_gone_is_not_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("node");
        assert!(replace(&home.join("config"), b"x").is_err());
        assert!(replace_quick(&home.join("usage.state"), b"x").is_err());
        assert!(!home.exists(), "an erased home came back");

        std::fs::create_dir(&home).unwrap();
        replace(&home.join("config"), b"x").unwrap();
        assert_eq!(std::fs::read(home.join("config")).unwrap(), b"x");
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1, "a leftover");
    }
}
