//! One file of a release, by `curl`: taken up where a cut left it, and given
//! up when the line says nothing or the daemon stops. What arrives is not
//! trusted here: its signature and its hash are checked before it is used.

use std::{
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use super::Fetch;

/// Cuts in a row with nothing more received before a download is given up.
const TRIES: u32 = 5;
/// Tries in all, whatever each brought.
const MOST_TRIES: u32 = 60;

/// The real fetch from one source: `curl`, HTTPS only, redirects (GitHub's
/// `latest` is one) HTTPS only too.
pub(crate) struct Curl {
    base: String,
}

impl Curl {
    /// Files under `base`, a URL ending in `/`.
    pub(crate) fn at(base: impl Into<String>) -> Self {
        Self { base: base.into() }
    }
}

impl Fetch for Curl {
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> std::result::Result<(), String> {
        resuming(
            path,
            to,
            || {
                run(
                    &mut curl_command(&self.base, path, to, max_bytes),
                    (to, max_bytes),
                )
            },
            wait,
        )
    }
}

/// How one `curl` ended, when not well.
#[derive(Debug)]
pub(super) struct Failed {
    pub(super) code: Option<i32>,
    pub(super) said: String,
}

impl Failed {
    /// The line failed, not the server's answer: no address found, no
    /// connection, a part of the file, a timeout, TLS, nothing or a reset.
    fn line_was_lost(&self) -> bool {
        matches!(
            self.code,
            Some(6 | 7 | 16 | 18 | 28 | 35 | 52 | 55 | 56 | 92 | 95 | 96)
        )
    }

    /// The server does not go on from where the file stops.
    fn cannot_resume(&self) -> bool {
        self.code == Some(33) || self.said.contains("returned error: 416")
    }
}

/// `attempt` until the file at `to` is whole, each going on from what the
/// ones before it left there; `wait` says whether to go on after a pause.
pub(super) fn resuming(
    path: &str,
    to: &Path,
    mut attempt: impl FnMut() -> std::result::Result<(), Failed>,
    mut wait: impl FnMut(Duration) -> bool,
) -> std::result::Result<(), String> {
    let size = || std::fs::metadata(to).map_or(0, |file| file.len());
    // Never the end of one release after the start of another. A path that
    // names its version is one file for good: gone on from, whoever asked.
    if !path.starts_with("download/v") {
        let _ = std::fs::remove_file(to);
    }
    let (mut in_a_row, mut restarts) = (0, 0);
    for _ in 0..MOST_TRIES {
        let had = size();
        let Err(failed) = attempt() else {
            return Ok(());
        };
        if had > 0 && restarts < TRIES && failed.cannot_resume() {
            restarts += 1;
            let _ = std::fs::remove_file(to);
        } else if !failed.line_was_lost() {
            return Err(format!("could not download {path}: {}", failed.said));
        }
        in_a_row = if size() > had { 1 } else { in_a_row + 1 };
        // Nothing answers at all: the next source, or the next look.
        let nobody = size() == 0 && matches!(failed.code, Some(6 | 7));
        if nobody || in_a_row >= TRIES || !wait(Duration::from_secs(1 << in_a_row.min(5))) {
            return Err(format!(
                "the network was cut during the download; nothing was changed ({path}: {})",
                failed.said
            ));
        }
    }
    Err(format!("the network was cut too often to download {path}"))
}

/// How often a press tries again a line that is down, and for how long in
/// all: a train between two stations, not a night.
const AGAIN: Duration = Duration::from_secs(15);
const MOST_WAITS: u32 = 120;

/// The error [`resuming`] gives up with when the line, and nothing else, failed.
pub(super) fn is_cut(said: &str) -> bool {
    said.contains("the network was cut")
}

/// A press's way to fetch: a line that is down is waited for, saying so
/// through `down`, and each file goes on from what is here.
pub(super) struct Patient<'a> {
    pub(super) fetch: &'a dyn Fetch,
    pub(super) down: &'a dyn Fn(bool),
    /// Whether to go on after a pause.
    pub(super) pause: &'a dyn Fn(Duration) -> bool,
}

