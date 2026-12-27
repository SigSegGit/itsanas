//! The last step: does it work, seen from outside, within a deadline.
//!
//! Four questions, each answered by looking rather than by trusting the steps
//! before it -- a setup that reports success on a machine that does not sync
//! is the failure this whole wizard exists to end (the live test of
//! 2026-10-06 found machines "installed" that had never synced a file):
//!
//! 1. **Is the daemon healthy?** `status --brief`'s rule ([`crate::brief_status`]):
//!    it holds the store and wrote a snapshot within two intervals.
//! 2. **Does the coordinator list this device?** What the account's other
//!    machines will be told when they look for it.
//! 3. **Can the outside reach it?** The coordinator dials back -- `doctor`'s
//!    network half ([`crate::network_check`]), called, not copied.
//! 4. **Does the folder sync?** A small file written into it must show up in
//!    the snapshot's file count; then it is removed.
//!
//! Each answer is a [`Finding`] with a verdict, what was seen, and the one
//! thing to do when it failed. The [`Report`] is data, so the web page of
//! 0w (4) shows the same findings this terminal prints.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use std::fmt::Write as _;

use itsanas_node::node::Identity;

use crate::{coordinator::Reachability, node::Node};

/// What one check concluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Passed,
    Failed,
    /// Not asked, or not answerable here; says why in the detail.
    Skipped,
}

/// One check: its verdict, what was seen, and what to do if it failed.
#[derive(Clone, Debug)]
pub(crate) struct Finding {
    pub(crate) what: &'static str,
    pub(crate) verdict: Verdict,
    pub(crate) detail: String,
    /// Empty unless it failed.
    pub(crate) remedy: String,
}

impl Finding {
    fn passed(what: &'static str, detail: impl Into<String>) -> Self {
        Self {
            what,
            verdict: Verdict::Passed,
            detail: detail.into(),
            remedy: String::new(),
        }
    }

    fn skipped(what: &'static str, detail: impl Into<String>) -> Self {
        Self {
            what,
            verdict: Verdict::Skipped,
            detail: detail.into(),
            remedy: String::new(),
        }
    }

    fn failed(what: &'static str, detail: impl Into<String>, remedy: impl Into<String>) -> Self {
        Self {
            what,
            verdict: Verdict::Failed,
            detail: detail.into(),
            remedy: remedy.into(),
        }
    }

    /// One line for a terminal.
    pub(crate) fn line(&self) -> String {
        let mark = match self.verdict {
            Verdict::Passed => "ok  ",
            Verdict::Failed => "FAIL",
            Verdict::Skipped => "skip",
        };
        if self.remedy.is_empty() {
            format!("{mark} {}: {}", self.what, self.detail)
        } else {
            format!(
                "{mark} {}: {}\n       what to do: {}",
                self.what, self.detail, self.remedy
            )
        }
    }
}

/// Every finding, in the order they were checked.
#[derive(Clone, Debug, Default)]
pub(crate) struct Report {
    pub(crate) findings: Vec<Finding>,
}

impl Report {
    pub(crate) fn failures(&self) -> Vec<&Finding> {
        self.findings
            .iter()
            .filter(|finding| finding.verdict == Verdict::Failed)
            .collect()
    }

    pub(crate) fn summary(&self) -> String {
        let count = |verdict| {
            self.findings
                .iter()
                .filter(|finding| finding.verdict == verdict)
                .count()
        };
        format!(
            "{} passed, {} failed, {} skipped",
            count(Verdict::Passed),
            count(Verdict::Failed),
            count(Verdict::Skipped)
        )
    }
}

/// What the checks need.
#[derive(Debug)]
pub(crate) struct Inputs<'a> {
    pub(crate) home: &'a Path,
    /// The keys, when a coordinator is set (checks 2 and 3 sign with them).
    pub(crate) identity: Option<&'a Identity>,
    /// Whether a background service was meant to be running.
    pub(crate) daemon_expected: bool,
    /// A phone: the app is the node, it has no listener, and nobody dials it.
    pub(crate) phone: bool,
    pub(crate) folder: Option<&'a Path>,
    /// How long the daemon and the folder have to show themselves.
    pub(crate) deadline: Duration,
    /// Where the daemon's log is, for the remedies.
    pub(crate) log_hint: String,
}

