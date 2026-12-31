//! Writing a small file whole: beside its place, then renamed into it, so a
//! reader finds the old bytes or the new ones and never half of either. The
//! one way every crate of the workspace replaces a file it keeps.

use std::io::{Result, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// The end of the name a file has while it is written.
const PENDING: &str = "new";

/// Put `bytes` in `dir`/`name`, on the disk before the name shows them: a
/// power cut leaves the old file or the new one.
///
/// # Errors
///
/// When the directory cannot be made, or the file written or renamed. The
/// file that was there stays as it was.
pub fn replace(dir: &Path, name: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    write(dir, name, bytes.as_ref(), true)
}

/// [`replace`] without waiting for the disk, for what is only shown or is
/// written again soon: after a power cut the file may be empty.
///
/// # Errors
///
/// As [`replace`].
pub fn replace_quick(dir: &Path, name: &str, bytes: impl AsRef<[u8]>) -> Result<()> {
    write(dir, name, bytes.as_ref(), false)
}

/// How many files [`replace_many`] waits for the disk with at once: a disk
/// writes the files several ask for together in about the time of one.
const TOGETHER: usize = 8;

/// [`replace`] for many files of `dir`, each on the disk before its name shows
/// it; 3,000 files of 64 KiB take less than half the time of one by one.
///
/// # Errors
///
/// As [`replace`]: a file named before the one that failed is in place, whole.
pub fn replace_many(dir: &Path, files: &[(String, Vec<u8>)]) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let share = files.len().div_ceil(TOGETHER);
    std::thread::scope(|scope| {
        let working: Vec<_> = files
            .chunks(share)
            .map(|files| {
                scope.spawn(move || {
                    files
                        .iter()
                        .try_for_each(|(name, bytes)| put(dir, name, bytes, true))
                })
            })
            .collect();
        // Every one is waited for, whichever fails.
        let ended: Vec<Result<()>> = working
            .into_iter()
            .map(|thread| {
                thread
                    .join()
                    .unwrap_or_else(|_| Err(std::io::Error::other("a write ended half way")))
            })
            .collect();
        ended.into_iter().collect::<Result<()>>()
    })?;
    settle_names(dir)
}

fn write(dir: &Path, name: &str, bytes: &[u8], synced: bool) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    put(dir, name, bytes, synced)?;
    if synced { settle_names(dir) } else { Ok(()) }
}

/// Have the disk hold the names in `dir`: a rename is in the directory, which
/// Unix syncs apart.
///
/// # Errors
///
/// The disk's.
#[cfg(unix)]
pub fn settle_names(dir: &Path) -> Result<()> {
    settled(std::fs::File::open(dir).and_then(|dir| dir.sync_all()))
}

/// Nothing to do: the rename is all there is here.
///
/// # Errors
///
/// None.
#[cfg(not(unix))]
pub const fn settle_names(_dir: &Path) -> Result<()> {
    Ok(())
}

/// Write one file beside its place and rename it in.
fn put(dir: &Path, name: &str, bytes: &[u8], synced: bool) -> Result<()> {
    // A name of its own per write: two writers sharing one temporary name
    // each renamed it, and the second found nothing to rename (phone e2e,
    // 2026-12-06, once the phone's calls stopped waiting for each other).
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let pending = dir.join(format!("{name}.{}-{n}.{PENDING}", std::process::id()));
    let written = (|| {
        let mut file = std::fs::File::create(&pending)?;
        file.write_all(bytes)?;
        if synced {
            file.sync_all()?;
        }
        drop(file);
        std::fs::rename(&pending, dir.join(name))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&pending);
    }
    written
}

/// What a sync of the directory after the rename came to. Some network and
/// FUSE filesystems have no such sync: the new file is in place, and saying it
/// failed would make its writer act on the old one.
#[cfg(any(unix, test))]
fn settled(synced: Result<()>) -> Result<()> {
    use std::io::ErrorKind::{InvalidInput, Unsupported};
    match synced {
        Err(error) if matches!(error.kind(), Unsupported | InvalidInput) => Ok(()),
        synced => synced,
    }
}

/// Remove what a write cut short left in `dir`: files named as [`replace`]
/// names them, by another process than this one. For a start, when no other
/// process writes there.
pub fn sweep(dir: &Path) {
    let mine = format!("{}-", std::process::id());
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let left = name
            .to_str()
            .and_then(|name| name.strip_suffix(PENDING)?.strip_suffix('.'))
            .and_then(|name| name.rsplit_once('.'))
            .is_some_and(|(_, tag)| {
                !tag.starts_with(&mine)
                    && tag.split_once('-').is_some_and(|(process, n)| {
                        process.parse::<u32>().is_ok() && n.parse::<u64>().is_ok()
                    })
            });
        if left && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sabotage: hand back whatever the sync answered.
    #[test]
    fn a_directory_that_cannot_be_synced_is_no_failed_write() {
        use std::io::{Error, ErrorKind};
        for kind in [ErrorKind::Unsupported, ErrorKind::InvalidInput] {
            assert!(settled(Err(Error::from(kind))).is_ok(), "{kind}");
        }
        assert!(settled(Err(Error::from(ErrorKind::StorageFull))).is_err());
        assert!(settled(Ok(())).is_ok());
    }

    /// More files than are waited for together, one of which cannot be put in
    /// place: it is said, the others are whole, and nothing is left beside
    /// them. Sabotage: answer with the first of the shares.
    #[test]
    fn many_files_are_written_whole_and_one_that_fails_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let mut files: Vec<(String, Vec<u8>)> =
            (0..20_u8).map(|n| (format!("f{n}"), vec![n; 9])).collect();
        replace_many(dir.path(), &files).unwrap();
        replace_many(dir.path(), &[]).unwrap();
        for (name, bytes) in &files {
            assert_eq!(&std::fs::read(dir.path().join(name)).unwrap(), bytes);
        }
        std::fs::create_dir(dir.path().join("taken")).unwrap();
        files.push(("taken".to_owned(), Vec::new()));
        assert!(replace_many(dir.path(), &files).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 21);
    }

    #[test]
    fn a_sweep_takes_what_another_process_left_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let other = std::process::id().wrapping_add(1);
        let mine = format!("control.{}-3.new", std::process::id());
        let left = format!("control.{other}-0.new");
        for name in ["control", "photo.new", "a.b-c.new", &mine, &left] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        replace(dir.path(), "control", b"whole").unwrap();
        sweep(dir.path());
        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let mut kept = vec![
            "a.b-c.new".to_owned(),
            "control".to_owned(),
            mine,
            "photo.new".to_owned(),
        ];
        kept.sort();
        assert_eq!(
            names, kept,
            "a file somebody named was swept, or a leftover kept"
        );
        assert_eq!(std::fs::read(dir.path().join("control")).unwrap(), b"whole");
    }
}
