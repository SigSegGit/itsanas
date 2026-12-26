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

use std::cmp::Ordering;

use itsanas_crypto::DeviceId;

use crate::{oplog::FileEntry, version::VersionVector};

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
        Ordering::Greater => true,
        Ordering::Less => false,
        Ordering::Equal => left_sequence > right_sequence,
    }
}

/// Whether the two are one content, which is one file however many wrote it.
#[must_use]
pub fn alike(one: &FileEntry, other: &FileEntry) -> bool {
    one.content_hash == other.content_hash && one.size == other.size
}

/// What a path and the copies beside it hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    /// The version at the path.
    pub at_path: FileEntry,
    /// The versions set aside, each to be found at its [`sibling_path`].
    pub copies: Vec<FileEntry>,
}

impl Standing {
    /// All of them, the one at the path first.
    #[must_use]
    pub fn into_files(self) -> Vec<FileEntry> {
        std::iter::once(self.at_path).chain(self.copies).collect()
    }
}

/// Where each of `latest` goes: the versions of one path no other has seen the
/// end of. `None` when there are none.
///
/// One rule for the engine, the listing and a machine that meets them all at
/// once: worked out two by two as they came, two edits alike beside a third
/// gave one copy or two, under one name or the other, by who met whom first.
///
/// Those of one content are one file, by the author who wins among them, at a
/// version that has seen them all.
#[must_use]
pub fn standing(latest: &[FileEntry]) -> Option<Standing> {
    let mut first: Vec<&FileEntry> = latest.iter().collect();
    first.sort_by(|one, other| {
        if wins_original_path(one.authorship(), other.authorship()) {
            Ordering::Less
        } else if one.authorship() == other.authorship() {
            Ordering::Equal
        } else {
            Ordering::Greater
        }
    });
    let mut files: Vec<FileEntry> = Vec::new();
    for entry in first {
        if let Some(file) = files.iter_mut().find(|file| alike(file, entry)) {
            file.version.merge(&entry.version);
        } else {
            files.push(entry.clone());
        }
    }
    let mut files = files.into_iter();
    Some(Standing {
        at_path: files.next()?,
        copies: files.collect(),
    })
}

