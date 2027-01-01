//! What another machine of the account wished here, done by the daemon beside
//! its rounds ([`crate::tending`]), and how this machine stands, said when it
//! changes: a paused machine makes no round to say it in, and answers those
//! that dial it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use itsanas_node::places::tending::Stands;

use super::{Ask, carry_out};
use crate::control::Control;
use crate::node::Node;

/// How often the wishes and the control file are looked at.
const EVERY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Tended {
    looked: Option<Instant>,
    said: Option<Stands>,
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
            if self.said != Some(stands) && node.say_stands(stands, None).is_ok() {
                self.said = Some(stands);
            }
        }
        if !matches!(node.wish_here(now), Ok(Some(_))) {
            return false;
        }
        self.said = None;
        match carry_out(node, &Ask::new("tend.save.wish", &[]), one_change) {
            Ok((_, changed)) => changed,
            Err(why) => {
                eprintln!(
                    "itsanas: what another machine asked was not done: {}",
                    why.message()
                );
                false
            }
        }
    }
}
