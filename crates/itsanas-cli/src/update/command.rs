//! `itsanas update`, typed or asked for by the page and the trays: look,
//! install, restart every node, each step noted ([`super::gesture`]).

use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use itsanas_release::{ReleaseError, Version};

use super::{
    Found, NOTICE_FILE, Updater,
    download::{Patient, is_cut, wait},
    forget_the_old_program,
    gesture::{self, Progress, State, Step, Trouble},
    releases,
};
use crate::{
    error::{CliError, Result, io_at},
    node::Node,
    setup::ServiceControl,
};

/// Whether this process has said why it failed, in a person's words.
static SAID_PLAINLY: AtomicBool = AtomicBool::new(false);

/// The failure was said already: the caller prints nothing more.
pub(crate) fn said_plainly() -> bool {
    SAID_PLAINLY.load(Ordering::SeqCst)
}

/// `itsanas update [--check]`. With `plain`, an index of
/// [`crate::news::LANGUAGES`]: one sentence in that language, for a tray to
/// show, in place of the lines a terminal gets.
/// `home` is the one the command was given: a drive's, when its launcher runs
/// the program from elsewhere.
pub(crate) fn command(check_only: bool, plain: Option<usize>, home: Option<&Path>) -> Result<()> {
    let curl = releases();
    let updater = Updater::of_this_build(&curl)?;
    forget_the_old_program(&updater.exe);
    if check_only {
        return look(&updater);
    }
    // Replaced here, the program would come back old with the next container.
    if super::of_an_image() {
        return Err(CliError::Usage(format!(
            "not in a container: {}",
            super::how(true)
        )));
    }
    let drive = crate::portable::refresh::drive_of(&updater.exe, home)?;
    if let Some(root) = &drive {
        crate::portable::refresh::not_in_use(root)?;
    }
    // A drive is not this machine's: its update is said in its window.
    let homes = if drive.is_some() {
        Vec::new()
    } else {
        gesture::homes()
    };
    let say = |line: &str| {
        if plain.is_none() {
            println!("{line}");
        }
    };
    let Ok(_alone) = gesture::alone(&homes) else {
        let state = State::now(Step::Looking);
        println!(
            "{}",
            plain.map_or_else(
                || "another update is at work on this machine".to_owned(),
                |lang| state.said()[lang].clone()
            )
        );
        return Ok(());
    };
    let progress = Progress::start(homes);
    let mut restart = |version: Version, only_behind| {
        if let Some(root) = &drive {
            return crate::portable::refresh::finish(root, &updater.exe).map(|()| true);
        }
        Ok(restart_every_node(&updater.exe, version, only_behind, &say))
    };
    let (state, done) = press(&updater, progress, &say, &mut restart, &wait);
    if let Some(lang) = plain {
        // What a terminal would have read, for whoever is asked for help.
        if let (Err(error), Some(home)) = (&done, gesture::homes().first()) {
            let _ = crate::home_files::replace_quick(home, "update.log", format!("{error}\n"));
        }
        println!("{}", state.said()[lang]);
        SAID_PLAINLY.store(true, Ordering::SeqCst);
        // A daemon that did not come back is a failure too, already told.
        if matches!(state.step, Step::Failed(_)) {
            return Err(done
                .err()
                .unwrap_or_else(|| CliError::Usage(state.said()[0].clone())));
        }
    }
    done
}

/// `itsanas update --installed`: an installer put this program in place of an
/// older one, whose accounts go on under the version before until they are
/// restarted. Says how it went in one sentence; nothing, and a failure, where
/// no account is set up.
pub(crate) fn installed(lang: usize) -> Result<()> {
    SAID_PLAINLY.store(true, Ordering::SeqCst);
    let homes = gesture::homes();
    if homes.is_empty() {
        return Err(CliError::Usage("no account here yet".to_owned()));
    }
    let running = Version::running();
    let progress = Progress::start(homes);
    progress.restarting(running);
    let exe = std::env::current_exe().map_err(io_at(Path::new("<this program>")))?;
    let back = restart_every_node(&exe, running, true, &|_| {});
    let state = progress.end(if back {
        Step::Done
    } else {
        Step::Failed(Trouble::Asleep)
    });
    println!("{}", state.said()[lang]);
    Ok(())
}