/// Whether `version` is that of `file` as [`standing`] made it of `latest`, or
/// of some of them: nothing was written over it since.
#[must_use]
pub fn is_made_of(version: &VersionVector, file: &FileEntry, latest: &[FileEntry]) -> bool {
    let mut made = VersionVector::new();
    for one in latest.iter().filter(|one| alike(one, file)) {
        if version.dominates(&one.version) {
            made.merge(&one.version);
        }
    }
    !made.is_empty() && made == *version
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

/// The paths `copy` may be the [`sibling_path`] of, whatever version it is of:
/// one for each marker in its name, as a copy of a copy has two.
#[must_use]
pub fn originals(copy: &str) -> Vec<String> {
    let start = copy.rfind('/').map_or(0, |at| at + 1);
    let marker = format!(".{CONFLICT_MARKER}-");
    let markers = copy[start..].match_indices(&marker as &str);
    let without = markers.map(|(at, _)| {
        let (before, rest) = copy.split_at(start + at);
        let end = rest[1..].find('.').map_or(rest.len(), |dot| dot + 1);
        format!("{before}{}", &rest[end..])
    });
    without.collect()
}

/// Whether `path` has a name [`sibling_path`] gives: what this account makes of
/// a conflict of its own, which means nothing in another.
#[must_use]
pub fn is_sibling(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let marker = format!(".{CONFLICT_MARKER}-");
    name.split(&marker as &str).skip(1).any(|rest| {
        let mut parts = rest.splitn(2, '-');
        let hex = |id: &str| id.len() == 12 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
        let number = |rest: &str| {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            digits > 0 && matches!(rest.as_bytes().get(digits), None | Some(b'.'))
        };
        parts.next().is_some_and(hex) && parts.next().is_some_and(number)
    })
}

/// The path what another content keeps `path` from is put at when two accounts
/// share it, or one settles its conflict for both: named from the content
/// itself, so everybody gives it the same.
#[must_use]
pub fn beside(path: &str, content: &[u8; 32]) -> String {
    let short = blake3::Hash::from_bytes(*content).to_hex();
    with_marker(path, &format!("{CONFLICT_MARKER}-{}", &short[..12]))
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
    let dot = name.get(1..).and_then(|rest| rest.rfind('.'));
    let (stem, extension) = name.split_at(dot.map_or(name.len(), |index| index + 1));
    let whole = format!("{directory}{stem}.{marker}{extension}");
    let limit = crate::path::MAX_COMPONENT_LEN.min(room_in(directory));
    if whole.len() - directory.len() <= limit {
        return whole;
    }
    // Too long for a name: what gives way is the end of the stem, which takes
    // in an extension too long to be one. The marker tells copies apart.
    let (stem, extension) = if extension.len() <= LONGEST_EXTENSION {
        (stem, extension)
    } else {
        (name, "")
    };
    let room = limit.saturating_sub(marker.len() + extension.len() + 1);
    let stem = crate::path::cut(stem, room);
    format!("{directory}{stem}.{marker}{extension}")
}

/// The longest end of a name kept as its extension when the name is cut.
const LONGEST_EXTENSION: usize = 32;

/// How long a name in `directory` may be, for the path to be one.
const fn room_in(directory: &str) -> usize {
    crate::path::MAX_PATH_LEN.saturating_sub(directory.len())
}

/// What the paths `copy` may be the cut [`sibling_path`] of begin with: one
/// for each marker in its name, none when the name was not cut. [`originals`]
/// cannot give those back.
#[must_use]
pub fn cut_from(copy: &str) -> Vec<&str> {
    let start = copy.rfind('/').map_or(0, |at| at + 1);
    let limit = crate::path::MAX_COMPONENT_LEN.min(room_in(&copy[..start]));
    // A cut lands on a character: up to three bytes short of the limit.
    if copy.len() - start + 3 < limit {
        return Vec::new();
    }
    let marker = format!(".{CONFLICT_MARKER}-");
    let markers = copy[start..].match_indices(&marker as &str);
    markers.map(|(at, _)| &copy[..start + at]).collect()
}

/// `copy` under the name [`sibling_path`] gives it now, when it is one of the
/// names too long for a path that versions before 0.1.35 gave copies and wrote
/// in the log. Refused, it held back every file of the account.
#[must_use]
pub fn fitted(copy: &str) -> Option<String> {
    let start = copy.rfind('/').map_or(0, |at| at + 1);
    let at = start + copy[start..].rfind(&format!(".{CONFLICT_MARKER}-") as &str)?;
    let (stem, rest) = (&copy[..at], &copy[at + 1..]);
    let end = rest.find('.').unwrap_or(rest.len());
    let fits = with_marker(&format!("{stem}{}", &rest[end..]), &rest[..end]);
    crate::path::validate(&fits).is_ok().then_some(fits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_of_this_accounts_is_known_by_its_name_and_a_shared_one_is_not() {
        let device = DeviceId::from_bytes([7; 32]);
        for path in ["a.txt", "day 1/a", ".profile", "a.b.c", "x.conflict/a.txt"] {
            assert!(!is_sibling(path), "{path}");
            let copy = sibling_path(path, device, 12);
            assert!(is_sibling(&copy), "{copy}");
            assert!(is_sibling(&beside(&copy, &[1; 32])), "a copy of a copy");
            assert!(!is_sibling(&beside(path, &[1; 32])));
            assert!(originals(&copy).contains(&path.to_owned()), "{copy}");
            let twice = sibling_path(&copy, device, 13);
            assert!(originals(&twice).contains(&copy), "{twice}");
            assert_eq!(originals(path), Vec::<String>::new());
        }
        assert!(!is_sibling("a.conflict-of-interest-2.txt"));
        assert!(!is_sibling(&format!(
            "{}/a.txt",
            sibling_path("d", device, 1)
        )));
    }

    /// A copy's name is one every machine takes, however long the file's, and
    /// says which file it is of. Sabotage: do not cut.
    #[test]
    fn red_team_the_copy_of_a_file_with_a_long_name_has_a_name_that_fits() {
        let device = DeviceId::from_bytes([7; 32]);
        let long = [
            "a".repeat(255),
            format!("{}.pdf", "é".repeat(125)),
            format!("x/{}.jpeg", "字".repeat(80)),
            format!("a.{}", "b".repeat(250)),
            format!(
                "{}/{}.txt",
                vec!["d".repeat(200); 4].join("/"),
                "n".repeat(200)
            ),
        ];
        for path in &long {
            crate::path::validate(path).expect("a name the account takes");
            let one = sibling_path(path, device, 12);
            crate::path::validate(&one).unwrap_or_else(|error| panic!("{one}: {error}"));
            assert_ne!(one, sibling_path(path, device, 13));
            assert!(is_sibling(&one), "{one}");
            assert!(
                cut_from(&one).iter().any(|start| path.starts_with(start)),
                "{one}"
            );
            let twice = sibling_path(&one, device, 13);
            crate::path::validate(&twice).unwrap_or_else(|error| panic!("{twice}: {error}"));
        }
        assert_eq!(cut_from(&sibling_path("a.txt", device, 1)), [""; 0]);
        // What a version before this one wrote in the log.
        let old = format!("{}.conflict-070707070707-12.pdf", "é".repeat(125));
        let now = sibling_path(&long[1], device, 12);
        assert_eq!(fitted(&old), Some(now));
    }

    /// Two versions alike beside a third are two files whatever order they are
    /// met in, and the one file of the two has seen both. Sabotage: a copy for
    /// each version that is not at the path.
    #[test]
    fn red_team_versions_alike_are_one_file_in_whatever_order_they_come() {
        let version = |author: u8, content: u8| FileEntry {
            size: 1,
            modified_unix: 0,
            content_hash: [content; 32],
            chunks: Vec::new(),
            version: VersionVector::new().advanced(DeviceId::from_bytes([author; 32]), 1),
            author: DeviceId::from_bytes([author; 32]),
        };
        let [one, two, three] = [version(1, 7), version(2, 7), version(3, 8)];
        let mut both = two.clone();
        both.version.merge(&one.version);
        let expected = Standing {
            at_path: three.clone(),
            copies: vec![both.clone()],
        };
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let met = order.map(|at| [&one, &two, &three][at].clone());
            assert_eq!(standing(&met).as_ref(), Some(&expected), "{order:?}");
        }
        assert!(is_made_of(&both.version, &both, &[one.clone(), two, three]));
        let edited = both.version.advanced(both.author, 2);
        assert!(!is_made_of(&edited, &both, &[one]));
        assert_eq!(standing(&[]), None);
    }
}
