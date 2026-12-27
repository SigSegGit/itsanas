//! The account as a folder: everything listed, downloaded when opened.
//!
//! # What this is for
//!
//! A synced folder holds what has been downloaded. An account can be larger
//! than the disk it is read from — the ordinary case for a phone and a common
//! one for a laptop — and the honest way to show the rest is to show it: a
//! name, a size and a date in the file manager, with the bytes fetched the
//! first time somebody opens one. That is what other people's cloud folders do,
//! and it is the difference between "your files" and "the part of your files
//! that fitted".
//!
//! # How it is put together
//!
//! Two pieces, and the split is not tidiness. This library holds the
//! **projection** — given everything the account knows and a directory somebody
//! is looking at, what should appear — which is where the bugs live (a prefix
//! is not a directory, a path separator is not the same on both sides, an
//! absent file must still have a size) and which is testable without any
//! filesystem driver at all.
//!
//! `itsanas-drive`, the binary beside it, binds that to Windows. It is a
//! separate program on purpose: it links `ProjectedFSLib.dll`, and a binary
//! that links a DLL the machine does not have **does not start at all** —
//! `STATUS_DLL_NOT_FOUND`, before `main`. Measured by wiring it into
//! `itsanas.exe` and watching the command line stop working on a machine where
//! the feature was off. A daemon that stops starting because somebody upgraded
//! is not a trade this project makes.
//!
//! # The feature is off until somebody turns it on
//!
//! ```text
//! Enable-WindowsOptionalFeature -Online -FeatureName Client-ProjFS -All
//! ```
//!
//! Verified working on 2026-09-08: an account with `notes/hello.txt` and
//! `top.txt` showed a `notes` directory and a 27-byte `top.txt` in Explorer,
//! and reading either returned its contents. Nothing was on that disk before
//! the read.
//!
//! # Writing
//!
//! A file saved, deleted or renamed in the folder reaches the account, under the
//! rules in [`writes`].
//!
//! # What it does not do yet
//!
//! **Whole-file hydration.** A read of an absent file fetches all of it and
//! blocks until it arrives. Fine for a document, unpleasant for a film over a
//! slow link, and the projection is entitled to give up waiting.
//!
//! # Two dependency questions, and how they were answered
//!
//! **A licence.** `windows-projfs` has the better API by a distance — a safe
//! trait, no unsafe on our side — and is **GPL-2.0**, which cannot be combined
//! with this project's AGPL-3.0-or-later. The copyright holder offered to
//! change the project's licence to make it fit. Declined: AGPL's network clause
//! is the one that matters for a system whose whole purpose is other people
//! running nodes, and under GPL-2.0 somebody could run a modified node as a
//! service and owe nothing.
//!
//! **An advisory.** The replacement, `projfs` (MIT), depends on `chashmap`,
//! which depends on `owning_ref 0.3.3` — **RUSTSEC-2022-0040**, unsound in four
//! documented ways, unmaintained, with no patched version. CI caught it the day
//! it landed. So the binding is written here instead, over `projfs-sys` alone,
//! which is the generated header and has no dependencies to be unsound about.
//! See `src/projfs.rs` for what that cost and the three faults it fixed on
//! the way. Not an intra-doc link, and that is not laziness: the module is
//! `#[cfg(windows)]`, so on the Linux runner it does not exist and a link to
//! it is a broken one -- which `cargo doc` with `-D warnings` calls a build
//! failure, on a platform where nobody was going to read the page anyway.
//!
//! # Linux
//!
//! FUSE, and later. The machines that need a virtual drive are the ones
//! somebody sits in front of; on this fleet the Pi and the VM are servers that
//! hold everything and that nobody browses.

// `deny`, not `forbid`, and the difference is the whole point: `forbid` cannot
// be lifted anywhere inside the crate, and one module has to lift it. Every
// other line here is still refused, and `scripts/check-unsafe.py` names which
// module is allowed rather than trusting this attribute alone.
#![deny(unsafe_code)]

// Windows alone opens it, and its tests run everywhere.
#[cfg(any(windows, test))]
pub mod folder;
pub mod keeper;
pub mod names;
#[cfg(windows)]
pub mod projfs;
pub mod served;
pub mod writes;

use std::collections::BTreeSet;

/// One thing a file manager should show.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entry {
    /// A directory. Not a thing this account stores — a prefix several paths
    /// share, which is why it carries no date and no size.
    Directory(String),
    /// A file, with what the log says about it whether or not this machine
    /// holds the bytes.
    File {
        name: String,
        size: u64,
        modified_unix: u64,
        /// Whether the content is on this machine. A file manager does not need
        /// to know; a person does, and it decides whether opening it is instant
        /// or a download.
        here: bool,
    },
}

impl Entry {
    /// The name as it appears in the folder.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Directory(name) | Self::File { name, .. } => name,
        }
    }
}

/// One file the account has, as the projection sees it.
#[derive(Clone, Copy, Debug)]
pub struct Known<'a> {
    pub path: &'a str,
    pub size: u64,
    pub modified_unix: u64,
    pub here: bool,
}

