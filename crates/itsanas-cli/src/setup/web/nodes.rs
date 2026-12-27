//! Where the page's account calls (devices, machines to sync with, removing an
//! account) get the node.
//!
//! A phone's app holds the node open in its process, so the page asks it for
//! that one. A computer's background service holds the store instead, and only
//! one process may: the page then stops the service for the length of the call,
//! opens the node with the passphrase the service keeps (or one typed in a
//! native window), and gives it back. Either way the page never sees a key.

use std::{
    path::PathBuf,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use itsanas_node::Node;

use super::{MakePrompt, MakeService};
use crate::{
    failure::Failure,
    setup::{sign, wait_until},
};

/// The slot a node is held in, shared with `account::logout_into`.
pub type Slot = Mutex<Option<std::sync::Arc<Node>>>;

/// Run `body` on the node once nothing else holds it, waiting up to
/// `patience` ([`crate::account::lock_alone`]): a round that holds it is
/// waited for, not taken for a closed account.
pub(super) fn alone<T>(
    slot: &Slot,
    patience: Duration,
    body: impl FnOnce(&mut Node) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let mut held = crate::account::lock_alone(slot, patience, || {})?;
    match held.as_mut().and_then(std::sync::Arc::get_mut) {
        Some(node) => body(node),
        None => Err(Failure::Closed),
    }
}

/// Open the node, run `body` on it alone, and give it back. `turn` is held
/// throughout: a second call that found the node open would lose it when the
/// first gave it back, and be told no account is open.
pub(super) fn with<T>(
    nodes: &dyn Nodes,
    turn: &Mutex<()>,
    body: impl FnOnce(&mut Node) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
    nodes.open()?;
    // A change to the node needs it alone. The service's next look starts the
    // loop again, on the new values.
    crate::host_run::stop_current();
    let outcome = alone(nodes.slot(), crate::account::ALONE_PATIENCE, body);
    nodes.release();
    outcome
}

/// The node behind the page.
pub trait Nodes: Send + Sync {
    /// The slot the node is taken from.
    fn slot(&self) -> &Slot;
    /// Make sure the node is in the slot: a shell that holds it open has
    /// nothing to do; a computer opens it.
    fn open(&self) -> Result<(), Failure>;
    /// Have the process that holds the node answer `what` itself, if there is
    /// one: the node then stays where it is, and its round goes on.
    fn ask(&self, _what: &crate::desk::Ask) -> Option<crate::failure::Answer> {
        None
    }
    /// The call is over and the node stays: a computer closes it and lets the
    /// service run again.
    fn release(&self) {}
    /// The node is leaving for good: the service must not be started again.
    fn keep_stopped(&self) {}
}

/// A shell that keeps its node open in a slot of its own.
#[derive(Debug)]
pub struct Held(pub &'static Slot);

impl Nodes for Held {
    fn slot(&self) -> &Slot {
        self.0
    }

    fn open(&self) -> Result<(), Failure> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_some() {
            Ok(())
        } else {
            Err(Failure::Closed)
        }
    }

    /// A look is answered beside the hosting loop and the round, as a daemon's
    /// desk does: only a change waits to have the node alone.
    fn ask(&self, what: &crate::desk::Ask) -> Option<crate::failure::Answer> {
        if what.changes() {
            return None;
        }
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let node = held.clone();
        drop(held);
        Some(node.map_or(Err(Failure::Closed), |node| what.look(&node)))
    }
}

/// A computer: the node is opened for the length of a call.
pub(super) struct Opened {
    home: PathBuf,
    service: MakeService,
    prompt: MakePrompt,
    slot: Slot,
    /// The service was running when the node was opened, so it is started
    /// again when the call is over.
    restart: AtomicBool,
}

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened")
            .field("home", &self.home)
            .finish_non_exhaustive()
    }
}

impl Opened {
    pub(super) fn new(home: PathBuf, service: MakeService, prompt: MakePrompt) -> Self {
        Self {
            home,
            service,
            prompt,
            slot: Mutex::new(None),
            restart: AtomicBool::new(false),
        }
    }
}

