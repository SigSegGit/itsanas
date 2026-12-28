//! Disk work handed to the running daemon: move the vault, write a cold copy,
//! read one back.
//!
//! The daemon holds the store and the vault for as long as it runs, and it
//! has the keys unlocked. So a terminal or the Settings page does not open
//! either -- which would need the daemon stopped and the passphrase typed
//! again, into a browser for the page -- it writes the request into the home,
//! the boundary of trust `control.rs` already relies on, and the daemon does
//! the work between two rounds:
//!
//! - an export or a restore at once, on the node it has open;
//! - a move once its run has ended and the node is closed (Windows will not
//!   copy a database another handle holds), then it starts again on the new
//!   vault, as after a disk that came back.
//!
//! Two files, each replaced whole through a temporary name and a rename:
//!
//! ```text
//! job          id 1759750000123 / kind export / path D:\backup   (asked)
//! job-result   id 1759750000123 / state running|done|failed / said ...
//! ```
//!
//! One job at a time: a second is refused while the first is waiting.
//!
//! A file command is asked at the desk first (`desk.rs`, the question `file`),
//! which answers during a round; it comes here for a daemon that does not
//! know that question, or that still reads its data.
//!
//! Since 2026-11-17 the file commands go the same way while the daemon runs
//! (`itsanas ls`, `put`, `get`, `rm`), which refused before (HANDOVER §9, "One
//! process per node"): the account path travels as `name`, a listing or a
//! file read to the terminal comes back in [`JOB_OUTPUT`], and what `put`
//! reads from its standard input waits in [`JOB_INPUT`].

use crate::home_files::replace;
use std::{
    fmt::Write as _,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The request, in the node's home.
pub const JOB: &str = "job";

/// What became of it, in the node's home.
pub const JOB_RESULT: &str = "job-result";

/// Where the daemon writes a listing, or a file asked for on the terminal.
pub const JOB_OUTPUT: &str = "job-output";

/// Where `itsanas put NAME -` leaves what it read, for the daemon to store.
pub const JOB_INPUT: &str = "job-input";

/// The largest request or result: `trash delete` names many files on one line.
/// A longer one is refused, never cut: a list cut short would be done for the
/// files that fitted and said done.
const MAX_JOB_BYTES: u64 = 256 * 1024;

/// The longest name the daemon up to 0.1.30 reads whole: it cut a job at
/// 8,192 bytes, and the lines before the name take a path of the home.
pub(crate) const OLD_NAME_BYTES: usize = 6_000;

/// The most characters of what a job says that travel back, each at most four
/// bytes, so the result stays under [`MAX_JOB_BYTES`].
const MAX_SAID: usize = 60_000;

/// What the daemon is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Copy the vault to the path, check it, switch to it.
    MoveVault {
        /// The new vault may share a disk with the store.
        same_disk: bool,
    },
    /// Write this account's cold copy into the path (`backup.rs`).
    Export,
    /// Read the cold copy at the path into this node.
    Restore,
    /// Write `itsanas ls` into the path.
    List,
    /// Store the file at the path as `name`.
    Put,
    /// Write the account's `name` into the path.
    Get,
    /// Delete `name`: into the trash, or from every machine at once.
    Remove {
        /// `itsanas rm --now`.
        now: bool,
    },
    /// `itsanas trash` with the words `name` holds, one per tab; what it
    /// prints goes into the path.
    Trash,
    /// `itsanas convert-packs`: stop this run, convert with the store
    /// closed, start again, as a vault move does.
    ConvertPacks,
    /// Rename: `name` is the old name and the new, a tab between them.
    Move,
    /// `itsanas versions`: `name` is the file, and the version to bring back
    /// after a tab when there is one.
    Versions,
    /// Free `name` from this machine, or (`keep`) bring it back.
    Free {
        /// `itsanas free --keep`.
        keep: bool,
    },
}

impl Kind {
    /// Whether this is a file command (`ls`, `put`, `get`, `rm`, `trash`,
    /// `free`), done at once on the node, rather than disk work.
    #[must_use]
    pub const fn is_file_command(self) -> bool {
        !matches!(
            self,
            Self::MoveVault { .. } | Self::Export | Self::Restore | Self::ConvertPacks
        )
    }
}

