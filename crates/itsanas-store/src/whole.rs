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

fn write(dir: &Path, name: &str, bytes: &[u8], synced: bool) -> Result<()> {
    // A name of its own per write: two writers sharing one temporary name
    // each renamed it, and the second found nothing to rename (phone e2e,
    // 2026-12-06, once the phone's calls stopped waiting for each other).
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    std::fs::create_dir_all(dir)?;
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
        return written;
    }
    // The rename itself is in the directory, which Unix syncs apart.
    #[cfg(unix)]
    if synced {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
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
