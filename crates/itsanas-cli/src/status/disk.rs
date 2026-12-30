//! What this node takes on the disk, and whether its disk can hold what it
//! pledged.

use std::{fmt::Write as _, path::Path};

use crate::{config::format_size, error::Result, node::Node};

/// What this node is costing the disk, in the three parts a person can act on.
///
/// # Why this is measured and not implied
///
/// `keep` bounds one of these numbers and reads as though it bounds the disk.
/// On the trial device it did not, and by a factor of twenty: told to keep 200
/// KiB, the node's directory held 4.3 MiB — 907 KiB of content, and the rest
/// index and vault. Somebody deciding whether this fits on a phone needs the
/// total, and the breakdown to know which setting moves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DiskUse {
    /// This account's own content. The number `keep` bounds.
    mine: u64,
    /// Sealed data held for other people, and this account's own log relayed
    /// between its devices. The number `pledge` bounds.
    vault: u64,
    /// The databases: the index and the vault's own store.
    ///
    /// Bounded by nothing, and proportional to the number of files and log
    /// entries rather than to their size. On a nearly empty account it is most
    /// of the total.
    indexes: u64,
    /// The room kept for the rest of the pledge, taken from the disk already.
    set_aside: u64,
}

impl DiskUse {
    const fn total(self) -> u64 {
        self.mine
            .saturating_add(self.vault)
            .saturating_add(self.indexes)
            .saturating_add(self.set_aside)
    }
}

/// Measure it.
///
/// Only the files sitting directly in the store and vault directories are
/// stat'ed — the databases. Content is already counted, and walking a blob
/// store of a million files to add up what the index already knows would make
/// `status` cost a minute on the machines that most need it.
fn disk_use(node: &Node) -> Result<DiskUse> {
    fn databases(root: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(root) else {
            return 0;
        };
        entries
            .flatten()
            // As large as the pledge: counted here, a phone's indexes took
            // 8.8 GiB (2026-12-30).
            .filter(|entry| entry.file_name() != itsanas_node::pledges::RESERVE_FILE)
            .filter_map(|entry| entry.metadata().ok())
            .filter(std::fs::Metadata::is_file)
            .map(|metadata| metadata.len())
            .sum()
    }

    Ok(DiskUse {
        mine: node.store.stats()?.bytes_on_disk,
        vault: node.vault.stats()?.bytes,
        indexes: databases(node.store.root()) + databases(&node.vault_dir()),
        set_aside: itsanas_node::pledges::reserved(&node.vault_dir()),
    })
}

/// Free space on the vault's disk as the pledge sees it: the reserve file
/// (`reserve = on`) holds this node's own pledge, so it counts as free to it.
pub(crate) fn free_for_pledge(node: &Node) -> Option<u64> {
    fs4::available_space(node.vault_dir())
        .ok()
        .map(|free| free.saturating_add(itsanas_node::pledges::reserved(&node.vault_dir())))
}

/// `status`'s "used" line, and the warning when the disk can no longer
/// hold the pledge, or the vault no longer takes a write: `unwritable` is
/// why the last probe of it failed (`pledges::probe_write`).
pub(super) fn used_line(node: &Node, hosted: u64, unwritable: Option<&str>) -> String {
    let mut used = format!("  used            {}", format_size(hosted));
    // The reserve file holds the pledge: free to it, never a reason to say
    // the disk cannot keep it.
    let reserved = itsanas_node::pledges::reserved(&node.vault_dir());
    if node.config.reserve {
        let _ = write!(
            used,
            "
  held on disk    {} (reserve = on)",
            format_size(reserved)
        );
    }
    let free = free_for_pledge(node);
    let keepable = itsanas_node::pledges::keepable(node.config.pledge_bytes, hosted, free);
    if keepable < node.config.pledge_bytes {
        let _ = write!(
            used,
            "\n  CANNOT KEEP    this disk can hold only {} of the {} pledged; it takes no more \
             chunks until space is freed or `itsanas pledge` is lowered",
            format_size(keepable),
            format_size(node.config.pledge_bytes)
        );
    }
    if let Some(why) = unwritable {
        let _ = write!(
            used,
            "\n  CANNOT KEEP    the vault at {} cannot be written ({why}); every chunk sent to \
             it fails until the disk takes writes again",
            node.vault_dir().display()
        );
    }
    used
}

/// What this node takes on the disk, part by part.
pub(super) fn disk_lines(node: &Node) -> Result<String> {
    let disk = disk_use(node)?;
    let mut out = String::from("disk used by this node\n");
    for (what, bytes) in [
        ("your content    ", Some(disk.mine)),
        ("vault           ", Some(disk.vault)),
        ("indexes         ", Some(disk.indexes)),
        (
            "set aside       ",
            Some(disk.set_aside).filter(|bytes| *bytes > 0),
        ),
        ("total           ", Some(disk.total())),
    ] {
        if let Some(bytes) = bytes {
            let _ = writeln!(out, "  {what}{}", format_size(bytes));
        }
    }
    if node.config.keep_bytes.is_some() {
        out.push_str("  `keep` bounds the first line only; the rest is index and vault.\n");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reserve is as large as the pledge, and was said to be the indexes.
    /// Sabotage: count it among the databases.
    #[test]
    fn the_room_set_aside_for_the_pledge_is_no_index() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        let before = disk_use(&node).expect("disk");
        let reserve = node.vault_dir().join(itsanas_node::pledges::RESERVE_FILE);
        std::fs::File::create(reserve)
            .and_then(|file| file.set_len(before.set_aside + (3 << 20)))
            .expect("reserve");
        let after = disk_use(&node).expect("disk");
        assert_eq!(after.indexes, before.indexes);
        assert_eq!(after.set_aside, before.set_aside + (3 << 20));
        assert_eq!(after.total(), before.total() + (3 << 20));
        assert!(disk_lines(&node).expect("lines").contains("set aside"));
    }
}
