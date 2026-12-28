//! Stopping, pausing and restarting the daemon: the process-wide flags, the
//! signal handler that raises them, and the checks a round makes before it
//! goes on (a vault that came or went, a pause asked for).

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use super::pledge::vault_present;
use crate::{
    control,
    error::{CliError, Result},
    node::Node,
};

/// Raises the shutdown flag however the scope is left, panic included.
///
/// See the comment at the `thread::scope` in [`run`]: without it a panic in the
/// sync loop leaves the listener thread waiting on a flag nobody set, and the
/// process hangs instead of dying.
pub(super) struct StopEverythingOnDrop<'a>(pub(super) &'a AtomicBool);

impl Drop for StopEverythingOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Set by the interrupt handler.
///
/// A process-wide `static` rather than something threaded through, because the
/// signal handler is process-wide: it is installed once, outlives any particular
/// call, and cannot borrow a local.
pub(super) static SHUTDOWN: AtomicBool = AtomicBool::new(false);

/// Set with [`SHUTDOWN`] when a run stops because the vault's disk went, not
/// because somebody asked: `itsanas daemon` then waits for the disk and runs
/// again, instead of exiting.
pub(super) static PAUSED_FOR_VAULT: AtomicBool = AtomicBool::new(false);

/// Somebody asked this process to end: no pause and no changed setting, before
/// it or after it, starts another run.
static STOP_ASKED: AtomicBool = AtomicBool::new(false);

/// End the process once this run has.
pub(super) fn stop(shutdown: &AtomicBool) {
    STOP_ASKED.store(true, Ordering::SeqCst);
    shutdown.store(true, Ordering::SeqCst);
}

/// Whether somebody asked this process to end.
pub(super) fn stop_was_asked() -> bool {
    STOP_ASKED.load(Ordering::SeqCst)
}

/// Whether the run that just returned stopped for the vault's disk; clears
/// the stop so the next run starts. A Ctrl-C during the pause still wins.
pub(crate) fn resume_after_vault_pause() -> bool {
    if PAUSED_FOR_VAULT.swap(false, Ordering::SeqCst) && !STOP_ASKED.load(Ordering::SeqCst) {
        SHUTDOWN.store(false, Ordering::SeqCst);
        return true;
    }
    false
}

/// End this run between two transfers and start the next one on the
/// configuration as its file now is, in the same process and with the keys it
/// already has: what a disk that went does.
pub(super) fn reload(shutdown: &AtomicBool) {
    eprintln!("itsanas: a setting changed; starting again on it");
    PAUSED_FOR_VAULT.store(true, Ordering::SeqCst);
    shutdown.store(true, Ordering::SeqCst);
}

/// Set by the daily update look when it installed a new program: the daemon
/// then exits with a failure code so its service starts the new one.
/// Set when this run stopped because `itsanas update` asked for a restart
/// (`lifecycle.rs`): `main` then exits with the code that restarts it.
pub(super) static RESTART_ASKED: AtomicBool = AtomicBool::new(false);

/// Whether the run that just ended was asked to restart.
pub(crate) fn restart_asked() -> bool {
    RESTART_ASKED.load(Ordering::SeqCst)
}

/// Have this program end with the code that starts it again.
pub(crate) fn ask_restart() {
    RESTART_ASKED.store(true, Ordering::SeqCst);
}

/// Whether this process is stopping: what cuts short a wait of its own.
pub(crate) fn stopping() -> bool {
    SHUTDOWN.load(Ordering::Relaxed)
}

/// Sleep `length`, a second at a time; `false` once stopping.
pub(crate) fn pause(length: Duration, shutdown: &AtomicBool) -> bool {
    let until = Instant::now() + length;
    while Instant::now() < until {
        if shutdown.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_secs(1).min(until - Instant::now()));
    }
    !shutdown.load(Ordering::Relaxed)
}

/// Whether this run stops for its vault's disk. It dropped under a running
/// daemon: stop rather than run a round that writes hosted data to the local
/// mount point; `itsanas daemon` then waits for the disk and starts again by
/// itself. Away, the disk coming back is the news: this run stops, and
/// `itsanas daemon` opens the node again on its real vault. Looked at every
/// couple of seconds and before a round: a disk plugged back in hosts again
/// in seconds, not in an hour.
pub(super) fn stops_for_vault(node: &Node, shutdown: &AtomicBool) -> bool {
    let present = vault_present(&node.vault_dir());
    if node.away == present {
        if present {
            eprintln!(
                "itsanas: the vault's disk is back at {}; hosting again",
                node.vault_dir().display()
            );
        } else {
            eprintln!(
                "itsanas: the vault at {} lost its marker (was the disk unplugged?); pausing",
                node.vault_dir().display()
            );
        }
        PAUSED_FOR_VAULT.store(true, Ordering::SeqCst);
        shutdown.store(true, Ordering::SeqCst);
        return true;
    }
    false
}

