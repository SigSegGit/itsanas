//! Rented room, all of it in use: what the account has not stored there yet is
//! filled with bytes that look like its chunks
//! ([`itsanas_crypto::filler::Filler`]), and those go as real ones come.
//!
//! After each change the host signs what it holds, this side looks at some of
//! it and signs too ([`itsanas_crypto::held`]). That word goes to the
//! coordinators, which test the host by themselves. A host that lost what it
//! was given, or will not sign, is left ([`gave_up`]).
//!
//! Which of the filler the host has is in a note on that same word, sealed for
//! the account: any of its machines goes on where another stopped.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use itsanas_coord::protocol::{Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::filler::{Filler, Window};
use itsanas_crypto::held::{Agreed, SaidHeld};
use itsanas_crypto::{DeviceId, UserId};
use itsanas_net::protocol::MAX_HAVE_BATCH;
use itsanas_net::{NetError, Offer, PeerClient, PushReport, Refusal};
use itsanas_store::Stated;
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::market;
use crate::node::Node;

/// How long a host may go without signing what it holds, while it answers.
const SIGNS_WITHIN: u64 = 3 * 86_400;

/// How many times it is found short of what it was given before it is left, and
/// how far apart.
const SHORT_BEFORE_LEFT: u8 = 3;
const SHORT_APART: u64 = 3_600;

/// How often what it holds is looked at when nothing changes.
const LOOKS_EVERY: u64 = 86_400;

/// How long a host that reads what it had is waited for.
const READS_FOR: Duration = Duration::from_secs(20);

/// Places looked at before signing.
const LOOKED_AT: usize = 8;

/// Chunks let go of in one round.
const MOST_AT_ONCE: usize = 1 << 16;

/// What this machine knows of the room rented on another.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    agreed: Option<Agreed>,
    /// Whether a coordinator has it.
    told: bool,
    /// Since when the host does not sign; zero while it does.
    silent_since: u64,
    /// How many times in a row it was short of what it was given, and when
    /// last.
    short: (u8, u64),
    /// When it was last found to hold it.
    looked: u64,
}

fn path(home: &Path, host: DeviceId) -> PathBuf {
    home.join(format!("filled-{}", host.to_hex()))
}

impl Kept {
    fn read(home: &Path, host: DeviceId) -> Option<Self> {
        let bytes = std::fs::read(path(home, host)).ok()?;
        postcard::from_bytes(&bytes).ok()
    }

    fn write(&self, home: &Path, host: DeviceId) -> Result<()> {
        crate::files::replace_quick(&path(home, host), postcard::to_stdvec(self)?)
    }
}

/// Whether `host` no longer has what it was given, or will not say so.
pub(crate) fn gave_up(home: &Path, host: DeviceId, now: u64) -> bool {
    Kept::read(home, host).is_some_and(|kept| {
        kept.short.0 >= SHORT_BEFORE_LEFT
            || (kept.silent_since > 0 && now >= kept.silent_since.saturating_add(SIGNS_WITHIN))
    })
}

/// What of `room` is left free for the account's own chunks to arrive in.
fn slack(room: u64) -> u64 {
    (room / 64).max(64 << 20).min(room / 8)
}

/// What a session still has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// Nothing before the next round.
    Nothing,
    /// There is room again for what was refused.
    MadeRoom,
    /// More is to be sent.
    More,
}

/// The two ends of one session, and which filler the host has.
struct Session<'a> {
    node: &'a Node,
    client: &'a mut PeerClient,
    filler: Filler,
    window: Window,
    now: u64,
}

