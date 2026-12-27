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
use crate::error::{CliError, Result, io_at};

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

/// One update at a time in this program: two pages, or two clicks.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A small file of the drive's as text. The drive may be hostile: what is not
/// a plain file (a pipe blocks whoever opens it) or holds over `max` is not
/// opened.
fn small(path: &Path, max: u64) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The version of the programs in `root`'s `bin/`, if the copy says.
fn version_of(root: &Path) -> Option<Version> {
    Version::parse(small(&root.join("bin").join(VERSION_FILE), 64)?.trim()).ok()
}

/// Write that every program in `root` is from `version`, or, with `None`, that
/// they may not be.
pub(super) fn mark(root: &Path, version: Option<Version>) -> Result<()> {
    let path = root.join("bin").join(VERSION_FILE);
    match version {
        Some(version) => super::replace_text(&path, &format!("{version}\n")),
        None => match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io_at(&path)(error)),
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

/// The folder in the temporary one where the launcher for Linux and the Mac
/// puts the program of a drive that lets none run.
const RUN_FROM: &str = "itsanas-portable.";

/// The copy `itsanas update` is asked for, by the program `exe` on `home`: the
/// one it runs from, or was taken from to run.
///
/// # Errors
///
/// The home of a drive given to a program that is not the drive's.
pub(crate) fn drive_of(exe: &Path, home: Option<&Path>) -> Result<Option<PathBuf>> {
    if let Some(root) = copy_of(exe) {
        return Ok(Some(root));
    }
    let Some(root) = home.filter(|home| is_portable(home)).and_then(Path::parent) else {
        return Ok(None);
    };
    let taken = exe
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|dir| dir.to_string_lossy().starts_with(RUN_FROM));
    if taken {
        return Ok(Some(root.to_owned()));
    }
    Err(CliError::Usage(format!(
        "this home is on a drive, and this program is the computer's: `itsanas portable --update \"{}\"` updates the drive, `itsanas update` without `--home` this computer",
        root.display()
    )))
}

/// The copy this program runs from.
fn own_copy() -> Option<PathBuf> {
    copy_of(&std::env::current_exe().ok()?)
}

/// Whether both are one folder, whatever letter case, `..` or mount point
/// each was reached by.
fn same(a: &Path, b: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    real(a) == real(b)
}