impl Kind {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::MoveVault { same_disk: false } => "move-vault",
            Self::MoveVault { same_disk: true } => "move-vault-same-disk",
            Self::Export => "export",
            Self::Restore => "restore",
            Self::List => "list",
            Self::Put => "put",
            Self::Get => "get",
            Self::Remove { now: false } => "remove",
            Self::Remove { now: true } => "remove-now",
            Self::Trash => "trash",
            Self::ConvertPacks => "convert-packs",
            Self::Free { keep: false } => "free",
            Self::Free { keep: true } => "free-keep",
            Self::Move => "move",
            Self::Versions => "versions",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "move-vault" => Self::MoveVault { same_disk: false },
            "move-vault-same-disk" => Self::MoveVault { same_disk: true },
            "export" => Self::Export,
            "restore" => Self::Restore,
            "list" => Self::List,
            "put" => Self::Put,
            "get" => Self::Get,
            "remove" => Self::Remove { now: false },
            "remove-now" => Self::Remove { now: true },
            "trash" => Self::Trash,
            "convert-packs" => Self::ConvertPacks,
            "free" => Self::Free { keep: false },
            "free-keep" => Self::Free { keep: true },
            "move" => Self::Move,
            "versions" => Self::Versions,
            _ => return None,
        })
    }
}

/// A request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: u64,
    pub kind: Kind,
    pub path: PathBuf,
    /// The file in the account a file command is about.
    pub name: Option<String>,
}

impl Job {
    /// Whether a file command may change a file of the account or of here.
    pub(crate) fn changes(&self) -> bool {
        let name = self.name.as_deref().unwrap_or_default();
        match self.kind {
            Kind::List | Kind::Get => false,
            Kind::Versions => name.contains(crate::files::TAB),
            Kind::Trash => !matches!(name, "list" | "rules" | "traces"),
            _ => true,
        }
    }
}

/// Whether the daemon must not do this on a file's word: with the passphrase
/// sealed, what deletes for good or loosens a rule waits for the person, as
/// at the desk (`desk.rs`, `is_kept_from_the_desk`: the two go together). The
/// command then opens the store itself, which asks the passphrase.
pub(crate) fn needs_the_person(home: &Path, kind: Kind, name: Option<&str>) -> bool {
    let asks = match kind {
        Kind::Remove { now } => now,
        Kind::Trash => crate::deleting::words_need_the_person(name.unwrap_or_default()),
        _ => false,
    };
    asks && crate::setup::unlock::needs_the_person(home)
}

/// How far a job went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    Done,
    Failed,
}

impl State {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// What `job-result` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub id: u64,
    pub state: State,
    pub said: String,
}

/// A path fit to travel in the request: absolute, and on one line. A line
/// break in it would let whoever typed it add lines of their own to the file.
///
/// # Errors
///
/// Why it is not.
pub fn check_path(path: &Path) -> Result<PathBuf, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{} is not valid UTF-8", path.display()))?;
    if text.trim().is_empty() {
        return Err("no directory given".to_owned());
    }
    if text.contains(['\n', '\r', '\0']) {
        return Err("a directory name holds a line break or a NUL".to_owned());
    }
    if !path.is_absolute() {
        return Err(format!(
            "{} is not a full path (start it with / or a drive letter)",
            path.display()
        ));
    }
    Ok(path.to_owned())
}

/// A new empty file at `path` that only this person reads: what crosses the
/// home for a terminal is in clear, and the store beside it is not. What was
/// there goes; the daemon writes into this one and keeps who may read it.
pub(crate) fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Whether `path` is where the daemon answers a terminal, and not a file the
/// person named.
pub(crate) fn is_output(home: &Path, path: &Path) -> bool {
    let named = path.file_name().and_then(std::ffi::OsStr::to_str);
    named.is_some_and(|name| name.starts_with(JOB_OUTPUT))
        && std::path::absolute(home).is_ok_and(|home| path.parent() == Some(&home))
}

/// Whether `path` is one of the files, in clear, through which a terminal and
/// the daemon hand each other what `get` and `put -` carry.
fn is_ours(home: &Path, path: &Path) -> bool {
    let named = path.file_name().and_then(std::ffi::OsStr::to_str);
    is_output(home, path)
        || (named.is_some_and(|name| name.starts_with(JOB_INPUT))
            && std::path::absolute(home).is_ok_and(|home| path.parent() == Some(&home)))
}

