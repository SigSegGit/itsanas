//! Bringing the portable copies on the drives plugged in to this program's
//! version: one button in Settings, `itsanas portable --update`, or the drive
//! itself, which offers it when it starts and a newer release is out.
//!
//! A copy holds five programs, so `itsanas update` on it, which replaces the
//! one that runs, left a drive that was new on Windows and old on a Mac.
//! Here the programs are fetched once, checked against the signed release,
//! written beside the old ones, then swapped; a drive short of room or a
//! network that stops changes nothing. The home and the files are not
//! touched, and a copy newer than this computer is left as it is.

use std::{
    io::Write as _,
    path::{Path, PathBuf},
};

use itsanas_release::Version;

use super::{DIR, LAUNCHERS, dress, is_portable, launchers, no_link, no_links_in, replace};
use crate::error::{CliError, Result};

/// In `bin/`, the release every program there is from. Absent on a copy
/// written before it existed, or for one system only: both are behind.
const VERSION_FILE: &str = "VERSION";

/// Subfolders looked at on a drive: people keep one per account.
const MAX_FOLDERS: usize = 1000;

/// What a launcher that may be replaced while it runs holds: `cmd` reads its
/// file again by position after every line, and this leaves by a label, which
/// is searched for in the new text.
const SAFE_WHILE_RUNNING: &str = "& goto ended";

/// What is said when there is nothing to update.
const NONE_FOUND: &str = "No portable ITSaNAS was found on the drives plugged in.";

/// How the answer says that a copy was not updated; the reason follows.
pub(crate) const NOT_UPDATED: &str = "Not updated:";

/// The version of the programs in `root`'s `bin/`, if the copy says.
fn version_of(root: &Path) -> Option<Version> {
    let path = root.join("bin").join(VERSION_FILE);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 64 {
        return None;
    }
    Version::parse(std::fs::read_to_string(path).ok()?.trim()).ok()
}

/// Write that every program in `root` is from `version`, or, with `None`, that
/// they may not be.
pub(super) fn mark(root: &Path, version: Option<Version>) -> Result<()> {
    let path = root.join("bin").join(VERSION_FILE);
    match version {
        Some(version) => super::replace_text(&path, &format!("{version}\n")),
        None => match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(super::io(&path)(error))
            }
            _ => Ok(()),
        },
    }
}

/// The copy the program `exe` belongs to, when it runs from a drive's `bin/`.
pub(crate) fn copy_of(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    let root = bin.parent()?;
    (bin.file_name()? == "bin" && is_portable(&root.join("home"))).then(|| root.to_owned())
}

/// Whether `dir` holds a portable copy, and is not a link to one elsewhere.
fn is_copy(dir: &Path) -> bool {
    let home = dir.join("home");
    no_link(dir).is_ok() && no_link(&home).is_ok() && dir.join("bin").is_dir() && is_portable(&home)
}

/// The portable copies at `place`: itself, in its `ITSaNAS/`, or in those of
/// its folders. Links are not followed.
fn copies_at(place: &Path) -> Vec<PathBuf> {
    let mut looked = vec![place.to_owned()];
    looked.extend(
        std::fs::read_dir(place)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() && no_link(path).is_ok())
            .take(MAX_FOLDERS),
    );
    let mut found: Vec<PathBuf> = looked
        .into_iter()
        .flat_map(|dir| [dir.join(DIR), dir])
        .filter(|dir| is_copy(dir))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Where one copy stands against this program.
#[derive(Debug, PartialEq, Eq)]
enum State {
    Behind(Option<Version>),
    Current,
    Newer(Version),
    InUse,
    Refused(String),
}

fn state_of(root: &Path, running: Version) -> State {
    let home = root.join("home");
    let checked = no_links_in(root)
        .and_then(|()| no_links_in(&root.join("bin")))
        .and_then(|()| no_links_in(&home));
    if let Err(error) = checked {
        return State::Refused(error.to_string());
    }
    match version_of(root) {
        Some(version) if version > running => State::Newer(version),
        Some(version) if version == running && launchers_current(root) => State::Current,
        _ if crate::daemon_holds(&home) => State::InUse,
        version => State::Behind(version),
    }
}

/// Whether the launchers on the drive are this version's.
fn launchers_current(root: &Path) -> bool {
    LAUNCHERS
        .iter()
        .all(|(name, text)| std::fs::read(root.join(name)).is_ok_and(|on| on == text.as_bytes()))
}

/// Put `programs` (files in `from`) and this version's launchers in `root`.
/// Every program is on the drive before the first old one is moved.
fn bring(root: &Path, from: &Path, programs: &[String], running: Version) -> Result<()> {
    let bin = root.join("bin");
    let staged = |name: &str| bin.join(format!("{name}.new"));
    let written = programs.iter().try_for_each(|name| {
        let source = from.join(name);
        let mut program = std::fs::File::open(&source).map_err(super::io(&source))?;
        replace(&staged(name), |file| {
            std::io::copy(&mut program, file)?;
            super::executable(file)
        })
    });
    if let Err(error) = written {
        for name in programs {
            let _ = std::fs::remove_file(staged(name));
        }
        return Err(error);
    }
    // Until every one is in place, the copy says it is behind.
    mark(root, None)?;
    for name in programs {
        let program = bin.join(name);
        if program.exists() {
            crate::update::replace(&program, &staged(name), &mut |from, to| {
                std::fs::rename(from, to)
            })?;
            crate::update::forget_the_old_program(&program);
        } else {
            std::fs::rename(staged(name), &program).map_err(super::io(&program))?;
        }
    }
    let own = std::env::current_exe().ok().and_then(|exe| copy_of(&exe));
    launchers(root, may_replace_cmd(root, own.as_deref()))?;
    dress(root, super::account_in(&root.join("home")).as_deref())?;
    mark(root, Some(running))
}