impl Nodes for Opened {
    fn slot(&self) -> &Slot {
        &self.slot
    }

    fn ask(&self, what: &crate::desk::Ask) -> Option<crate::failure::Answer> {
        crate::desk::ask(&self.home, what)
    }

    fn open(&self) -> Result<(), Failure> {
        let mut held = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_some() {
            return Ok(());
        }
        if !Node::exists(&self.home) {
            return Err(Failure::Usage(format!(
                "there is no account at {} yet",
                self.home.display()
            )));
        }
        // One that starts reads its data first: ended, it would begin again.
        if let Some(starting) = crate::desk::must_wait(&self.home) {
            return Err(starting);
        }
        let service = (self.service)();
        let store = Node::store_path(&self.home);
        if itsanas_store::Store::is_locked(&store) {
            service.stop()?;
            if !wait_until(Duration::from_secs(20), || {
                !itsanas_store::Store::is_locked(&store)
            }) && !crate::lifecycle::stop_and_wait(&self.home)
            {
                let _ = service.start();
                return Err(Failure::Usage(
                    "the background service still holds this account; nothing was changed. \
                     Try again in a moment."
                        .to_owned(),
                ));
            }
            self.restart.store(service.installed(), Ordering::SeqCst);
        }
        let sealed = || {
            crate::setup::unlock::is_on(&self.home)
                .then(|| {
                    crate::setup::unlock::opened_at_start(
                        &self.home,
                        &crate::setup::unlock::SignIn,
                        crate::setup::unlock::platform_gate,
                    )
                    .ok()
                })
                .flatten()
        };
        let purpose = sign::account_purpose(&self.home, "to look at this account");
        let typed = || -> Result<_, Failure> { Ok((self.prompt)()?.passphrase(&purpose)?) };
        let kept = service.stored_passphrase().or_else(sealed);
        let passphrase = match kept.map_or_else(typed, Ok) {
            Ok(passphrase) => passphrase,
            // Its window closed: nothing was changed, and the service runs again.
            Err(refused) => {
                drop(held);
                self.release();
                return Err(refused);
            }
        };
        match Node::open(&self.home, &passphrase) {
            Ok(node) => {
                *held = Some(std::sync::Arc::new(node));
                Ok(())
            }
            Err(error) => {
                drop(held);
                self.release();
                Err(error.into())
            }
        }
    }

    fn release(&self) {
        *self.slot.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if self.restart.swap(false, Ordering::SeqCst) {
            let _ = (self.service)().start();
        }
    }

    fn keep_stopped(&self) {
        self.restart.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn held() -> (tempfile::TempDir, Slot) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        (dir, Mutex::new(Some(Arc::new(node))))
    }