/// Fill the room rented on the machine `client` speaks to, or make room there
/// for what `push` had refused; then have both sign what it holds. Sends while
/// `fills` says so, nothing when it never does.
///
/// # Errors
///
/// If the connection fails, or the home cannot be written.
pub fn keep_full(
    node: &Node,
    client: &mut PeerClient,
    push: &PushReport,
    fills: &dyn Fn() -> bool,
    now: u64,
) -> Result<After> {
    let host = client.peer_device();
    let me = node.store.owner();
    let room: u64 = market::leases(&node.home)
        .iter()
        .filter(|lease| lease.buyer == me && lease.device == host && lease.runs(now))
        .map(|lease| lease.bytes)
        .sum();
    let kept = Kept::read(&node.home, host);
    if room == 0 && kept.is_none() {
        return Ok(After::Nothing);
    }
    let mut kept = kept.unwrap_or_default();
    let filler = node.user.filler(&host);
    let window = kept.agreed.as_ref().and_then(|it| filler.read(&it.note));
    let mut session = Session {
        node,
        client,
        filler,
        window: window.unwrap_or_default(),
        now,
    };
    let after = match session.run(&mut kept, room, push, fills) {
        Ok(after) => after,
        Err(NetError::Refused(why)) if room > 0 => {
            if kept.silent_since == 0 {
                kept.silent_since = now;
                println!("rented room: the machine does not sign what it holds ({why})");
            }
            After::Nothing
        }
        // The lease is over, and so is what was said of it.
        Err(NetError::Refused(_)) => {
            session.window = window.unwrap_or_default();
            session.let_go(u64::MAX)?;
            session.window = Window::default();
            After::Nothing
        }
        Err(error) => return Err(error.into()),
    };
    if room == 0 && session.window.bytes == 0 {
        let _ = std::fs::remove_file(path(&node.home, host));
    } else {
        kept.write(&node.home, host)?;
    }
    Ok(after)
}

