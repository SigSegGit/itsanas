//! The list of what is in no sealed log yet, beside the logs of a cold copy.
//!
//! It may be all that is left of what a machine wrote last. One that cannot be
//! read, this time or for good, is set aside under another name before anything
//! takes its place, and is read again each time.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use itsanas_node::Node;
use itsanas_store::catalogue::waiting::{self, Waiting};
use itsanas_store::whole;

use super::WAITING;
use crate::error::{Result, io_at};

/// How the name of a list that could not be read begins.
pub(super) const ASIDE: &str = "waiting.damaged";

/// Whether `name` is that of a list set aside.
pub(super) fn is_aside(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| name.starts_with(ASIDE))
}

/// The lists of a backup, as they were read.
#[derive(Debug, Default)]
pub(super) struct Lists {
    /// What the ones that were read hold.
    pub(super) waiting: Vec<Waiting>,
    /// Whether one could not be read.
    pub(super) unread: bool,
    /// Whether that is so of the one that is to be replaced.
    current_unread: bool,
    /// Those set aside before that were read now.
    aside: Vec<PathBuf>,
}

impl Lists {
    /// None there says that nothing waited, or that a version that knew of none
    /// wrote the backup.
    pub(super) fn read(node: &Node, dir: &Path) -> Result<Self> {
        let mut lists = Self::default();
        let entries = match std::fs::read_dir(dir) {
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(lists),
            entries => entries.map_err(io_at(dir))?,
        };
        for entry in entries {
            let name = entry.map_err(io_at(dir))?.file_name();
            let current = name == WAITING;
            if !current && !is_aside(&name) {
                continue;
            }
            let path = dir.join(name);
            let read = std::fs::read(&path).ok();
            let read = read.and_then(|sealed| waiting::open_waiting(&node.store, &sealed).ok());
            let Some(read) = read else {
                lists.unread = true;
                lists.current_unread |= current;
                continue;
            };
            lists.waiting.extend(read);
            if !current {
                lists.aside.push(path);
            }
        }
        Ok(lists)
    }

    /// Write what `waits`, or that nothing does. After the logs: what was sealed
    /// since the last copy is in them by then.
    pub(super) fn replace(&self, node: &Node, dir: &Path, waits: &[Waiting]) -> Result<()> {
        let path = dir.join(WAITING);
        if self.current_unread {
            let mut aside = dir.join(ASIDE);
            let mut n = 1;
            while aside.symlink_metadata().is_ok() {
                n += 1;
                aside = dir.join(format!("{ASIDE}-{n}"));
            }
            std::fs::rename(&path, &aside).map_err(io_at(&path))?;
        }
        if waits.is_empty() {
            gone(&path)?;
        } else {
            let sealed = waiting::seal_waiting(&node.store, waits)?;
            whole::replace(dir, WAITING, &sealed).map_err(io_at(&path))?;
        }
        // What they hold is in the list now, or in the logs.
        self.aside.iter().try_for_each(|aside| gone(aside))
    }
}

/// Have no file at `path`.
fn gone(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(io_at(path)(why)),
        _ => Ok(()),
    }
}