/// Remove `path` when it is one of these: its terminal is gone and nobody will.
pub(crate) fn clear_ours(home: &Path, path: &Path) {
    if is_ours(home, path) {
        let _ = std::fs::remove_file(path);
    }
}

/// How long nothing is written in one of these before its terminal is taken
/// for gone: longer than any waits.
const LEFT_FOR: std::time::Duration = std::time::Duration::from_secs(2 * 60 * 60);

/// Remove those a terminal that was interrupted left, but `now`, in use.
pub(crate) fn clear_old(home: &Path, now: &Path) {
    let there = std::fs::read_dir(home).into_iter().flatten().flatten();
    for left in there.filter(|left| left.path() != now) {
        let written = left.metadata().and_then(|data| data.modified());
        let is_old = written.is_ok_and(|at| at.elapsed().is_ok_and(|since| since > LEFT_FOR));
        if is_old && let Ok(path) = std::path::absolute(left.path()) {
            clear_ours(home, &path);
        }
    }
}

/// Where this terminal's own `of` ([`JOB_OUTPUT`], [`JOB_INPUT`]) is: two
/// that ask at once share no file.
pub(crate) fn mine(home: &Path, of: &str) -> PathBuf {
    home.join(format!("{of}-{}", std::process::id()))
}

fn read_capped(path: &Path) -> std::io::Result<Option<String>> {
    use std::io::Read as _;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    file.take(MAX_JOB_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_JOB_BYTES {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "it is longer than any job",
        ));
    }
    Ok(Some(text))
}

fn fields(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(key, value)| (key.trim(), value))
}

/// Ask the daemon for `kind` on `path`; the id to wait for.
///
/// # Errors
///
/// A path [`check_path`] refuses, a job already waiting, or the disk.
pub fn ask(home: &Path, kind: Kind, path: &Path) -> Result<u64, String> {
    ask_named(home, kind, path, None)
}

/// [`ask`], for a file command: `name` is the file in the account, on one
/// line, for the same reason as the path.
///
/// # Errors
///
/// As [`ask`], and a name that is empty or holds a line break.
pub fn ask_named(home: &Path, kind: Kind, path: &Path, name: Option<&str>) -> Result<u64, String> {
    let path = check_path(path)?;
    if name.is_some_and(|name| name.trim().is_empty() || name.contains(['\n', '\r', '\0'])) {
        return Err("a file name is empty or holds a line break".to_owned());
    }
    if home.join(JOB).exists() {
        return Err(
            "the daemon has not picked up the last disk job yet; try again in a few \
                    seconds"
                .to_owned(),
        );
    }
    if let Some(report) = result(home).filter(|report| report.state == State::Running) {
        return Err(format!(
            "the daemon is still busy with a disk job ({})",
            report.said
        ));
    }
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    let mut text = String::new();
    let _ = writeln!(text, "id {id}");
    let _ = writeln!(text, "kind {}", kind.name());
    let _ = writeln!(text, "path {}", path.display());
    if let Some(name) = name {
        let _ = writeln!(text, "name {name}");
    }
    if text.len() as u64 > MAX_JOB_BYTES {
        return Err("too many files for one command: name fewer at a time".to_owned());
    }
    if is_output(home, &path) {
        private_file(&path).map_err(|error| format!("could not make {JOB_OUTPUT}: {error}"))?;
    }
    replace(home, JOB, &text).map_err(|error| format!("could not write the job: {error}"))?;
    Ok(id)
}