impl Session<'_> {
    fn run(
        &mut self,
        kept: &mut Kept,
        room: u64,
        push: &PushReport,
        fills: &dyn Fn() -> bool,
    ) -> itsanas_net::Result<After> {
        let Some(mut stated) = self.ask()? else {
            return Ok(After::More);
        };
        // The later of what the host shows and what is kept here: it may have
        // agreed with another machine since, and must not go back.
        if let Some(agreed) = stated.agreed.take()
            && self.is_ours(&agreed.said)
            && agreed.verify().is_ok()
            && kept
                .agreed
                .as_ref()
                .is_none_or(|mine| mine.held().at_unix < agreed.held().at_unix)
        {
            self.window = self.filler.read(&agreed.note).unwrap_or_default();
            kept.agreed = Some(agreed);
            kept.told = false;
        }
        let holds = match (&stated.said, &kept.agreed) {
            (Some(said), _) => said.held.bytes,
            (None, Some(agreed)) => agreed.held().bytes,
            (None, None) => 0,
        };
        let full = room - slack(room);
        let over = holds.saturating_sub(full);
        let refused = |why| push.refusals.of(why) > 0;
        let pressed = refused(Refusal::AccountFull) || refused(Refusal::PledgeFull);
        let idle = push.refused == 0 && push.chunks_accepted == 0 && !push.more;
        let mut after = After::Nothing;
        let mut changed = false;
        if pressed || over > slack(room) / 2 {
            changed = self.let_go(over.max(if pressed { room / 16 } else { 0 }))?;
            if changed && pressed {
                after = After::MadeRoom;
            }
        } else if idle && fills() && holds + slack(room) / 4 < full {
            let before = self.window;
            after = self.fill(full - holds, fills)?;
            changed = self.window != before;
        }
        if changed {
            let Some(again) = self.ask()? else {
                return Ok(After::More);
            };
            stated = again;
        }
        let look = self.now >= kept.looked.saturating_add(LOOKS_EVERY);
        if stated.said.is_some() || look {
            self.sign(kept, stated.said)?;
        }
        if after == After::MadeRoom {
            // It is worth offering again before the hour is over.
            let host = self.client.peer_device();
            self.node.store.note_peer_full(&host, 0)?;
        }
        Ok(after)
    }

    fn me(&self) -> UserId {
        self.node.store.owner()
    }

    fn is_ours(&self, said: &SaidHeld) -> bool {
        (said.held.owner, said.held.device) == (self.me(), self.client.peer_device())
            && said.verify().is_ok()
    }

    /// What the host holds; `None` while it still reads what it had.
    fn ask(&mut self) -> itsanas_net::Result<Option<Stated>> {
        let until = Instant::now() + READS_FOR;
        loop {
            let Some(stated) = self.client.held(self.me())? else {
                return Err(NetError::Refused("it runs an older ITSaNAS".to_owned()));
            };
            if !stated.reading {
                return Ok(Some(stated));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
        }
    }

    /// Let go of filler for `bytes` to be free, if the host takes note. It
    /// goes once both have signed what is left.
    fn let_go(&mut self, bytes: u64) -> itsanas_net::Result<bool> {
        let whole = self.window;
        let (gone, left) = self.filler.release(whole, bytes, MOST_AT_ONCE);
        let mut marked = 0;
        for batch in gone.chunks(MAX_HAVE_BATCH) {
            let batch: Vec<_> = batch
                .iter()
                .map(|blank| self.filler.address(blank.index))
                .collect();
            marked += match self.client.may_evict(self.me(), batch)? {
                Some(marked) => marked as usize,
                None => break,
            };
        }
        self.window = if marked == gone.len() {
            left
        } else {
            // The day's worth is spent: the first ones it is.
            self.filler.release(whole, bytes, marked).1
        };
        Ok(marked > 0)
    }

    /// Send filler until the host has `bytes` more, while `fills`.
    fn fill(&mut self, bytes: u64, fills: &dyn Fn() -> bool) -> itsanas_net::Result<After> {
        let me = self.me();
        let before = self.window;
        // A session cut before both signed left some there: `bytes` was
        // counted with them.
        loop {
            let next: Vec<_> = self.filler.next(self.window).take(MAX_HAVE_BATCH).collect();
            let asked = next.iter().map(|it| self.filler.address(it.index));
            let missing = self.client.missing_chunks(me, asked.collect())?;
            let there: Vec<_> = next
                .iter()
                .take_while(|it| !missing.contains(&self.filler.address(it.index)))
                .collect();
            for blank in &there {
                self.window.to = blank.index + 1;
                self.window.bytes += blank.bytes;
            }
            if there.len() < next.len() {
                break;
            }
        }
        let (filler, window) = (&self.filler, &mut self.window);
        let mut to_send = filler.next(*window);
        let mut to_hear = filler.next(*window);
        let mut left = bytes;
        let mut in_time = true;
        let mut refused = None;
        self.client.store_chunks(
            me,
            || {
                in_time = fills();
                if left == 0 || !in_time {
                    return Ok(None);
                }
                Ok(to_send.next().map(|blank| {
                    left = left.saturating_sub(blank.bytes);
                    (filler.address(blank.index), filler.make(&blank))
                }))
            },
            |_, _, offer| {
                if let Offer::Refused(why) = offer {
                    refused = refused.or(Some(why));
                }
                // Only what follows without a gap: the rest is found again.
                if refused.is_none()
                    && let Some(blank) = to_hear.next()
                {
                    window.to = blank.index + 1;
                    window.bytes += blank.bytes;
                }
                Ok(refused.is_none())
            },
        )?;
        match refused {
            Some(why) if self.window == before && why != Refusal::DailyShare => {
                Err(NetError::Refused(format!("it takes nothing: {why:?}")))
            }
            None if !in_time => Ok(After::More),
            _ => Ok(After::Nothing),
        }
    }

    /// Look at some of what the host says it holds, and sign it.
    fn sign(&mut self, kept: &mut Kept, said: Option<SaidHeld>) -> itsanas_net::Result<()> {
        if !self.has_it(said.as_ref())? {
            if self.now >= kept.short.1.saturating_add(SHORT_APART) {
                kept.short = (kept.short.0.saturating_add(1), self.now);
                println!("rented room: the machine does not have all it was given");
            }
            return Ok(());
        }
        if let Some(said) = said {
            let note = self.filler.note(self.window);
            let note = note.map_err(|error| NetError::Refused(format!("no note: {error}")))?;
            let agreed = said.agree(&self.node.user, note);
            if !self.client.agree(&agreed)? {
                // Another machine was first, or more came meanwhile.
                return Ok(());
            }
            kept.agreed = Some(agreed);
            kept.told = false;
        }
        kept.silent_since = 0;
        kept.short = (0, 0);
        kept.looked = self.now;
        Ok(())
    }

    /// Whether the host has the filler, and shows what it would have signed.
    fn has_it(&mut self, said: Option<&SaidHeld>) -> itsanas_net::Result<bool> {
        let mut drawn = [0; 8 * (LOOKED_AT + 4)];
        getrandom::fill(&mut drawn)
            .map_err(|error| NetError::Refused(format!("no entropy: {error}")))?;
        let mut drawn = drawn
            .chunks_exact(8)
            .filter_map(|word| word.try_into().ok().map(u64::from_le_bytes));
        if let Some(said) = said {
            let held = said.held;
            if !self.is_ours(said) || held.bytes < self.window.bytes / 16 * 15 {
                return Ok(false);
            }
            let places = drawn.by_ref().take(LOOKED_AT);
            let places = places
                .filter_map(|word| word.checked_rem(held.bytes))
                .collect();
            if !self.client.shows(&held, places)? {
                return Ok(false);
            }
        }
        let mut wrong = 0;
        for word in drawn.take(4) {
            // The first one held from a place drawn at random.
            let from = self.window.from;
            let Some(into) = word.checked_rem(self.window.to - from) else {
                continue;
            };
            let after = Window {
                from: from + into,
                ..self.window
            };
            let Some(blank) = self.filler.held(after).next() else {
                continue;
            };
            let (address, bytes) = (self.filler.address(blank.index), self.filler.make(&blank));
            let nonce =
                itsanas_crypto::message_digest("itsanas v1 filler looked at", &word.to_le_bytes());
            wrong += u32::from(!self.client.challenge(self.me(), address, nonce, &bytes)?);
        }
        Ok(wrong < 2)
    }
}