    /// A change asked while a round holds the node waits for it, and then
    /// runs. Sabotage: `alone` tries once and answers `Failure::Closed`.
    #[test]
    fn red_team_a_change_waits_for_the_round_that_holds_the_node() {
        let (_dir, slot) = held();
        let round = slot.lock().unwrap().clone().expect("node");
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(round);
        });
        let outcome = alone(&slot, Duration::from_secs(10), |_| Ok(7));
        ends.join().unwrap();
        assert_eq!(
            outcome.ok(),
            Some(7),
            "the change did not wait for the round"
        );
    }

    /// On a phone a look is answered while a round holds the node, and a change
    /// is not taken for one. Sabotage: `Held` without an `ask` of its own.
    #[test]
    fn red_team_a_phone_answers_a_look_while_a_round_holds_the_node() {
        use crate::desk::Ask;
        let (_dir, slot) = held();
        let slot: &'static Slot = Box::leak(Box::new(slot));
        let _round = slot.lock().unwrap().clone();
        let page = Held(slot);
        for look in [
            "places",
            "holdings",
            "duplicates",
            "proof",
            "copies",
            "peers",
            "trash",
            "rules",
            "trash.asks",
        ] {
            let answer = page.ask(&Ask::new(look, &[]));
            assert!(matches!(answer, Some(Ok(_))), "{look} waits for the round");
        }
        // Refused, this account being younger than that, and at once.
        let long_ago = page.ask(&Ask::new("rewind", &[("at", "1")]));
        assert!(matches!(long_ago, Some(Err(Failure::Usage(_)))));
        for change in [
            "rewind.go",
            "proof.go",
            "keep",
            "withdraw",
            "places.save",
            "trash.purge",
        ] {
            assert!(
                page.ask(&Ask::new(change, &[])).is_none(),
                "{change} was done beside the round"
            );
        }
        *slot.lock().unwrap() = None;
        assert!(matches!(
            page.ask(&Ask::new("places", &[])),
            Some(Err(Failure::Closed))
        ));
    }

    /// Two calls at once on a computer with no daemon, as the trash section
    /// makes them: the first closing the node does not close it on the second.
    /// Sabotage: `with_node` without its turn.
    #[test]
    fn red_team_two_calls_at_once_each_have_the_node() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("me");
        drop(Node::create(&home, "a passphrase", "camille").expect("node"));
        let turn = Mutex::new(());
        let nodes = Lingering::new(Opened::new(
            home,
            Box::new(|| Box::new(Kept)),
            Box::new(|| Err(crate::error::CliError::Usage("nobody to ask".to_owned()))),
        ));
        let call = || with(&nodes, &turn, |_| Ok(())).map_err(|why| why.message());
        std::thread::scope(|scope| {
            let first = scope.spawn(call);
            // Once the first has it open, and before it gives it back.
            while nodes.inner.slot().lock().unwrap().is_none() {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(call(), Ok(()), "the second lost the node to the first");
            assert_eq!(first.join().unwrap(), Ok(()));
        });
    }

    /// A computer's node at its worst moment: the first call does not go on
    /// before a second has come, and a call that found the node open goes on
    /// only once the other gave it back. With a turn neither ever happens.
    struct Lingering {
        inner: Opened,
        came: std::sync::atomic::AtomicUsize,
    }

    impl Lingering {
        fn new(inner: Opened) -> Self {
            Self {
                inner,
                came: std::sync::atomic::AtomicUsize::new(0),
            }
        }
    }

    impl Nodes for Lingering {
        fn slot(&self) -> &Slot {
            self.inner.slot()
        }
        fn open(&self) -> Result<(), Failure> {
            let is_open = || self.slot().lock().unwrap().is_some();
            let found = is_open();
            self.came.fetch_add(1, Ordering::SeqCst);
            self.inner.open()?;
            if found {
                wait_until(Duration::from_secs(20), || !is_open());
            } else {
                wait_until(Duration::from_secs(2), || {
                    self.came.load(Ordering::SeqCst) > 1
                });
            }
            Ok(())
        }
        fn release(&self) {
            self.inner.release();
        }
    }

    /// A service that is not installed and keeps the passphrase.
    struct Kept;

    impl crate::setup::ServiceControl for Kept {
        fn passphrase_file(&self) -> PathBuf {
            PathBuf::new()
        }
        fn stored_passphrase(&self) -> Option<crate::setup::Secret> {
            Some(crate::setup::Secret::new("a passphrase".to_owned()))
        }
        fn installed(&self) -> bool {
            false
        }
        fn install(&self, _: bool) -> crate::error::Result<String> {
            Ok(String::new())
        }
        fn start(&self) -> crate::error::Result<()> {
            Ok(())
        }
        fn stop(&self) -> crate::error::Result<()> {
            Ok(())
        }
        fn set_autostart(&self, _: bool) -> crate::error::Result<()> {
            Ok(())
        }
        fn log_hint(&self) -> String {
            String::new()
        }
    }

    /// A round that keeps the node past the wait is named, not taken for a
    /// closed account. Sabotage: answer `Failure::Closed` after the wait.
    #[test]
    fn red_team_a_change_refused_for_a_running_round_says_so() {
        let (_dir, slot) = held();
        let _round = slot.lock().unwrap().clone();
        match alone(&slot, Duration::from_millis(300), |_| Ok(())) {
            Err(Failure::Usage(text)) => assert_eq!(text, crate::account::STILL_SYNCING),
            other => panic!(
                "not refused for the round: {:?}",
                other.err().map(|f| f.message())
            ),
        }
    }
}
