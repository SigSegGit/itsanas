//! What the window of a portable copy says to the person in front of it.
//!
//! A service's log is read when something is wrong. This one is the only
//! thing the person sees, and it never said that the files were all there,
//! nor what happened when the drive was pulled out: the owner watched it for
//! an hour, unplugged the drive to leave, and was told to run `itsanas init`
//! (2026-12-02).

use std::{
    io::{BufRead as _, IsTerminal as _},
    path::Path,
    process::Stdio,
};

use itsanas_net::session;

use crate::{node::Node, setup::web::desktop};

/// What the window last said about the files.
#[derive(Debug, Default, PartialEq, Eq)]
enum Said {
    /// Nothing, or something moved since.
    #[default]
    Nothing,
    /// This line, which did not let the drive go.
    Wait(String),
    /// That the drive may go: until news, nothing is looked at again.
    LetGo,
}

/// Where a portable copy stands, across its rounds.
#[derive(Debug, Default)]
pub(crate) struct Carried {
    /// Machines of the account that this round exchanged everything with.
    whole: usize,
    /// Those it could not, and folder passes that failed.
    short: usize,
    /// Logs this round had to leave out: a removed machine's, or a new one's
    /// not known here yet.
    strays: usize,
    /// The same, the round before.
    strays_before: usize,
    /// Whether a file changed here since the round began: not sent yet.
    changed: bool,
    /// Whether a change made here is not known to be on another machine.
    unsent: bool,
    /// Whether the last round that reached a machine brought everything.
    all_here: bool,
    /// What was last said, so it is said when it changes or after news.
    said: Said,
}

impl Carried {
    /// A round starts: what was changed here before it goes out with it.
    pub(crate) fn round(&mut self) {
        self.strays_before = self.strays;
        (self.whole, self.short, self.strays) = (0, 0, 0);
        self.changed = false;
    }

    /// A machine of the account answered: whether everything went both ways,
    /// and how many logs were left out.
    pub(crate) fn machine(&mut self, everything: bool, strays: usize) {
        if everything {
            self.whole += 1;
        } else {
            self.short += 1;
        }
        self.strays = self.strays.max(strays);
    }

    /// A folder pass moved files, some of them changed here or not.
    pub(crate) fn moved(&mut self, here: bool) {
        self.changed |= here;
        self.unsent |= here;
        self.said = Said::Nothing;
    }

    /// A folder pass failed: what is on the drive is not known.
    pub(crate) fn failed(&mut self) {
        self.short += 1;
    }

    /// Whether a change made here is not known to be on another machine.
    pub(crate) const fn unsent(&self) -> bool {
        self.unsent
    }

    /// Whether this round brought everything there is, and left nothing to
    /// send: a machine of the account exchanged all, and none fell short. A
    /// log left out may be a new machine's, admitted by the next round; still
    /// left out then, it is one that stays out, and is waited for no longer.
    const fn settled(&self) -> bool {
        self.whole > 0 && self.short == 0 && !self.changed && self.strays <= self.strays_before
    }

    /// What to say after a round, if it is news. `look` answers the line and
    /// whether everything is on another machine too; it reads the whole
    /// account, so it is not asked again once the drive was let go.
    fn news(&mut self, look: impl FnOnce() -> Option<(String, bool)>) -> Option<String> {
        if !self.settled() {
            self.all_here &= self.whole + self.short == 0;
            return None;
        }
        self.all_here = true;
        if self.said == Said::LetGo {
            return None;
        }
        let (text, elsewhere) = look()?;
        self.unsent &= !elsewhere;
        let now = if elsewhere {
            Said::LetGo
        } else {
            Said::Wait(text.clone())
        };
        (std::mem::replace(&mut self.said, now) != Said::Wait(text.clone())).then_some(text)
    }

    /// The last thing said before `stopped.`: whether the drive has
    /// everything, and whether what was done on it went out.
    pub(crate) const fn parting(&self) -> &'static str {
        if self.unsent {
            "Your last changes are on this drive only so far: they reach your other machines the next time you start it."
        } else if self.all_here {
            "Everything is on this drive and on your other machines: you can eject it."
        } else {
            "Some files may still be missing from this drive: start it again later to bring them."
        }
    }
}