/// Run every check.
pub(crate) fn run(inputs: &Inputs<'_>) -> Report {
    let started = Instant::now();
    let mut findings = vec![daemon_health(inputs, started)];
    let healthy = findings[0].verdict == Verdict::Passed;
    match inputs.identity {
        None => {
            findings.push(Finding::skipped(
                "listed by the coordinator",
                "no coordinator is set",
            ));
            findings.push(Finding::skipped(
                "reachable from outside",
                "no coordinator is set to dial back",
            ));
        }
        Some(identity) => findings.extend(network_findings(identity, healthy, inputs.phone)),
    }
    findings.push(if inputs.phone {
        Finding::skipped("the folder syncs", "a phone picks its folder in the app")
    } else if healthy {
        canary(inputs, started)
    } else {
        Finding::skipped(
            "the folder syncs",
            "no healthy daemon to take a file in; start it, then run setup again",
        )
    });
    Report { findings }
}

/// The words of [`crate::brief_status`] that mean the daemon does not work.
const NOT_RUNNING: [&str; 6] = [
    "stopped",
    "unknown",
    "stale",
    "departed",
    "twin",
    "signed-out",
];

fn daemon_health(inputs: &Inputs<'_>, started: Instant) -> Finding {
    const WHAT: &str = "the daemon is healthy";
    if inputs.phone {
        return Finding::skipped("the background service", "the app does this itself");
    }
    if !inputs.daemon_expected {
        return Finding::skipped(WHAT, "no background service was asked for");
    }
    let last = loop {
        let running = itsanas_store::Store::is_locked(Node::store_path(inputs.home));
        let state = crate::brief_status(inputs.home, running, itsanas_discover::now_unix());
        // The other words are of the account or of a disk, by a daemon that
        // runs: too few copies elsewhere yet, as every first machine has, or
        // another machine off for two days. The icon and `status` say them.
        let word = state.split(' ').next().unwrap_or_default();
        if !NOT_RUNNING.contains(&word) {
            return Finding::passed(WHAT, state);
        }
        if started.elapsed() >= inputs.deadline {
            break state;
        }
        std::thread::sleep(Duration::from_secs(1));
    };
    Finding::failed(
        WHAT,
        format!("after {} s it is still {last:?}", inputs.deadline.as_secs()),
        format!(
            "read the daemon's log ({}); a first round can be slow, so run `itsanas status \
             --brief` again in a minute",
            inputs.log_hint
        ),
    )
}

/// The verdict on what the coordinator saw when it dialled back.
///
/// Unreachable is a failure only when this machine **announces** an address:
/// then somebody meant it to be reached there. A laptop announcing nothing
/// takes part by dialling out, and calling that a failure is what sends
/// somebody to rewire a router that works (the same rule as `doctor`).
pub(crate) fn reach_finding(inbound: &crate::Inbound, announced: Option<&str>) -> Finding {
    const WHAT: &str = "reachable from outside";
    match (inbound, announced) {
        (crate::Inbound::Answered(Reachability::Reachable(detail)), _) => {
            Finding::passed(WHAT, detail.clone())
        }
        (crate::Inbound::Answered(Reachability::Unreachable(detail)), Some(announce)) => {
            Finding::failed(
                WHAT,
                format!("this machine announces {announce}, and nothing reached it: {detail}"),
                "check the router's forward, and that it points at this machine's listening port \
                 (`itsanas listen`)",
            )
        }
        (crate::Inbound::Answered(Reachability::Unreachable(_)), None) => Finding::skipped(
            WHAT,
            "nothing dials in, which is expected: this machine announces no address and takes \
             part by dialling out",
        ),
        (crate::Inbound::Answered(Reachability::Unknown(why)), _) => {
            Finding::skipped(WHAT, format!("not checked this time: {why}"))
        }
        (crate::Inbound::TooOld, _) => {
            Finding::skipped(WHAT, "this coordinator is too old to dial back")
        }
        (crate::Inbound::Failed(why), _) => Finding::skipped(WHAT, format!("not checked: {why}")),
    }
}