/// The daemon's side: the waiting request, removed so it runs once. `None`
/// when there is none; `Some(Err)` for a file that is no job, which is
/// removed too, so it is not met again every two seconds.
pub fn take(home: &Path) -> Option<Result<Job, String>> {
    let path = home.join(JOB);
    // Claimed by a rename before it is read: a job asked between a read and
    // a removal would otherwise be removed unread.
    let claimed = home.join(format!("{JOB}.taken"));
    match std::fs::rename(&path, &claimed) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(error) => return Some(Err(format!("could not take {}: {error}", path.display()))),
    }
    let text = read_capped(&claimed);
    let _ = std::fs::remove_file(&claimed);
    let text = match text {
        Ok(Some(text)) => text,
        Ok(None) => return None,
        Err(error) => return Some(Err(format!("could not read {}: {error}", path.display()))),
    };
    let (mut id, mut kind, mut target, mut name) = (None, None, None, None);
    for (key, value) in fields(&text) {
        match key {
            "id" => id = value.trim().parse().ok(),
            "kind" => kind = Kind::parse(value.trim()),
            "path" => target = Some(PathBuf::from(value)),
            "name" => name = Some(value.to_owned()),
            _ => {}
        }
    }
    let job = (|| {
        let path = check_path(&target?).ok()?;
        Some(Job {
            id: id?,
            kind: kind?,
            path,
            name,
        })
    })();
    Some(job.ok_or_else(|| format!("{} is no disk job; ignored", path.display())))
}

/// At a daemon's start: a job its last process left running will never
/// finish, and would refuse every later one as busy. What an interrupted `get`
/// or `put NAME -` left in clear goes too, unless a job still waits for it or
/// another daemon runs, which may be writing it.
pub fn clear_stale(home: &Path) {
    if !home.join(JOB).exists() && !crate::daemon_holds(home) {
        let there = std::fs::read_dir(home).into_iter().flatten().flatten();
        for left in there {
            let name = left.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(JOB_OUTPUT) || name.starts_with(JOB_INPUT) {
                let _ = std::fs::remove_file(left.path());
            }
        }
    }
    if let Some(report) = result(home).filter(|report| report.state == State::Running) {
        report_line(
            home,
            report.id,
            State::Failed,
            &format!(
                "the service stopped during it ({}); nothing was switched unless it says so, \
                 try again",
                report.said
            ),
        );
    }
}

/// Say how a job went.
pub fn report(home: &Path, id: u64, state: State, said: &str) {
    report_line(home, id, state, said);
}

fn report_line(home: &Path, id: u64, state: State, said: &str) {
    let mut text = String::new();
    let _ = writeln!(text, "id {id}");
    let _ = writeln!(text, "state {}", state.name());
    // One line: the reader takes the rest of it.
    let said: String = said.chars().take(MAX_SAID).collect();
    let _ = writeln!(text, "said {}", said.replace(['\n', '\r'], " "));
    if let Err(error) = replace(home, JOB_RESULT, &text) {
        eprintln!("itsanas: could not write the disk job's result: {error}");
    }
}