/// One press: look for a release, install it, then have `restart` bring every
/// node onto it (its second argument: only those left on an older one). A line
/// that is down is waited for, `pause` by `pause`: on a train, a person pressed
/// again after each tunnel, and each time from the start (2026-12-24).
/// Returns how it ended, noted, and the technical reason of a failure.
pub(super) fn press(
    updater: &Updater<'_>,
    progress: Progress,
    say: &dyn Fn(&str),
    restart: &mut dyn FnMut(Version, bool) -> Result<bool>,
    pause: &dyn Fn(Duration) -> bool,
) -> (State, Result<()>) {
    let down = |down| progress.waiting(down);
    let fetch = Patient {
        fetch: updater.fetch,
        down: &down,
        pause,
    };
    let patient = updater.fetching(&fetch);
    let ended = |asleep: bool, well: Step| {
        if asleep {
            Step::Failed(Trouble::Asleep)
        } else {
            well
        }
    };
    let went = (|| -> Result<Step> {
        let found = match updater.check() {
            // The version in place may be the one a press before installed, its
            // node still stopped: starting that needs no network.
            Err(error) if is_cut(&error.to_string()) => {
                let back = !matches!(restart(updater.running, true), Ok(false));
                match patient.check() {
                    Err(_) if !back => return Ok(Step::Failed(Trouble::Asleep)),
                    found => found?,
                }
            }
            found => found?,
        };
        let manifest = match found {
            Found::NoKey => {
                say(&ReleaseError::NoKeyPinned.to_string());
                return Ok(Step::Failed(Trouble::Source));
            }
            Found::NotFromRelease(why) => {
                say(&why);
                return Ok(Step::Failed(Trouble::Source));
            }
            Found::UpToDate(version) => {
                say(&format!("{version} is up to date"));
                // What surrounds the program may not be: an update ended
                // before the restarts left a daemon, or a drive's programs for
                // the other systems, on the version before.
                return Ok(ended(!restart(version, true)?, Step::Latest));
            }
            Found::Available(manifest) => manifest,
        };
        let size = manifest
            .file_for(updater.target.unwrap_or_default())
            .map_or(0, |entry| entry.size);
        progress.downloading(manifest.version, updater.download(), size);
        let version = patient.install(&manifest)?;
        say(&format!(
            "installed {version} in place of {}",
            updater.running
        ));
        progress.restarting(version);
        Ok(ended(!restart(version, false)?, Step::Done))
    })();
    match went {
        Ok(step) => (progress.end(step), Ok(())),
        Err(error) => {
            let why = Trouble::of(&error.to_string());
            (progress.end(Step::Failed(why)), Err(error))
        }
    }
}

/// `itsanas update --check`: changes nothing.
fn look(updater: &Updater<'_>) -> Result<()> {
    match updater.check()? {
        Found::NoKey => println!("{}", ReleaseError::NoKeyPinned),
        Found::NotFromRelease(why) => println!("{why}"),
        Found::UpToDate(version) => println!("{version} is up to date"),
        Found::Available(manifest) => println!(
            "update available: {} (this is {}); {}",
            manifest.version,
            updater.running,
            super::how(super::of_an_image())
        ),
    }
    Ok(())
}

/// Restart every node of this machine that runs, on the program just
/// installed, and say for each what happened.
///
/// One program serves every instance, so every daemon must restart: asking
/// one service manager to restart one service left two of three laptop
/// daemons on the old version (hand test, 2026-10-22), and it said they
/// had restarted. Each daemon is now asked directly (`lifecycle.rs`), and
/// the line printed is what its store's lock showed.
/// `exe` is the program just installed; the services may run another file, put
/// there by `setup`, which is brought first.
fn restart_every_node(exe: &Path, version: Version, only_behind: bool, say: &dyn Fn(&str)) -> bool {
    use crate::setup::service::{bring_service_program, service_program, version_of};
    let theirs = service_program();
    let mut all_back = match bring_service_program(exe, &theirs, version, &version_of) {
        Ok(brought) => {
            if brought {
                say(&format!("{} is {version} too", theirs.display()));
            }
            true
        }
        Err(error) => {
            say(&format!(
                "the services run {}, which could not be brought to {version}: {error}",
                theirs.display()
            ));
            false
        }
    };
    for (name, home) in crate::config::node_homes(&crate::config::user_home()) {
        let _ = std::fs::remove_file(home.join(NOTICE_FILE));
        // `node_homes` names the default node "(unnamed)": its service has no
        // instance suffix.
        let instance = (name != "(unnamed)").then_some(name.as_str());
        let service = crate::setup::service::Platform::of_this_machine(&home, instance);
        if let Some(said) = service.refresh_windows_wrapper() {
            say(&format!("{name}: {said}"));
        }
        if let Some(said) = service.refresh_mac_app(exe) {
            say(&format!("{name}: {said}"));
        }
        if only_behind && !runs_behind(&home) {
            all_back &= !left_asleep(&home, &service) || woken(&home, &name, &service, say);
            continue;
        }
        let outcome = crate::lifecycle::restart_and_wait(&home);
        let since = itsanas_discover::now_unix();
        let to = version.to_string();
        let said = restart_line(&name, &home, &to, outcome, &service, &mut || {
            crate::lifecycle::wait_for_comeback(&home)
        });
        let old = if outcome == crate::lifecycle::Restarted::Yes {
            came_back_on(&home, version, since, crate::lifecycle::COMEBACK)
        } else {
            None
        };
        if let Some(old) = old {
            say(&format!(
                "{name}: started again on {old}, not {version}: its service runs another \
                 program than {}; `itsanas setup` puts this one there",
                exe.display()
            ));
            all_back = false;
            continue;
        }
        say(&said);
        all_back &= match outcome {
            crate::lifecycle::Restarted::WasNotRunning => true,
            crate::lifecycle::Restarted::No => false,
            _ => itsanas_store::Store::is_locked(Node::store_path(&home)),
        };
    }
    all_back
}