fn network_findings(identity: &Identity, healthy: bool, phone: bool) -> Vec<Finding> {
    const LISTED: &str = "listed by the coordinator";
    let check = crate::network_check(identity, !phone);
    let address = check.coordinator.clone().unwrap_or_default();
    match &check.outbound {
        Err(why) => vec![
            Finding::failed(
                LISTED,
                format!("the coordinator at {address} could not be reached: {why}"),
                "check the address, that the coordinator runs, and the firewall between",
            ),
            Finding::skipped("reachable from outside", "the coordinator was not reached"),
        ],
        Ok(peers) => {
            let listed = if peers.me_listed {
                Finding::passed(
                    LISTED,
                    format!(
                        "{address} lists this device, and {} other machine(s) of the account",
                        peers.elsewhere
                    ),
                )
            } else {
                Finding::failed(
                    LISTED,
                    format!("{address} answered, and does not list this device"),
                    "run `itsanas register`; its message says why the coordinator refused",
                )
            };
            let reach = match (&check.inbound, healthy) {
                // Outbound is all a phone has: a dial-back would fail by design.
                _ if phone => Finding::skipped(
                    "reachable from outside",
                    "a phone dials out and is never dialled back",
                ),
                (_, false) => Finding::skipped(
                    "reachable from outside",
                    "nothing is listening yet, so a dial-back would prove nothing",
                ),
                (Some(inbound), true) => {
                    reach_finding(inbound, identity.config.announce.as_deref())
                }
                (None, true) => Finding::skipped("reachable from outside", "not asked"),
            };
            vec![listed, reach]
        }
    }
}