/// Whether a machine of the account and this one exchanged everything: it had
/// the content of all it told of, and took every change made here. A change
/// it refused is on this drive only, and a deletion has no content whose
/// copies would tell.
pub(crate) const fn whole(wire: session::Scope, report: &session::RoundReport) -> bool {
    matches!(wire, session::Scope::Everything)
        && !report.pull.needs_another_round()
        && !report.push.twin
        && !report.push.more
        && report.push.segments_accepted == report.push.segments_offered
}

/// What is said once everything is here. `files` is how many the account has,
/// `missing` how many of them the folder does not show, `elsewhere` whether
/// everything is on another machine too.
fn done(folder: &Path, files: usize, missing: usize, elsewhere: bool) -> String {
    let (here, rest) = if missing == 0 {
        (format!("the account's {files} file(s) are in"), "")
    } else {
        (
            format!(
                "{} of the account's {files} files are in",
                files.saturating_sub(missing)
            ),
            "\n  The others are on your other machines only; lines above say why.",
        )
    };
    let next = if elsewhere {
        "It is all on other machines too. To stop: press Ctrl-C, wait for \"stopped.\", then eject the drive."
    } else {
        "Some of it is on this drive only so far. Leave this window open until it says otherwise."
    };
    format!(
        "\nUP TO DATE: {here} {}.{rest}\n  {next}\n",
        folder.display()
    )
}

/// Say, after a round of a portable copy, that everything is here, when it is.
pub(crate) fn say_if_done(node: &Node, left_out: usize, carried: &mut Carried) {
    let Some(folder) = node.config.folder.as_deref() else {
        return;
    };
    if !crate::portable::is_portable(&node.home) {
        return;
    }
    let text = carried.news(|| {
        let files = node.store.entries().ok()?;
        // Counted on the drive rather than trusted: a name this system refuses
        // or a file left elsewhere on purpose is not there to be opened.
        let absent = files
            .iter()
            .filter(|(path, _)| !folder.join(path).is_file())
            .count();
        let coverage = node.store.coverage(itsanas_discover::now_unix()).ok()?;
        let elsewhere = coverage.live_chunks == 0 || coverage.complete_elsewhere > 0;
        let text = done(folder, files.len(), absent.max(left_out), elsewhere);
        Some((text, elsewhere))
    });
    if let Some(text) = text {
        println!("{text}");
    }
}

/// Said at the start, under the banner.
pub(crate) fn welcome(folder: &Path) -> String {
    format!(
        "Your files: {}\n  \
         An ordinary folder: open, add, change or delete files in it.\n  \
         Your other machines follow while this window is open, and it says when\n  \
         everything is up to date.\n",
        folder.display()
    )
}

/// Show the folder in the file manager: asked by the launcher, when it was
/// double-clicked. A folder that will not open is no reason not to sync.
pub(crate) fn show_files(node: &Node) {
    let Some(folder) = node.config.folder.as_deref().filter(|f| f.is_dir()) else {
        return;
    };
    if !desktop::desktop_here() {
        return;
    }
    if let Ok(mut child) = desktop::open_command(std::env::consts::OS, folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || child.wait());
    }
}

/// The drive went away under a running copy.
pub(crate) const UNPLUGGED: &str = concat!(
    "\nThe drive was unplugged while ITSaNAS was running, so it stopped.\n",
    "  Your account and your files are still on it: plug it back in and start it\n",
    "  again, and it carries on where it was. Next time, press Ctrl-C, wait for\n",
    "  \"stopped.\", and eject the drive first."
);