/// The last job's result, if any.
pub fn result(home: &Path) -> Option<Report> {
    let text = read_capped(&home.join(JOB_RESULT)).ok()??;
    let (mut id, mut state, mut said) = (None, None, String::new());
    for (key, value) in fields(&text) {
        match key {
            "id" => id = value.trim().parse().ok(),
            "state" => {
                state = match value.trim() {
                    "running" => Some(State::Running),
                    "done" => Some(State::Done),
                    "failed" => Some(State::Failed),
                    _ => None,
                }
            }
            "said" => value.clone_into(&mut said),
            _ => {}
        }
    }
    Some(Report {
        id: id?,
        state: state?,
        said,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn absolute(dir: &Path, name: &str) -> PathBuf {
        std::path::absolute(dir.join(name)).expect("absolute")
    }

    #[test]
    fn a_job_asked_is_taken_once_and_its_result_read_back() {
        let home = tempfile::tempdir().expect("home");
        let target = absolute(home.path(), "backup dir");
        let id = ask(home.path(), Kind::Export, &target).expect("asked");
        assert!(
            ask(home.path(), Kind::Restore, &target).is_err(),
            "a second job while one waits"
        );
        let job = take(home.path()).expect("one").expect("a job");
        assert_eq!(
            job,
            Job {
                id,
                kind: Kind::Export,
                path: target.clone(),
                name: None,
            }
        );
        assert!(take(home.path()).is_none(), "taken twice");

        report(home.path(), id, State::Running, "exporting");
        assert!(
            ask(home.path(), Kind::Export, &target).is_err(),
            "a second job while one runs"
        );
        report(home.path(), id, State::Done, "line one\nline two");
        let read = result(home.path()).expect("a result");
        assert_eq!((read.id, read.state), (id, State::Done));
        assert_eq!(read.said, "line one line two");
        for kind in [
            Kind::MoveVault { same_disk: false },
            Kind::MoveVault { same_disk: true },
            Kind::Restore,
            Kind::List,
            Kind::Put,
            Kind::Get,
            Kind::Remove { now: false },
            Kind::Remove { now: true },
            Kind::Trash,
            Kind::ConvertPacks,
            Kind::Free { keep: false },
            Kind::Free { keep: true },
            Kind::Move,
            Kind::Versions,
        ] {
            ask(home.path(), kind, &target).expect("asked");
            assert_eq!(take(home.path()).expect("one").expect("job").kind, kind);
        }
    }

    #[test]
    fn a_job_left_running_by_a_dead_daemon_does_not_block_the_next() {
        let home = tempfile::tempdir().expect("home");
        report(home.path(), 7, State::Running, "moving the vault");
        let target = absolute(home.path(), "elsewhere");
        assert!(ask(home.path(), Kind::Export, &target).is_err());
        clear_stale(home.path());
        assert_eq!(result(home.path()).expect("result").state, State::Failed);
        ask(home.path(), Kind::Export, &target).expect("asked after the clear");
    }

    /// `trash delete` with many names arrives whole or is refused: cut at 8 KB
    /// it deleted the files that fitted and said it was done. Sabotage: read
    /// with `take(MAX_JOB_BYTES)` and no check of the length.
    #[test]
    fn red_team_a_long_list_of_files_is_never_cut() {
        let home = tempfile::tempdir().expect("home");
        let target = absolute(home.path(), "out");
        let names: Vec<String> = (0..2_000).map(|n| format!("photos/{n:06}.jpg")).collect();
        let name = names.join("\t");
        ask_named(home.path(), Kind::Trash, &target, Some(&name)).expect("asked");
        let job = take(home.path()).expect("one").expect("a job");
        assert_eq!(job.name.as_deref(), Some(&*name), "the list arrived cut");

        let long = "x".repeat(300_000);
        assert!(ask_named(home.path(), Kind::Trash, &target, Some(&long)).is_err());
        assert!(!home.path().join(JOB).exists(), "written all the same");
        let by_hand = format!("id 1\nkind trash\npath {}\nname {long}\n", target.display());
        std::fs::write(home.path().join(JOB), by_hand).expect("write");
        assert!(take(home.path()).expect("one").is_err(), "a cut job is run");

        report(home.path(), 9, State::Done, &"é".repeat(300_000));
        assert!(result(home.path()).is_some(), "a long answer is never read");
    }

    /// What `get` to a terminal and `put NAME -` leave in clear when they are
    /// interrupted goes at the daemon's next start, and only its owner reads
    /// it meanwhile. Sabotage: leave them in `clear_stale`.
    #[test]
    fn red_team_an_interrupted_command_leaves_no_clear_file_in_the_home() {
        let home = tempfile::tempdir().expect("home");
        let (output, input) = (
            absolute(home.path(), JOB_OUTPUT),
            home.path().join(JOB_INPUT),
        );
        std::fs::write(&output, "an older answer").expect("write");
        ask_named(home.path(), Kind::Get, &output, Some("a.txt")).expect("asked");
        assert_eq!(std::fs::read(&output).expect("read"), b"", "an old answer");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let meta = std::fs::metadata(&output).expect("meta");
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        }
        std::fs::write(&input, "in clear").expect("write");
        clear_stale(home.path());
        assert!(input.exists(), "a job that waits lost what it stores");

        let _ = take(home.path());
        clear_stale(home.path());
        assert!(!output.exists() && !input.exists(), "left in clear");
    }

    #[test]
    fn red_team_a_path_cannot_smuggle_lines_into_the_job() {
        let home = tempfile::tempdir().expect("home");
        let sneaky = absolute(home.path(), "x\nkind restore");
        assert!(ask(home.path(), Kind::Export, &sneaky).is_err());
        assert!(!home.path().join(JOB).exists(), "nothing was written");
        assert!(ask(home.path(), Kind::Export, Path::new("relative/dir")).is_err());

        // A file written by hand with the same trick is refused by the daemon.
        std::fs::write(home.path().join(JOB), "id 1\nkind export\npath relative\n").expect("write");
        assert!(take(home.path()).expect("one").is_err());
        assert!(
            !home.path().join(JOB).exists(),
            "a bad job is not met again"
        );
    }
}