/// Whether this system's program in `root` is running: waiting at the
/// passphrase or in setup, where it holds no store yet. The system refuses to
/// let a running program be written (Windows and Linux).
fn program_runs(root: &Path) -> bool {
    let Some(target) = crate::update::this_target() else {
        return false;
    };
    let name = format!("itsanas-{target}{}", std::env::consts::EXE_SUFFIX);
    let opened = std::fs::OpenOptions::new()
        .write(true)
        .open(root.join("bin").join(name));
    opened.is_err_and(|error| {
        error.kind() == std::io::ErrorKind::ExecutableFileBusy
            // A sharing violation.
            || (cfg!(windows) && error.raw_os_error() == Some(32))
    })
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

fn state_of(root: &Path, running: Version, own: Option<&Path>) -> State {
    let home = root.join("home");
    let checked = no_links_in(root)
        .and_then(|()| no_links_in(&root.join("bin")))
        .and_then(|()| no_links_in(&home));
    if let Err(error) = checked {
        return State::Refused(error.to_string());
    }
    match version_of(root) {
        Some(version) if version > running => State::Newer(version),
        Some(version)
            if version == running && launchers_current(root, own) && programs_there(root) =>
        {
            State::Current
        }
        _ if crate::daemon_holds(&home) => State::InUse,
        // The drive's own program updates itself, so it runs.
        _ if !own.is_some_and(|own| same(own, root)) && program_runs(root) => State::InUse,
        version => State::Behind(version),
    }
}

/// Whether every system's program is there with something in it: a drive pulled
/// out too soon kept a VERSION that is right beside empty programs.
fn programs_there(root: &Path) -> bool {
    itsanas_release::TARGETS.iter().all(|target| {
        let program = root.join("bin").join(itsanas_release::program_name(target));
        std::fs::symlink_metadata(program).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    })
}

/// Whether the launchers on the drive are this version's, but for one this
/// program may not replace.
fn launchers_current(root: &Path, own: Option<&Path>) -> bool {
    LAUNCHERS.iter().all(|(name, text)| {
        small(&root.join(name), text.len() as u64).is_some_and(|on| on == *text)
            || (*name == LAUNCHERS[0].0 && !may_replace_cmd(root, own))
    })
}

/// Put `programs` (files in `from`) and this version's launchers in `root`.
/// Every program is on the drive before the first old one is moved, and the
/// version is written last: until then the copy says it is behind.
fn bring(
    root: &Path,
    from: &Path,
    programs: &[String],
    running: Version,
    own: Option<&Path>,
) -> Result<()> {
    let bin = root.join("bin");
    let staged = |name: &str| bin.join(format!("{name}.new"));
    let put = || -> Result<()> {
        for name in programs {
            let source = from.join(name);
            let mut program = std::fs::File::open(&source).map_err(io_at(&source))?;
            replace(&staged(name), |file| {
                std::io::copy(&mut program, file)?;
                super::executable(file)
            })?;
        }
        for name in programs {
            let program = bin.join(name);
            if cfg!(windows) && program.exists() {
                // It may be this very program: moved aside, never written.
                crate::update::replace(
                    &program,
                    &staged(name),
                    &mut |from, to| std::fs::rename(from, to),
                    &mut crate::update::on_disk,
                )?;
                crate::update::forget_the_old_program(&program);
            } else {
                std::fs::rename(staged(name), &program).map_err(io_at(&program))?;
            }
        }
        Ok(())
    };
    if let Err(error) = put() {
        for name in programs {
            let _ = std::fs::remove_file(staged(name));
        }
        return Err(error);
    }
    launchers(root, may_replace_cmd(root, own))?;
    dress(root, super::account_in(&root.join("home")).as_deref())?;
    mark(root, Some(running))
}

/// Whether `ITSaNAS.cmd` may be replaced: not by the drive's own program,
/// which that file runs, unless it is written for it.
fn may_replace_cmd(root: &Path, own: Option<&Path>) -> bool {
    !own.is_some_and(|own| same(own, root))
        || small(&root.join(LAUNCHERS[0].0), 64 * 1024)
            .is_some_and(|text| text.contains(SAFE_WHILE_RUNNING))
}

/// Bring every copy at `places` to `running`, whose programs `fetch` puts in
/// the directory it is given, once. Of each copy, a line that says where it is
/// and one of a few fixed sentences, which the page translates.
fn update_at(
    places: &[PathBuf],
    running: Version,
    fetch: impl FnOnce(&Path) -> Result<Vec<String>>,
) -> Result<String> {
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let own = own_copy();
    let own = own.as_deref();
    let mut copies: Vec<PathBuf> = places.iter().flat_map(|place| copies_at(place)).collect();
    copies.sort();
    copies.dedup();
    if copies.is_empty() {
        return Ok(NONE_FOUND.to_owned());
    }
    let states: Vec<State> = copies
        .iter()
        .map(|root| state_of(root, running, own))
        .collect();
    let private = tempfile::Builder::new()
        .prefix("itsanas-programs-")
        .tempdir()
        .map_err(io_at(Path::new("the temporary folder")))?;
    let programs = if states.iter().any(|state| matches!(state, State::Behind(_))) {
        fetch(private.path()).map_err(|error| error.to_string())
    } else {
        Ok(Vec::new())
    };
    let said = copies.iter().zip(states).map(|(root, state)| {
        let root_said = root.display();
        // The download took minutes: a window may have been opened meanwhile.
        let state = match state {
            State::Behind(_) => state_of(root, running, own),
            other => other,
        };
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
                    bring(root, private.path(), names, running, own)
                        .map_err(|error| error.to_string())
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
        Some(dir) => vec![std::path::absolute(dir).map_err(io_at(dir))?],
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
        .map_err(io_at(exe))?;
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

/// The version the drive at `root` can be brought to: a newer release its
/// window found, or this program's own when the others are older (an update
/// that stopped after the first).
fn to_offer(root: &Path, home: &Path, running: Version) -> Option<Version> {
    crate::update::notice_version(home)
        .or_else(|| version_of(root).and_then(|on| (on < running).then_some(running)))
}

/// When a drive's copy starts in a window and a newer release is known, ask
/// whether to update now; `true` when it did, and must start again. Asked
/// before the passphrase, so that is typed once.
pub(crate) fn offered(home: &Path) -> bool {
    use std::io::IsTerminal as _;
    let Some(root) = std::env::current_exe()
        .ok()
        .and_then(|exe| drive_of(&exe, Some(home)).ok().flatten())
        .filter(|root| same(&root.join("home"), home))
    else {
        return false;
    };
    let Some(version) = to_offer(&root, home, Version::running()) else {
        return false;
    };
    if !std::io::stdin().is_terminal() {
        return false;
    }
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
    match crate::update::command(false, None, Some(home)) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("itsanas: {error}");
            false
        }
    }
}

#[cfg(test)]
mod tests;