impl Fetch for Patient<'_> {
    fn get(&self, path: &str, to: &Path, max_bytes: u64) -> std::result::Result<(), String> {
        let mut went = self.fetch.get(path, to, max_bytes);
        for _ in 0..MOST_WAITS {
            if !went.as_ref().is_err_and(|said| is_cut(said)) {
                break;
            }
            (self.down)(true);
            if !(self.pause)(AGAIN) {
                break;
            }
            went = self.fetch.get(path, to, max_bytes);
        }
        (self.down)(false);
        went
    }
}

/// Wait `length`; whether to go on after it.
pub(super) fn wait(length: Duration) -> bool {
    for _ in 0..length.as_millis() / LOOK.as_millis() {
        if crate::daemon::stopping() {
            return false;
        }
        std::thread::sleep(LOOK);
    }
    true
}

const LOOK: Duration = Duration::from_millis(200);

/// Run `command` to its end, or kill it when the daemon stops: a download on
/// a silent line held a stop for as long as `curl` waits.
fn run(command: &mut Command, (to, max_bytes): (&Path, u64)) -> std::result::Result<(), Failed> {
    let not_run = |error| Failed {
        code: None,
        said: format!("could not run curl ({error}); is it installed?"),
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(not_run)?;
    while child.try_wait().map_err(not_run)?.is_none() {
        if crate::daemon::stopping() {
            let _ = child.kill();
        }
        // `--max-filesize` is not looked at by a curl older than 8.4 when the
        // answer does not say its size: one that never ends filled the disk.
        if std::fs::metadata(to).is_ok_and(|file| file.len() > max_bytes) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(to);
            return Err(Failed {
                code: None,
                said: format!("the answer is longer than {max_bytes} bytes"),
            });
        }
        std::thread::sleep(LOOK / 4);
    }
    let output = child.wait_with_output().map_err(not_run)?;
    if output.status.success() {
        return Ok(());
    }
    Err(Failed {
        code: output.status.code(),
        said: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    })
}