/// Say [`UNPLUGGED`], and wait for a key when somebody is there: the launcher
/// that would have kept the window open went away with the drive.
pub(crate) fn unplugged() {
    eprintln!("{UNPLUGGED}");
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        eprintln!("Press Enter to close.");
        let _ = stdin.lock().read_line(&mut String::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Up to date" is what the person unplugs the drive on, so it is said
    /// only after a round in which a machine of the account exchanged
    /// everything, none fell short and nothing changed here meanwhile; once,
    /// and again after news. Sabotage: drop any condition of `settled`.
    #[test]
    fn red_team_up_to_date_is_said_only_when_everything_is_here_and_sent() {
        let say = |carried: &mut Carried| carried.news(|| Some(("done".into(), true))).is_some();
        let mut carried = Carried::default();
        carried.round();
        assert!(!say(&mut carried), "said with no machine reached");

        carried.machine(true, 0);
        carried.machine(false, 0);
        assert!(!say(&mut carried), "said while a machine fell short");

        carried.round();
        carried.machine(true, 0);
        carried.moved(true);
        assert!(!say(&mut carried), "said with a change not sent yet");

        carried.round();
        carried.machine(true, 0);
        carried.failed();
        assert!(!say(&mut carried), "said after a folder pass that failed");

        carried.round();
        carried.machine(true, 1);
        assert!(!say(&mut carried), "said before a new machine was let in");
        carried.round();
        carried.machine(true, 1);
        assert!(say(&mut carried), "a machine removed long ago silences it");

        carried.round();
        carried.machine(true, 1);
        assert!(
            carried
                .news(|| panic!("the account was read again"))
                .is_none(),
            "said again with no news"
        );
        carried.moved(false);
        assert!(say(&mut carried), "a file that came later is not said");
    }

    /// The last words before `stopped.` follow what is known: a change stays
    /// "on this drive only" until a round saw it on another machine. Sabotage:
    /// `unsent` cleared by a round that did not.
    #[test]
    fn red_team_the_last_words_say_when_a_change_did_not_go_out() {
        let mut carried = Carried::default();
        assert!(carried.parting().contains("may still be missing"));
        carried.moved(true);
        assert!(carried.parting().contains("on this drive only"));
        carried.round();
        carried.machine(true, 0);
        let _ = carried.news(|| Some(("only here".into(), false)));
        assert!(carried.unsent(), "a change no machine has counts as sent");
        carried.round();
        carried.machine(true, 0);
        let _ = carried.news(|| Some(("done".into(), true)));
        assert!(!carried.unsent() && carried.parting().contains("you can eject it"));
        carried.round();
        let _ = carried.news(|| None);
        assert!(
            carried.parting().contains("eject"),
            "alone for a round is no loss"
        );
        carried.round();
        carried.machine(false, 0);
        let _ = carried.news(|| None);
        assert!(carried.parting().contains("may still be missing"));
    }

    /// A machine that refused a change made here did not take everything: a
    /// deletion has no content whose copies would say so. Sabotage: read the
    /// files received only.
    #[test]
    fn red_team_a_machine_that_refused_a_change_did_not_take_everything() {
        let everything = session::Scope::Everything;
        let mut report = session::RoundReport::default();
        assert!(whole(everything, &report));
        assert!(!whole(session::Scope::Metadata, &report));
        report.push.segments_offered = 1;
        assert!(
            !whole(everything, &report),
            "a refused change counts as sent"
        );
        report.push.segments_accepted = 1;
        assert!(whole(everything, &report));
        report.push.twin = true;
        assert!(!whole(everything, &report));
        report.push.twin = false;
        report.push.more = true;
        assert!(
            !whole(everything, &report),
            "files still to send count as sent"
        );
        report.push.more = false;
        report.pull.deferred = 1;
        assert!(
            !whole(everything, &report),
            "a file not here counts as here"
        );
    }

    /// The drive may go only when its files are elsewhere too.
    #[test]
    fn the_drive_is_told_to_go_only_when_its_files_are_elsewhere_too() {
        let folder = Path::new("Fichiers");
        let all = done(folder, 20, 1, true);
        assert!(all.contains("19 of the account's 20 files"));
        assert!(all.contains("eject the drive"), "{all}");
        let alone = done(folder, 20, 0, false);
        assert!(!alone.contains("eject") && alone.contains("Leave this window open"));
        assert!(alone.contains("the account's 20 file(s)"), "{alone}");
    }
}