/// Whether `ITSaNAS.cmd` may be replaced: not by the drive's own program,
/// which that file runs, unless it is written for it.
fn may_replace_cmd(root: &Path, own: Option<&Path>) -> bool {
    own != Some(root)
        || std::fs::read_to_string(root.join(LAUNCHERS[0].0))
            .is_ok_and(|text| text.contains(SAFE_WHILE_RUNNING))
}

/// Bring every copy at `places` to `running`, whose programs `fetch` puts in
/// the directory it is given, once. Of each copy, a line that says where it is
/// and one of a few fixed sentences, which the page translates.
fn update_at(
    places: &[PathBuf],
    running: Version,
    fetch: impl FnOnce(&Path) -> Result<Vec<String>>,
) -> Result<String> {
    let mut copies: Vec<PathBuf> = places.iter().flat_map(|place| copies_at(place)).collect();
    copies.sort();
    copies.dedup();
    if copies.is_empty() {
        return Ok(NONE_FOUND.to_owned());
    }
    let states: Vec<State> = copies.iter().map(|root| state_of(root, running)).collect();
    let private = tempfile::Builder::new()
        .prefix("itsanas-programs-")
        .tempdir()
        .map_err(super::io(Path::new("the temporary folder")))?;
    let programs = if states.iter().any(|state| matches!(state, State::Behind(_))) {
        fetch(private.path()).map_err(|error| error.to_string())
    } else {
        Ok(Vec::new())
    };
    let said = copies.iter().zip(states).map(|(root, state)| {
        let root_said = root.display();
        match state {
            State::Current => format!("{root_said}\nAlready up to date."),
            State::Newer(version) => format!(
                "{root_said} ({version})\nNewer than this computer: left as it is. Update \
                 ITSaNAS here first."
            ),
            State::InUse => format!("{root_said}\nIn use: close its window, then try again."),
            State::Refused(why) => format!("{root_said}\n{NOT_UPDATED}\n{why}"),
            State::Behind(from) => {
                let done = programs.as_ref().map_err(Clone::clone).and_then(|names| {
                    bring(root, private.path(), names, running).map_err(|error| error.to_string())
                });
                match (done, from) {
                    (Ok(()), Some(from)) => {
                        format!("{root_said} ({from} → {running})\nUpdated.")
                    }
                    (Ok(()), None) => format!("{root_said} ({running})\nUpdated."),
                    (Err(why), _) => format!("{root_said}\n{NOT_UPDATED}\n{why}"),
                }
            }
        }
    });
    Ok(said.collect::<Vec<_>>().join("\n"))
}

/// Bring the portable copies at `dir`, or on every drive plugged in, to this
/// program's version; what became of each.
///
/// # Errors
///
/// The temporary folder cannot be written. What goes wrong on one drive is
/// in the answer, and the others are updated.
pub(crate) fn update(dir: Option<&Path>) -> Result<String> {
    let places = match dir {
        Some(dir) => vec![std::path::absolute(dir).map_err(super::io(dir))?],
        None => crate::drives::candidates()
            .into_iter()
            .map(|drive| drive.path)
            .collect(),
    };
    update_at(&places, Version::running(), |to| {
        let curl = crate::update::releases();
        crate::update::Updater::of_this_build(&curl)?.release_binaries(to)
    })
}

/// `itsanas update` run from a drive: once the program that runs is the
/// newest, that one brings the rest of the drive (it knows its own launchers).
pub(crate) fn finish(root: &Path, exe: &Path) -> Result<()> {
    let ended = std::process::Command::new(exe)
        .args(["portable", "--update"])
        .arg(root)
        .status()
        .map_err(super::io(exe))?;
    if ended.success() {
        return Ok(());
    }
    Err(CliError::Usage(
        "the drive is not wholly updated: try again with the network, or from a computer with \
         ITSaNAS (Settings, USB keys and drives)"
            .to_owned(),
    ))
}

/// Refuse to update the copy at `root` under a window that runs it.
pub(crate) fn not_in_use(root: &Path) -> Result<()> {
    if crate::daemon_holds(&root.join("home")) {
        return Err(CliError::Usage(
            "this drive's ITSaNAS is running: close its window, then try again".to_owned(),
        ));
    }
    Ok(())
}

/// Whether what a person typed at the question is a yes: Enter is.
fn is_yes(answer: &str) -> bool {
    matches!(
        answer.trim().to_lowercase().as_str(),
        "" | "y" | "yes" | "o" | "oui"
    )
}

/// When a drive's copy starts in a window and a newer release is known, ask
/// whether to update now; `true` when it did, and must start again. Asked
/// before the passphrase, so that is typed once.
pub(crate) fn offered(home: &Path) -> bool {
    use std::io::IsTerminal as _;
    let own = std::env::current_exe().ok().and_then(|exe| copy_of(&exe));
    if own.is_none_or(|root| root.join("home") != home) || !std::io::stdin().is_terminal() {
        return false;
    }
    let Some(version) = crate::update::notice_version(home) else {
        return false;
    };
    print!("ITSaNAS {version} is out. Update this drive now? [Y/n] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    // No line at all is the end of the input, not Enter.
    if !matches!(std::io::stdin().read_line(&mut answer), Ok(read) if read > 0) || !is_yes(&answer)
    {
        return false;
    }
    // Gone first: a release withdrawn since would be offered at every start.
    let _ = std::fs::remove_file(home.join(crate::update::NOTICE_FILE));
    match crate::update::command(false) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("itsanas: {error}");
            false
        }
    }
}

#[cfg(test)]
mod tests;