/// What should appear inside `directory`.
///
/// `directory` is a logical path with no trailing separator; the empty string
/// is the top. Sub-directories are synthesised from the paths that share a
/// prefix, because an account stores paths and not a tree — nothing anywhere
/// records that `Documents` exists, only that `Documents/report.pdf` does.
///
/// Directories first, then files, both sorted, so two machines showing the same
/// account show it the same way round.
///
/// Windows takes `Photos` and `photos` for one folder, so what is in either is
/// in both here, and of two names it takes for one the first is shown: it could
/// open no other.
#[must_use]
pub fn listing<'a>(files: impl IntoIterator<Item = Known<'a>>, directory: &str) -> Vec<Entry> {
    let directory = directory.trim_end_matches('/');
    let mut directories: BTreeSet<String> = BTreeSet::new();
    let mut entries: Vec<Entry> = Vec::new();

    for file in files {
        let Some(rest) = names::rest_under(file.path, directory).filter(|rest| !rest.is_empty())
        else {
            continue;
        };

        if let Some((directory, _)) = rest.split_once('/') {
            if !directories.contains(directory) {
                directories.insert(directory.to_owned());
            }
            continue;
        }

        entries.push(Entry::File {
            name: rest.to_owned(),
            size: file.size,
            modified_unix: file.modified_unix,
            here: file.here,
        });
    }

    entries.sort();
    let mut out: Vec<Entry> = directories.into_iter().map(Entry::Directory).collect();
    out.extend(entries);
    // Side by side, the first of them first: the sort is stable.
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by(|one, other| names::order(out[*one].name(), out[*other].name()));
    let twins: BTreeSet<usize> = order
        .windows(2)
        .filter(|two| names::same(out[two[0]].name(), out[two[1]].name()))
        .map(|two| two[1])
        .collect();
    let mut at = 0;
    out.retain(|_| {
        at += 1;
        !twins.contains(&(at - 1))
    });
    out
}

/// Turn a path the operating system handed over into the account's form.
///
/// Windows speaks in backslashes and the account speaks in slashes, with no
/// leading separator and an empty string at the top. In one place because
/// getting it wrong does not fail: the listing comes back empty, which reads as
/// "the account is empty" rather than as "the path did not match".
#[must_use]
pub fn logical(path: &str) -> String {
    path.replace('\\', "/").trim_matches('/').to_owned()
}

#[cfg(test)]
mod tests {
    use super::{Entry, Known, listing, logical};

    fn file(path: &str) -> Known<'_> {
        Known {
            path,
            size: 10,
            modified_unix: 1_700_000_000,
            here: true,
        }
    }

    #[test]
    fn a_directory_is_a_prefix_several_files_share() {
        // Nothing in the account records that `Documents` exists. If the
        // projection does not invent it, a file manager shows an account that
        // has sub-folders as an empty one.
        let files = [
            file("Documents/2026/report.pdf"),
            file("Documents/notes.txt"),
            file("photo.jpg"),
        ];

        assert_eq!(
            listing(files, ""),
            vec![
                Entry::Directory("Documents".to_owned()),
                Entry::File {
                    name: "photo.jpg".to_owned(),
                    size: 10,
                    modified_unix: 1_700_000_000,
                    here: true,
                },
            ]
        );

        assert_eq!(
            listing(files, "Documents")
                .iter()
                .map(Entry::name)
                .collect::<Vec<_>>(),
            ["2026", "notes.txt"]
        );
    }

    #[test]
    fn a_file_that_is_not_here_is_still_a_file_with_a_size() {
        // The whole point. A placeholder with no size shows as zero bytes, and
        // somebody concludes their file is damaged rather than absent.
        let absent = Known {
            path: "film.mkv",
            size: 4_000_000_000,
            modified_unix: 42,
            here: false,
        };

        assert_eq!(
            listing([absent], ""),
            vec![Entry::File {
                name: "film.mkv".to_owned(),
                size: 4_000_000_000,
                modified_unix: 42,
                here: false,
            }]
        );
    }

    #[test]
    fn a_name_that_merely_starts_the_same_is_not_inside_it() {
        let files = [file("Photos/one.jpg"), file("Photos-old/two.jpg")];
        assert_eq!(
            listing(files, "Photos")
                .iter()
                .map(Entry::name)
                .collect::<Vec<_>>(),
            ["one.jpg"]
        );
    }

    /// Third audit, 2026-12-27: `photos/b.jpg` could not be reached beside
    /// `Photos/a.jpg`, one folder to Windows, which listed the two names and
    /// opened the first for both. Sabotage: compare the folder as it is spelled.
    #[test]
    fn red_team_folders_windows_takes_for_one_show_what_is_in_both() {
        let files = [
            file("IMG.jpg"),
            file("Photos/a.jpg"),
            file("img.jpg"),
            file("photos/b.jpg"),
        ];
        let named = |directory: &str| {
            let list = listing(files, directory);
            let names = list.iter().map(|entry| entry.name().to_owned());
            names.collect::<Vec<_>>()
        };
        assert_eq!(named(""), ["Photos", "IMG.jpg"]);
        for spelled in ["Photos", "photos", "PHOTOS"] {
            assert_eq!(named(spelled), ["a.jpg", "b.jpg"], "{spelled}");
        }
    }

    #[test]
    fn the_separators_the_operating_system_uses_are_not_the_accounts() {
        assert_eq!(
            logical(r"Documents\2026\report.pdf"),
            "Documents/2026/report.pdf"
        );
        assert_eq!(logical(""), "");
        assert_eq!(logical(r"\"), "");
        assert_eq!(logical("notes.txt"), "notes.txt");
    }
}