/// Stop dialling: the process is ending, or somebody paused syncing during
/// this round. Read before each machine, so a pause gives the bandwidth back
/// once the session under way ends rather than when the whole round does.
pub(super) fn halted(node: &Node, shutdown: &AtomicBool) -> bool {
    shutdown.load(Ordering::Relaxed) || control::paused_on_disk(&node.home)
}

/// Whether a session under way ends now ([`itsanas_net::transport::Limits`]):
/// [`halted`], for a thread that outlives nobody's borrow. Nothing is lost by
/// it, every chunk is acknowledged on its own.
pub(super) fn halt(node: &Node) -> itsanas_net::transport::Halt {
    let (own, home) = (super::pledge::local(node), node.home.clone());
    std::sync::Arc::new(move || {
        own.stopping.load(Ordering::Relaxed) || control::paused_on_disk(&home)
    })
}

/// Keep `Local::stopping` as `shutdown` is, until `over`; [`stopped`] ends it.
pub(super) fn mirror(node: &Node, shutdown: &AtomicBool, over: &AtomicBool) {
    let stopping = &super::pledge::local(node).stopping;
    loop {
        super::failed_disk::stops(node, shutdown);
        // Looked at first: the loop may end between two looks, stop included.
        let last = over.load(Ordering::SeqCst);
        let stop = shutdown.load(Ordering::SeqCst);
        if stopping.swap(stop, Ordering::Relaxed) != stop {
            itsanas_coord::server::stopping(node.store.device_id(), stop);
        }
        if last {
            return;
        }
        std::thread::sleep(super::SHUTDOWN_POLL);
    }
}

/// Forget that this run was stopping, once its last thread has ended: one
/// that enrols still waits when the loop has returned.
pub(super) fn stopped(node: &Node) {
    super::pledge::local(node)
        .stopping
        .store(false, Ordering::Relaxed);
    itsanas_coord::server::stopping(node.store.device_id(), false);
}

pub(super) fn install_signal_handler() -> Result<()> {
    // Once per process: a run that resumes after its vault's disk came back
    // installs nothing new, and `ctrlc` refuses a second handler.
    static INSTALLED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if INSTALLED.get().is_some() {
        return Ok(());
    }
    ctrlc::set_handler(|| {
        stop(&SHUTDOWN);
        println!();
        println!("stopping — finishing the current round…");
    })
    .map_err(|error| CliError::Usage(format!("could not install a signal handler: {error}")))?;
    let _ = INSTALLED.set(());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::SHUTDOWN_POLL;
    use super::*;

    #[test]
    fn a_panic_anywhere_in_the_scope_raises_the_shutdown_flag() {
        // Without this the daemon hangs instead of dying: the scope joins the
        // listener thread, the listener waits on a flag the panic skipped, and
        // the process stays alive, serving, never syncing, and looking healthy
        // to systemd. A supervisor that cannot tell a working daemon from a
        // hung one is not supervising anything.
        let flag = AtomicBool::new(false);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _stop = StopEverythingOnDrop(&flag);
            panic!("the sync loop died");
        }));
        assert!(outcome.is_err(), "the panic did not reach the caller");
        assert!(
            flag.load(Ordering::Relaxed),
            "the daemon would have hung rather than exited"
        );
    }

    #[test]
    fn shutdown_is_noticed_quickly_enough_to_feel_immediate() {
        // A Ctrl-C that took a whole interval to be noticed would be
        // indistinguishable from a hang.
        assert!(SHUTDOWN_POLL <= Duration::from_millis(500));
    }
    /// A setting saved as the daemon is told to stop does not start it again:
    /// `signout` then waited for a daemon that went on with its keys.
    /// Sabotage: forget that a stop was asked.
    #[test]
    fn red_team_a_setting_saved_after_stop_asked_does_not_undo_it() {
        reload(&SHUTDOWN);
        assert!(
            resume_after_vault_pause(),
            "a saved setting ends the daemon"
        );
        stop(&SHUTDOWN);
        reload(&SHUTDOWN);
        assert!(!resume_after_vault_pause(), "the stop was undone");
        assert!(SHUTDOWN.load(Ordering::SeqCst));
        STOP_ASKED.store(false, Ordering::SeqCst);
        SHUTDOWN.store(false, Ordering::SeqCst);
    }
}