/// The `curl` call a download makes, apart so a test can read it: HTTPS
/// only, redirects included (GitHub sends `latest/download` to its CDN, and a
/// redirect to plain HTTP would hand the file to anyone on the path); a cap
/// on the size; the URL always under this project's releases, with the path
/// passed as one argument and never through a shell.
///
/// A line that brings nothing for a minute is given up; one that is slow is
/// not, for up to three hours: at 15 minutes in all, a program of 30 MB never
/// came down a line of 250 kbit/s.
pub(crate) fn curl_command(base: &str, path: &str, to: &Path, max_bytes: u64) -> Command {
    let mut command = Command::new("curl");
    command
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "30",
            "--speed-limit",
            "1",
            "--speed-time",
            "60",
            "--max-time",
            "10800",
            "--continue-at",
            "-",
            "--max-filesize",
            &max_bytes.to_string(),
            "--output",
        ])
        .arg(to)
        .arg(format!("{base}{}", path.trim_start_matches('/')));
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn failed(code: i32, said: &str) -> Failed {
        Failed {
            code: Some(code),
            said: said.to_owned(),
        }
    }

    /// A file served through cuts: `file` a piece at a time, going on from
    /// what is there. Returns the answer, the bytes sent and the waits.
    fn through_cuts(
        to: &Path,
        file: &[u8],
        piece: usize,
        code: i32,
    ) -> (std::result::Result<(), String>, usize, Vec<Duration>) {
        let (mut sent, mut waits) = (0, Vec::new());
        let answer = resuming(
            "file",
            to,
            || {
                let had = std::fs::read(to).map_or(0, |file| file.len());
                let end = (had + piece).min(file.len());
                let mut out = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(to)
                    .unwrap();
                out.write_all(&file[had..end]).unwrap();
                sent += end - had;
                if end == file.len() && piece > 0 {
                    Ok(())
                } else {
                    Err(failed(code, "curl: (56) reset"))
                }
            },
            |wait| {
                waits.push(wait);
                true
            },
        );
        (answer, sent, waits)
    }

    /// Sabotage: start over at each cut, or keep what another download left.
    #[test]
    fn red_team_a_download_goes_on_after_a_cut_and_never_from_another_file() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("itsanas.new");
        std::fs::write(&to, b"the start of an older release").unwrap();
        let file = itsanas_testkit::filler("release", 100_000);
        let (answer, sent, waits) = through_cuts(&to, &file, 9_000, 18);
        answer.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), file);
        assert_eq!(sent, file.len(), "something was downloaded twice");
        assert!(waits.iter().all(|wait| *wait <= Duration::from_secs(2)));
    }

    /// Sabotage: start over at the next try.
    #[test]
    fn red_team_a_version_s_file_goes_on_from_the_try_before() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("itsanas.new");
        std::fs::write(&to, b"half ").unwrap();
        resuming(
            "download/v0.2.0/itsanas",
            &to,
            || {
                let mut out = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&to)
                    .unwrap();
                out.write_all(b"and half").unwrap();
                Ok(())
            },
            |_| true,
        )
        .unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"half and half");
    }

    /// Sabotage: try for ever, or say `curl`'s words first.
    #[test]
    fn red_team_a_line_that_stays_down_is_given_up_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("itsanas.new");
        let (answer, _, waits) = through_cuts(&to, b"never", 0, 28);
        let said = answer.unwrap_err();
        assert_eq!(waits.len(), TRIES as usize - 1);
        assert!(said.starts_with("the network was cut"), "{said}");
        // Nobody there: another source is asked at once.
        let (answer, _, waits) = through_cuts(&to, b"never", 0, 7);
        assert!(answer.is_err() && waits.is_empty(), "{waits:?}");
    }

    /// Sabotage: ask again for what a server says it has not.
    #[test]
    fn red_team_an_answer_is_not_retried_and_a_server_that_cannot_resume_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("itsanas.new");
        let mut tries = 0;
        let said = resuming(
            "manifest.txt",
            &to,
            || {
                tries += 1;
                Err(failed(
                    22,
                    "curl: (22) The requested URL returned error: 404",
                ))
            },
            |_| true,
        )
        .unwrap_err();
        assert_eq!(tries, 1);
        assert!(super::super::is_missing(&said), "{said}");

        let mut answers = [Some(56), Some(33), None].into_iter();
        resuming(
            "file",
            &to,
            || {
                let there = to.exists();
                match answers.next().unwrap() {
                    Some(33) => Err(failed(33, "curl: (33) no ranges")),
                    Some(code) => {
                        std::fs::write(&to, b"part").unwrap();
                        Err(failed(code, "curl: (56) reset"))
                    }
                    None => {
                        assert!(!there, "went on where the server cannot");
                        Ok(())
                    }
                }
            },
            |_| true,
        )
        .unwrap();

        // Cut each time, and never going on: not sixty times the start of it.
        let mut starts = 0;
        let said = resuming(
            "file",
            &to,
            || {
                if to.exists() {
                    return Err(failed(33, "curl: (33) no ranges"));
                }
                starts += 1;
                std::fs::write(&to, b"part").unwrap();
                Err(failed(18, "curl: (18) bytes missing"))
            },
            |_| true,
        );
        assert!(said.is_err() && starts <= TRIES + 1, "{starts} starts");
    }

    /// THE ATTACK: an answer with no end, and a curl that does not look at
    /// `--max-filesize` for one that says no size. Sabotage: wait for curl.
    #[test]
    fn red_team_an_answer_with_no_end_is_cut_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("manifest.txt");
        std::fs::write(&to, [0; 2_000]).unwrap();
        let mut endless = Command::new(if cfg!(windows) { "ping" } else { "sleep" });
        if cfg!(windows) {
            endless.args(["-n", "60", "127.0.0.1"]);
        } else {
            endless.arg("60");
        }
        let began = std::time::Instant::now();
        let failed = run(&mut endless, (&to, 1_000)).unwrap_err();
        assert!(!failed.line_was_lost(), "tried again");
        assert!(!to.exists(), "left on the disk");
        assert!(began.elapsed() < Duration::from_secs(30));
    }
}
