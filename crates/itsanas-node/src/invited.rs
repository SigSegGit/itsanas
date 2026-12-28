//! Inviting somebody with room, in one link ([`text`]), on both sides: a
//! machine of the account that invites takes the secret and gives the room
//! once, a machine of the account invited shows it until it is taken.
//!
//! What was promised and what is still to be shown are files of each account
//! ([`itsanas_store::promises`]). What a machine answered last is this
//! process's own note.

pub mod text;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use itsanas_crypto::UserId;
use itsanas_net::Response;
use itsanas_store::promises::{self, Promise, ToShow, Use};
use itsanas_store::rooms::{self, Given, MAX_GIVEN, Rooms};

use crate::config::Config;
use crate::coordinator;
use crate::node::Node;

pub use text::{Invitation, Promised, Unread};

/// Wrong secrets one account may show here before the next are not looked at.
const TRIES: u32 = 10;
/// How long those count.
const TRIES_FOR: Duration = Duration::from_secs(10 * 60);
/// Most accounts whose tries are counted at once.
const TRIED: usize = 1024;
/// How long past its end a secret is still shown: clocks differ.
const LATE: u64 = 24 * 60 * 60;

/// Why a secret this account shows is not taken yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waits {
    /// A machine of the inviter runs an older version.
    Older,
    /// It was refused: used, taken back, or that machine has not heard of the
    /// invitation yet. Which one is not said.
    Refused,
}

/// What outlives a session, for one home of this process.
#[derive(Debug, Default)]
struct Live {
    tries: BTreeMap<UserId, (Instant, u32)>,
    /// Somebody has the room since this was last asked.
    joined: Vec<String>,
    waits: BTreeMap<UserId, Waits>,
}

fn live<T>(home: &Path, change: impl FnOnce(&mut Live) -> T) -> T {
    static LIVE: Mutex<BTreeMap<PathBuf, Live>> = Mutex::new(BTreeMap::new());
    let mut all = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
    change(all.entry(home.to_owned()).or_default())
}

impl Live {
    fn may_try(&mut self, account: UserId, now: Instant) -> bool {
        self.tries
            .retain(|_, (since, _)| now.duration_since(*since) < TRIES_FOR);
        let known = self.tries.get(&account);
        known.map_or(self.tries.len() < TRIED, |(_, tries)| *tries < TRIES)
    }

    fn was_wrong(&mut self, account: UserId, now: Instant) {
        self.tries.entry(account).or_insert((now, 0)).1 += 1;
    }
}

/// The names of those who took a room by an invitation here since this was
/// last asked: what the account gives is to be read again.
#[must_use]
pub fn joined(node: &Node) -> Vec<String> {
    live(&node.home, |live| std::mem::take(&mut live.joined))
}

/// Why the secret for `inviter` waits, as its machines last answered.
#[must_use]
pub fn waits(home: &Path, inviter: UserId) -> Option<Waits> {
    live(home, |live| live.waits.get(&inviter).copied())
}

/// Whether the coordinator of `invitation` gives the inviter's name to the
/// account it says: `false` when the name is nobody's or another's.
///
/// # Errors
///
/// If that coordinator cannot be reached, or is another machine.
pub fn inviter_is_known(invitation: &Invitation) -> crate::Result<bool> {
    let owner = coordinator::name_owner_at(
        &invitation.coordinator,
        Some(invitation.device),
        &invitation.name,
    )?;
    Ok(owner == Some(invitation.inviter))
}

/// Whether `config` uses the coordinator of `invitation`, or another of the
/// same network.
#[must_use]
pub fn same_coordinator(config: &Config, invitation: &Invitation) -> bool {
    coordinator::answers_for(config, &invitation.coordinator, invitation.device)
}

/// `invitation`, its coordinator reached where this machine knows it to be. A
/// link that names a coordinator known here beside another address would have
/// this machine call whoever wrote it, and keep that address.
#[must_use]
pub fn placed(config: Option<&Config>, mut invitation: Invitation) -> Invitation {
    if let Some(known) = coordinator::known_address(config, invitation.device) {
        invitation.coordinator = known;
    }
    invitation
}

/// What a secret shown here is.
enum Found {
    /// Nobody has it yet.
    Waiting(Box<Promise>),
    /// The account that shows it has it.
    Theirs,
    Refused,
}