/// On the hourly contact: tell the coordinator what the hosts of this account
/// signed, and show it what this machine holds for others.
///
/// # Errors
///
/// If it does not answer.
pub(crate) fn tell(node: &Node, client: &mut CoordClient, now: u64) -> Result<()> {
    let me = (node.store.owner(), node.store.device_id());
    let leases = market::leases(&node.home);
    let mut hosts: Vec<_> = leases
        .iter()
        .filter(|lease| lease.buyer == me.0 && lease.runs(now))
        .map(|lease| lease.device)
        .collect();
    hosts.sort_unstable();
    hosts.dedup();
    for host in hosts {
        if let Some(mut kept) = Kept::read(&node.home, host).filter(|kept| !kept.told)
            && let Some(agreed) = kept.agreed.clone()
        {
            client.ask(&Request::Held(Box::new(agreed)))?;
            kept.told = true;
            kept.write(&node.home, host)?;
        }
    }
    for (owner, agreed) in node.vault.owners_told()? {
        let ends = leases
            .iter()
            .filter(|lease| (lease.device, lease.buyer) == (me.1, owner))
            .map(|lease| lease.until)
            .max();
        // Its machines let go of what filled the room once it is over.
        if ends.is_none_or(|ends| now >= ends.saturating_add(LETS_GO_WITHIN)) {
            node.vault.forget_held(owner)?;
            continue;
        }
        let Some(agreed) = agreed else { continue };
        let epoch = agreed.held().epoch;
        let Response::Look(offsets) = client.ask(&Request::Held(Box::new(agreed)))? else {
            continue;
        };
        if offsets.is_empty() {
            continue;
        }
        let shown = node.vault.prove_held(owner, epoch, &offsets)?;
        let Some(proofs) = shown.into_iter().collect::<Option<Vec<_>>>() else {
            println!("rented room: this machine lost part of what it holds for others");
            continue;
        };
        client.ask(&Request::Proved { owner, proofs })?;
    }
    Ok(())
}

/// How long after a lease ended its buyer's machines may still let go of what
/// filled it.
const LETS_GO_WITHIN: u64 = 14 * 86_400;

#[cfg(test)]
mod tests;