/// The snapshot's stamp and file count, if it has both.
pub(crate) fn snapshot_counts(text: &str) -> Option<(u64, u64)> {
    let mut lines = text.lines();
    let stamp = lines
        .next()?
        .strip_prefix("snapshot ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let files = lines
        .find_map(|line| line.trim_start().strip_prefix("files"))?
        .trim()
        .parse()
        .ok()?;
    Some((stamp, files))
}

fn read_counts(home: &Path) -> Option<(u64, u64)> {
    snapshot_counts(&std::fs::read_to_string(home.join(crate::node::SNAPSHOT)).ok()?)
}

/// Ask the running daemon for a round now (`itsanas sync-now`'s request).
pub(crate) fn ask_for_a_round(home: &Path) {
    if let Ok(mut control) = crate::control::Control::read(home) {
        control.sync_asked = Some(itsanas_discover::now_unix());
        let _ = control.write(home);
    }
}

/// The file setup leaves in a new folder, synced like any other: what a
/// person opens on their second machine to see that it works.
pub(crate) const WELCOME_FILE: &str = "welcome.txt";
const WELCOME_TEXT: &str = "Welcome to ITSaNAS.\n\n\
This file was put here by setup to check that this folder syncs. If you can\n\
read it on another of your machines, it works: whatever you put in this folder\n\
appears there too, sealed so that the members who keep copies cannot read it.\n\n\
You can delete this file.\n";

fn canary(inputs: &Inputs<'_>, started: Instant) -> Finding {
    const WHAT: &str = "the folder syncs";
    let Some(folder) = inputs.folder else {
        return Finding::skipped(WHAT, "no folder is set");
    };
    if crate::control::paused_on_disk(inputs.home) {
        return Finding::skipped(WHAT, "syncing is paused; `itsanas resume` resumes it");
    }
    let Some((stamp, files)) = read_counts(inputs.home) else {
        return Finding::failed(
            WHAT,
            "the daemon has written no snapshot to compare with",
            format!("read the daemon's log ({})", inputs.log_hint),
        );
    };
    // The witness: `welcome.txt`, kept, so the person sees in the folder --
    // and on their other machines -- the proof that it syncs (Nicolas,
    // 2026-10-07). When a welcome is there already (setup run again, or one
    // arrived from another machine), a throwaway file proves it instead.
    let welcome = folder.join(WELCOME_FILE);
    let keep = !welcome.exists();
    let path = if keep {
        welcome
    } else {
        let mut tag = [0u8; 6];
        let _ = getrandom::fill(&mut tag);
        folder.join(format!(
            "itsanas-setup-check-{}.txt",
            tag.iter().fold(String::new(), |mut hex, b| {
                let _ = write!(hex, "{b:02x}");
                hex
            })
        ))
    };
    let text = if keep {
        WELCOME_TEXT
    } else {
        "Written by `itsanas setup` to check that this folder syncs. It removes itself.\n"
    };
    if let Err(error) = std::fs::write(&path, text) {
        return Finding::failed(
            WHAT,
            format!("could not write into {}: {error}", folder.display()),
            "check that the folder is there and yours to write",
        );
    }
    ask_for_a_round(inputs.home);
    // The whole deadline again, not what the daemon check left: a first round
    // on a machine that just joined can be long, and that is not a failure.
    let seen = loop {
        match read_counts(inputs.home) {
            Some((now, count)) if now > stamp && count > files => break true,
            _ if started.elapsed() >= inputs.deadline.saturating_mul(2) => break false,
            _ => std::thread::sleep(Duration::from_secs(1)),
        }
    };
    if !keep {
        let _ = std::fs::remove_file(&path);
        ask_for_a_round(inputs.home);
    }
    if seen {
        Finding::passed(
            WHAT,
            if keep {
                format!(
                    "{} reached the account: open it on another of your machines",
                    path.display()
                )
            } else {
                format!(
                    "a file written into {} reached the account, and was removed",
                    folder.display()
                )
            },
        )
    } else {
        Finding::failed(
            WHAT,
            format!(
                "a file written into {} did not reach the account in time",
                folder.display()
            ),
            format!(
                "read the daemon's log ({}); `itsanas status` says whether the folder is reachable",
                inputs.log_hint
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreachable_laptop_is_not_a_failure_an_unreachable_forward_is() {
        let unreachable = crate::Inbound::Answered(Reachability::Unreachable("refused".to_owned()));
        assert_eq!(
            reach_finding(&unreachable, None).verdict,
            Verdict::Skipped,
            "a laptop that dials out was failed for not being dialled: its owner would go and \
             rewire a router that works"
        );
        let failed = reach_finding(&unreachable, Some("example.org:9801"));
        assert_eq!(
            failed.verdict,
            Verdict::Failed,
            "an announced address nothing reaches was passed: other members would dial it and \
             never sync with this machine"
        );
        assert!(
            !failed.remedy.is_empty(),
            "a failure that says nothing about what to do"
        );
        assert_eq!(
            reach_finding(
                &crate::Inbound::Answered(Reachability::Unknown("asked recently".to_owned())),
                Some("example.org:9801")
            )
            .verdict,
            Verdict::Skipped,
            "a dial-back that was not tried was reported as a verdict"
        );
    }

    #[test]
    fn the_snapshot_count_is_read_as_the_daemon_writes_it() {
        assert_eq!(
            snapshot_counts("snapshot 1759750000 every 300\n  files           12\n  other 3\n"),
            Some((1_759_750_000, 12)),
            "the canary could never be seen arriving, and every setup would fail its last check"
        );
        assert_eq!(
            snapshot_counts("  files 3\n"),
            None,
            "a snapshot with no stamp was read as a fresh one"
        );
    }

    /// The first machine of an account has no copy elsewhere by definition,
    /// so its icon says `exposed` (MVP.md test L). That is the account's
    /// state, not the daemon's: setup must pass "the daemon is healthy" on
    /// it, or every first setup ends on a failure about a working daemon.
    /// Sabotage: drop `exposed` from the accepted states.
    #[test]
    fn the_first_machine_of_an_account_passes_the_daemon_check_while_exposed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("node");
        // Held open, as a running daemon holds the store.
        let (_node, _) = Node::create(&home, "a passphrase", "camille").expect("create");
        std::fs::write(
            home.join(crate::node::SNAPSHOT),
            format!(
                "snapshot {} every 300 version 0.1.13 copies 0 of 2\n  files 1\n",
                itsanas_discover::now_unix()
            ),
        )
        .expect("snapshot");
        let inputs = Inputs {
            home: &home,
            identity: None,
            daemon_expected: true,
            phone: false,
            folder: None,
            deadline: Duration::from_millis(200),
            log_hint: "the test".to_owned(),
        };
        let found = daemon_health(&inputs, Instant::now());
        assert_eq!(found.verdict, Verdict::Passed, "{found:?}");
        // Another machine off for two days: a coordinator changed in Settings
        // was said not saved. Unlike a daemon that writes nothing any more.
        let now = itsanas_discover::now_unix();
        for (words, verdict) in [
            (
                format!("{now} every 300 version 0.1.13 copies 2 of 2 unseen 200000 =twin"),
                Verdict::Passed,
            ),
            (
                format!("{} every 300 version 0.1.13", now - 9_000),
                Verdict::Failed,
            ),
        ] {
            let text = format!("snapshot {words}\n  files 1\n");
            std::fs::write(home.join(crate::node::SNAPSHOT), text).expect("snapshot");
            let found = daemon_health(&inputs, Instant::now());
            assert_eq!(found.verdict, verdict, "{found:?}");
        }
    }

    /// A daemon that counts the folder's files into the snapshot each
    /// 100 ms, as the real one does each round.
    fn fake_daemon(home: &Path, folder: &Path, stop: &std::sync::atomic::AtomicBool) {
        let mut stamp = 1_000_u64;
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            stamp += 1;
            let files = std::fs::read_dir(folder).map_or(0, Iterator::count);
            // A rename, as a reader must never see a half-written snapshot: a
            // plain write truncates first, and a macOS runner read it empty.
            let partial = home.join("snapshot.partial");
            let _ = std::fs::write(
                &partial,
                format!("snapshot {stamp} every 300\n  files {files}\n"),
            );
            let _ = std::fs::rename(&partial, home.join(crate::node::SNAPSHOT));
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    #[test]
    fn the_folder_check_leaves_a_welcome_file_and_never_a_second_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("node");
        let folder = dir.path().join("folder");
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&folder).expect("folder");
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| fake_daemon(&home, &folder, &stop));
            // Until its first snapshot is there, not a fixed sleep: a busy
            // macOS runner took longer than 250 ms to write it.
            let started = Instant::now();
            while read_counts(&home).is_none() && started.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let inputs = Inputs {
                home: &home,
                identity: None,
                daemon_expected: true,
                phone: false,
                folder: Some(&folder),
                deadline: Duration::from_secs(5),
                log_hint: "the test".to_owned(),
            };
            let first = canary(&inputs, Instant::now());
            let second = canary(&inputs, Instant::now());
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(first.verdict, Verdict::Passed, "{first:?}");
            assert!(
                folder.join(WELCOME_FILE).is_file(),
                "setup removed its witness: the person has nothing to open on another machine \
                 to see that the folder syncs"
            );
            assert_eq!(second.verdict, Verdict::Passed, "{second:?}");
        });
        let names: Vec<_> = std::fs::read_dir(&folder)
            .expect("read")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(
            names,
            vec![std::ffi::OsString::from(WELCOME_FILE)],
            "setup run twice left more than one file in the person's folder"
        );
    }
}