impl Node {
    fn found(&self, code: [u8; 32], account: UserId, now: u64) -> crate::Result<Found> {
        let all = promises::read(&self.store, &self.vault)?;
        let Some(promise) = all.into_iter().find(|promise| promise.code == code) else {
            return Ok(Found::Refused);
        };
        if promise.joined().is_some_and(|used| used.account == account) {
            return Ok(Found::Theirs);
        }
        if promise.waits(now) {
            return Ok(Found::Waiting(Box::new(promise)));
        }
        Ok(Found::Refused)
    }

    /// `account`, confirmed, shows `secret` and says it goes by `name`: it has
    /// the room promised from now on when nobody had it before. Every refusal
    /// is the same answer.
    pub(crate) fn take_invited(
        &self,
        account: UserId,
        secret: &[u8; 32],
        name: &str,
    ) -> crate::Result<Response> {
        /// One secret is spent at a time: two accounts may show it at once.
        static SPENDING: Mutex<()> = Mutex::new(());
        let no = Response::Stored { accepted: false };
        let at = Instant::now();
        if !live(&self.home, |live| live.may_try(account, at)) {
            return Ok(no);
        }
        let now = itsanas_store::now_unix();
        let code = promises::code_of(secret);
        match self.found(code, account, now)? {
            Found::Waiting(_) => {}
            Found::Theirs => return Ok(Response::Stored { accepted: true }),
            Found::Refused => {
                live(&self.home, |live| live.was_wrong(account, at));
                return Ok(no);
            }
        }
        // Its word, unless the coordinator says the same.
        let known = coordinator::validate_username(name).is_ok()
            && coordinator::find_member(self, name).is_ok_and(|(owner, _)| owner == account);
        let name = if known {
            name.to_owned()
        } else {
            account.short()
        };
        let _spending = SPENDING.lock().unwrap_or_else(PoisonError::into_inner);
        let Found::Waiting(promise) = self.found(code, account, now)? else {
            return Ok(no);
        };
        let rooms = Rooms::read(&self.store, &self.vault)?;
        let before = rooms.given.iter().find(|given| given.to == account);
        if !before.is_some_and(Given::stands) && rooms.giving().count() >= MAX_GIVEN {
            return Ok(no);
        }
        // Room by name that is over would hide what is promised.
        if let Some(over) = before.filter(|given| given.until.is_some_and(|until| until <= now)) {
            let over = Given {
                bytes: 0,
                ..over.clone()
            };
            rooms::give(&self.store, &self.vault, &over)?;
        }
        let used = Use {
            at: now,
            account,
            name: name.clone(),
        };
        promises::spend(&self.store, &promise, &used)?;
        live(&self.home, |live| live.joined.push(name));
        Ok(Response::Stored { accepted: true })
    }

    /// Show the machine at the other end of `client`, of `inviter` as its
    /// claim proved, the secrets that account gave this one. Whether one was
    /// taken now; it is forgotten then, and so is one too old to be.
    ///
    /// # Errors
    ///
    /// If the account's files cannot be read or written.
    pub(crate) fn show_invited(
        &self,
        client: &mut itsanas_net::PeerClient,
        inviter: UserId,
        now: u64,
    ) -> crate::Result<bool> {
        let mut taken = false;
        for shown in promises::to_show(&self.store, &self.vault)? {
            if shown.until.saturating_add(LATE) <= now {
                promises::forget(&self.store, &self.vault, &shown)?;
                continue;
            }
            if shown.inviter != inviter {
                continue;
            }
            let waits = match client.show_invitation(shown.secret, &self.config.username) {
                Ok(Some(true)) => {
                    promises::forget(&self.store, &self.vault, &shown)?;
                    taken = true;
                    None
                }
                Ok(None) => Some(Waits::Older),
                Ok(Some(false)) | Err(_) => Some(Waits::Refused),
            };
            live(&self.home, |live| match waits {
                Some(waits) => {
                    live.waits.insert(inviter, waits);
                }
                None => {
                    live.waits.remove(&inviter);
                }
            });
        }
        Ok(taken)
    }

    /// The secrets this account still shows.
    ///
    /// # Errors
    ///
    /// If the account's files cannot be read.
    pub fn invitations_waiting(&self) -> crate::Result<Vec<ToShow>> {
        Ok(promises::to_show(&self.store, &self.vault)?)
    }
}
