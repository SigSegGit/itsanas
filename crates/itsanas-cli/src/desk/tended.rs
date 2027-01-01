//! What another machine of the account wished here, done by the daemon beside
//! its rounds ([`crate::tending`]), and how this machine stands, said when it
//! changes: a paused machine makes no round to say it in, and answers those
//! that dial it.

use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use itsanas_node::places::tending::Stands;

use crate::control::Control;
use crate::node::Node;

/// How often the wishes and the control file are looked at.
const EVERY: Duration = Duration::from_secs(2);
/// How often how it stands is said again if what the others hold is not it: a
/// home put back from a copy hears its own older word from them.
const AGAIN: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Tended {
    looked: Option<Instant>,
    said: Option<(Stands, Instant)>,
}

impl Tended {
    /// Whether the run must start again on what was wished.
    pub(super) fn look(&mut self, node: &Node, one_change: &Mutex<()>) -> bool {
        if self.looked.is_some_and(|at| at.elapsed() < EVERY) {
            return false;
        }
        self.looked = Some(Instant::now());
        let now = itsanas_discover::now_unix();
        if let Ok(control) = Control::read(&node.home) {
            let stands = crate::tending::stands(&node.config, &control, now);
            let current = self
                .said
                .is_some_and(|(said, at)| said == stands && at.elapsed() < AGAIN);
            if !current && node.say_stands(stands, None).is_ok() {
                self.said = Some((stands, Instant::now()));
            }
        }
        if !matches!(node.wish_here(now), Ok(Some(_))) {
            return false;
        }
        // A change asked on this machine goes first; this one waits its turn
        // without holding up the questions.
        let _one = match one_change.try_lock() {
            Ok(one) => one,
            Err(TryLockError::Poisoned(one)) => one.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        self.said = None;
        crate::tending::obey(node, now).unwrap_or_else(|why| {
            eprintln!("itsanas: what another machine asked was not done: {why}");
            false
        })
    }
}
