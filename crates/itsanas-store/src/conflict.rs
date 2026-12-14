//! What happens when two devices edited the same file while apart.
//!
//! ITSaNAS never resolves a conflict by picking a winner and discarding the
//! loser. Two people who both worked on a document over a weekend have both
//! done real work, and no rule — not last-write-wins, not largest-file-wins,
//! and certainly not latest-timestamp-wins — can know which of them matters.
//! So both survive: one keeps the original path, the other appears beside it.
//!
//! # The part that is not arbitrary
//!
//! Which version keeps the original path *must* be decided identically on every
//! device, from information every device has. Otherwise the laptop puts version
//! A at `report.pdf` and the Pi puts version B there, and the two never
//! converge — they just keep overwriting each other forever.
//!
//! The rule is a total order on `(device_id, sequence)`: highest wins the
//! original path. Device ids are 32 random bytes, so the order is arbitrary but
//! stable, and every device computes the same answer without talking to anyone.
//!
//! # Why the sibling name has no timestamp in it
//!
//! `docs/DESIGN.md` originally specified `report.conflict-<device>-<timestamp>`.
//! A timestamp is the one thing that cannot appear here: the sibling path has to
//! be derived identically on every device, and the devices disagree about the
//! time. The sequence number is what replaced it — it is already unique per
//! device and every device sees the same value.

use itsanas_crypto::DeviceId;

/// Marker inserted into a conflicted file's name.
pub const CONFLICT_MARKER: &str = "conflict";

/// Which of two concurrent versions keeps the original path.
///
/// A total order over `(device, sequence)`, so every device agrees without
/// coordination. Returns `true` when the left side wins.
#[must_use]
pub fn wins_original_path(left: (DeviceId, u64), right: (DeviceId, u64)) -> bool {
    let (left_device, left_sequence) = left;
    let (right_device, right_sequence) = right;

    // Device first, so the answer does not depend on how many writes each
    // device happens to have made. Sequence only breaks a tie within one
    // device, which cannot actually be concurrent — but the ordering must still
    // be total for the rule to be well defined.
    match left_device.as_bytes().cmp(right_device.as_bytes()) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => left_sequence > right_sequence,
    }
}

/// The path a losing version is materialised at.
///
/// The marker goes before the extension so the file still opens in the right
/// application — a conflicted `report.pdf` becomes
/// `report.conflict-4f21c8d0a1b2-7.pdf`, not `report.pdf.conflict`, which
/// Windows would refuse to open at all.
#[must_use]
pub fn sibling_path(path: &str, device: DeviceId, sequence: u64) -> String {
    with_marker(
        path,
        &format!("{CONFLICT_MARKER}-{}-{sequence}", device.short()),
    )
}

/// Insert `marker` before a path's extension.
///
/// Exposed because more than one kind of conflict needs a sibling name — a
/// concurrent edit between two devices, and a local edit that collided with an
/// incoming one in a synced folder. The rules for where the marker goes are
/// fiddly enough (dotfiles, multi-dot names, dots in directory names) that a
/// second copy would drift, and the two would start producing different names
/// for the same file.
#[must_use]
pub fn with_marker(path: &str, marker: &str) -> String {
    // Split on the last dot of the final component only, so a directory called
    // `my.files` does not swallow the marker.
    let (directory, name) = match path.rfind('/') {
        Some(index) => (&path[..=index], &path[index + 1..]),
        None => ("", path),
    };

    // A leading dot is part of the name (`.bashrc`), not an extension marker.
    match name.get(1..).and_then(|rest| rest.rfind('.')) {
        Some(index) => {
            let split = index + 1;
            format!("{directory}{}.{marker}{}", &name[..split], &name[split..])
        }
        None => format!("{directory}{name}.{marker}"),
    }
}