/// Whether the daemon of `home` holds its store on an older version than this
/// program: an update ended between putting the program in place and
/// restarting everybody left it so.
fn runs_behind(home: &Path) -> bool {
    itsanas_store::Store::is_locked(Node::store_path(home))
        && daemon_version(home).is_some_and(|version| version < Version::running())
}

/// Whether the node of `home` is stopped since a daemon older than this
/// program, with its service still there and its person signed in: an update
/// stopped it and nothing started it again.
fn left_asleep(home: &Path, service: &dyn ServiceControl) -> bool {
    let now = itsanas_discover::now_unix();
    !itsanas_store::Store::is_locked(Node::store_path(home))
        && daemon_version(home).is_some_and(|version| version < Version::running())
        && crate::brief_status(home, false, now).starts_with("stopped")
        && service.installed()
}

/// Start the service of a node [`left_asleep`]; whether it came back.
fn woken(home: &Path, name: &str, service: &dyn ServiceControl, say: &dyn Fn(&str)) -> bool {
    let back = service.start().is_ok() && crate::lifecycle::wait_for_comeback(home);
    say(&if back {
        format!("{name}: started again on {}", Version::running())
    } else {
        format!(
            "{name}: its service did not start it: look at {}",
            service.log_hint()
        )
    });
    back
}

/// The version of the daemon that wrote the last snapshot of `home`.
fn daemon_version(home: &Path) -> Option<Version> {
    let text = std::fs::read_to_string(home.join(crate::node::SNAPSHOT)).ok()?;
    let mut words = text.lines().next()?.split_whitespace();
    words.find(|word| *word == "version")?;
    Version::parse(words.next()?).ok()
}

/// The version older than `version` that the daemon of `home`, back since
/// `since`, says it is in the status it writes; `None` when it is `version`,
/// or has written nothing within `limit`.
pub(crate) fn came_back_on(
    home: &Path,
    version: Version,
    since: u64,
    limit: Duration,
) -> Option<Version> {
    let written = || {
        let text = std::fs::read_to_string(home.join(crate::node::SNAPSHOT)).ok()?;
        let at = text.split_whitespace().nth(1)?.parse::<u64>().ok()?;
        Some((at, daemon_version(home)?))
    };
    let mut on = None;
    crate::setup::wait_until(limit, || {
        on = written().filter(|(at, on)| *at >= since || *on >= version);
        on.is_some()
    });
    on.map(|(_, on)| on).filter(|on| *on < version)
}

/// What `update` says of one node after asking it to restart, and the one
/// thing it does about it: a daemon that stopped and that nothing started
/// again has its service started here.
///
/// Hand test, 2026-10-22: of three daemons on the laptop, `test` stopped
/// for the update and stayed down. Its Windows wrapper had treated exit 75
/// as a failure and waited its failure pause, which doubles at every
/// failure and was never reset, so a daemon whose wrapper had been through
/// a few failures (a start racing a daemon still holding the store, after
/// that node was stopped by hand and started again) waited longer than the
/// minute `restart_and_wait` watches. The wrapper now restarts on 75 at
/// once; a wrapper written by an older `setup` is rewritten by the update
/// (`refresh_windows_wrapper`) but runs only from the next logon, so this is
/// still needed, as it is for any service manager that gave up. `came_back` waits for the store to be held again.
pub(crate) fn restart_line(
    label: &str,
    home: &Path,
    version: &str,
    outcome: crate::lifecycle::Restarted,
    service: &dyn ServiceControl,
    came_back: &mut dyn FnMut() -> bool,
) -> String {
    use crate::lifecycle::Restarted;
    let signin = format!("`itsanas --home {} signin`", home.display());
    match outcome {
        Restarted::Yes => format!("{label}: restarted on {version}"),
        Restarted::WasNotRunning => {
            format!("{label}: not running; it starts on {version} next time")
        }
        Restarted::StoppedOnly if !service.installed() => format!(
            "{label}: stopped, and nothing started it again (no background service is \
             installed for it): start it with {signin}"
        ),
        Restarted::StoppedOnly => match service.start() {
            Ok(()) if came_back() => format!(
                "{label}: restarted on {version} (it stopped and its service did not start \
                 it again, so `itsanas update` started the service)"
            ),
            Ok(()) => format!(
                "{label}: stopped; `itsanas update` started its service, but the node has \
                 not come back within a minute: look at {}, or start it with {signin}",
                service.log_hint()
            ),
            Err(error) => format!(
                "{label}: stopped, and its service could not be started ({error}): start it \
                 with {signin}"
            ),
        },
        Restarted::No => format!(
            "{label}: still running the old version (it did not answer the restart \
             request in two minutes; an older daemon does not know it): log out and \
             back in, or restart the machine"
        ),
    }
}
