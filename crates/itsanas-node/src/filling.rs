//! Rented room, all of it in use: what the account has not stored there yet is
//! filled with bytes that look like its chunks
//! ([`itsanas_crypto::filler::Filler`]), and those go as real ones come.
//!
//! After each change the host signs what it holds, this side looks at some of
//! it and signs too ([`itsanas_crypto::held`]). That word goes to the
//! coordinators, which test the host by themselves. A host that lost what it
//! was given, or will not sign, is left (`gave_up`).
//!
//! Which of the filler the host has is in a note on that same word, sealed for
//! the account: any of its machines goes on where another stopped.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use itsanas_coord::protocol::{Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::filler::{Filler, Shape, Window};
use itsanas_crypto::held::{Agreed, Held, Proof, SaidHeld};
use itsanas_crypto::{DeviceId, UserId};
use itsanas_net::protocol::{MAX_HAVE_BATCH, MAX_PIECES_ASKED};
use itsanas_net::service::NOT_YOURS_TO_EVICT;
use itsanas_net::{NetError, Offer, PeerClient, PushReport, Refusal};
use itsanas_store::Stated;
use serde::{Deserialize, Serialize};

use crate::Result;
use crate::error::NodeError;
use crate::market;
use crate::node::Node;

/// What a day weighs on which the host was reached and did not sign what it
/// holds, or show it; and one on which the line broke first, which may be
/// nobody's fault.
const FAILED: u8 = 3;
const BROKE: u8 = 1;

/// How long a host may go on saying that it cannot tell who asks: no
/// coordinator answers it for a day or two, and one that says so for ever is
/// paid for room it may not have.
const UNKNOWN_FOR: u64 = 5 * DAY;

/// With that much in a row, it is left. Only days it was reached on count: a
/// machine that is away is judged by the coordinators.
const LEFT_AT: u8 = 9;

const DAY: u64 = 86_400;

/// How often what it holds is looked at when nothing changes.
const LOOKS_EVERY: u64 = DAY;

/// How long after the ledger was read a lease it did not have is over.
const KNOWN_FOR: u64 = 2 * 3_600;

/// How long a host has to hear of a lease: it reads the ledger every hour.
const HEARD_WITHIN: u64 = 2 * 3_600;

/// How long a host that reads what it had is waited for.
const READS_FOR: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 20 });

/// Places looked at before signing, and once a day.
const LOOKED_AT: usize = 8;
const LOOKED_AT_DAILY: usize = 32;

/// Chunks let go of in one round.
const MOST_AT_ONCE: usize = 1 << 16;

/// Chunks of the account measured for the filler to be as long as they are.
const MEASURED: usize = 4_096;

/// What this machine knows of the room rented on another.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    agreed: Option<Agreed>,
    /// Whether a coordinator has it.
    told: bool,
    /// What was sent there since.
    sent: u64,
    /// How much filler it was being asked to let go of, while both have not
    /// signed what is left: a session cut in between asks the same again.
    lets_go: u64,
    /// What the days it failed on weigh, and the last of them.
    failed: (u8, u64),
    /// When it last passed the look of the day.
    looked: u64,
    /// When it was last found to hold what it was looked at for.
    seen: u64,
    /// Since when it says that it cannot tell who asks; 0 when it does not.
    unknown: u64,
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

    /// The host said at `now` why it takes nothing for the moment, which is
    /// `why` once it has said so for days.
    fn waits(&mut self, now: u64, why: &str) {
        if self.unknown == 0 {
            self.unknown = now;
        }
        if now.saturating_sub(self.unknown) >= UNKNOWN_FOR {
            self.fail(FAILED, now, why);
        }
    }

    /// The host failed at `now`, by `weight`: once a day.
    fn fail(&mut self, weight: u8, now: u64, why: &str) {
        let day = now / DAY;
        if self.failed.0 == 0 || day > self.failed.1 {
            self.failed = (self.failed.0.saturating_add(weight), day);
            println!("rented room: {why}");
        }
    }
}

/// Whether `host` no longer has what it was given, or will not say so.
pub(crate) fn gave_up(home: &Path, host: DeviceId) -> bool {
    Kept::read(home, host).is_some_and(|kept| kept.failed.0 >= LEFT_AT)
}

/// What this account's looks at the room it rents on a machine came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Looked {
    /// What both signed that the machine holds.
    pub held: u64,
    /// When places of it drawn at random were last there, all of them.
    pub passed: Option<u64>,
    /// Whether it failed since.
    pub failed: bool,
}

/// What is known of the room rented on `host`; `None` before anything was
/// sent there.
#[must_use]
pub fn looked(home: &Path, host: DeviceId) -> Option<Looked> {
    let kept = Kept::read(home, host)?;
    Some(Looked {
        held: kept.agreed.map_or(0, |agreed| agreed.held().bytes),
        passed: Some(kept.seen).filter(|at| *at > 0),
        failed: kept.failed.0 > 0,
    })
}

/// What of `room` is left free for the account's own chunks to arrive in.
fn slack(room: u64) -> u64 {
    (room / 64).max(64 << 20).min(room / 8)
}

/// The room rented on `host`, and the number its filler begins at: another for
/// each lease, that what is left of one is never taken for the next's. `None`
/// when that is not known.
fn rented(node: &Node, host: DeviceId, now: u64) -> Option<(u64, u64)> {
    // Read long ago, it does not say which leases went on since.
    let fresh = market::leases_known(&node.home)
        .is_some_and(|known| now.saturating_sub(known) <= KNOWN_FOR);
    let me = node.store.owner();
    let leases = market::leases(&node.home);
    let mut here = leases
        .iter()
        .filter(|lease| lease.buyer == me && lease.device == host)
        .filter(|lease| lease.runs(now) || (!fresh && lease.from <= now))
        .peekable();
    let first = here.peek().map(|lease| lease.id);
    let room = here.map(|lease| lease.bytes).sum();
    let begins = first.map_or(0, |id| u32::from_le_bytes([id[0], id[1], id[2], id[3]]));
    (fresh || room > 0).then_some((room, u64::from(begins) << 32))
}

/// Whether every lease of room on `host` began less than [`HEARD_WITHIN`] ago.
fn is_news(node: &Node, host: DeviceId, now: u64) -> bool {
    let me = node.store.owner();
    market::leases(&node.home)
        .iter()
        .filter(|lease| lease.buyer == me && lease.device == host && lease.runs(now))
        .all(|lease| now < lease.from.saturating_add(HEARD_WITHIN))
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
    /// Whether no room is rented there any more.
    over: bool,
    now: u64,
}

/// Before anything is sent to the machine `client` speaks to: learn what it
/// holds, if room is rented there and this machine does not know. Asked later,
/// it would tell the host which chunks came before the filler. `false` when
/// nothing is to be sent yet: the lease is new, and the host has not heard of
/// it.
///
/// # Errors
///
/// If the connection fails, or the home cannot be written.
pub fn begin(node: &Node, client: &mut PeerClient, now: u64) -> Result<bool> {
    let host = client.peer_device();
    let begins = match rented(node, host, now) {
        Some((room, begins)) if room > 0 && !path(&node.home, host).exists() => begins,
        _ => return Ok(true),
    };
    let mut kept = Kept::default();
    let mut session = Session {
        node,
        client,
        filler: node.user.filler(&host),
        window: Window::from(begins),
        over: false,
        now,
    };
    match session.ask(&mut kept) {
        Ok(Some(stated)) if kept.agreed.is_none() => kept.sent = holds(&stated, &kept),
        Ok(Some(_)) => {}
        // It is asked again after the push, and that counts.
        Ok(None) => return Ok(true),
        Err(NetError::Refused(_)) => return Ok(!is_news(node, host, now)),
        Err(error) => return Err(error.into()),
    }
    kept.write(&node.home, host)?;
    Ok(true)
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
    let Some((room, begins)) = rented(node, host, now) else {
        return Ok(After::Nothing);
    };
    let kept = Kept::read(&node.home, host);
    if room == 0 && kept.is_none() {
        return Ok(After::Nothing);
    }
    let known = kept.is_some();
    let mut kept = kept.unwrap_or_default();
    kept.sent = kept.sent.saturating_add(push.bytes_sent);
    let filler = node.user.filler(&host);
    let window = kept.agreed.as_ref().and_then(|it| filler.read(&it.note));
    let window = match window {
        Some(window) => window,
        None => Window {
            shape: shape(node)?,
            ..Window::from(begins)
        },
    };
    let mut session = Session {
        node,
        client,
        filler,
        window,
        over: room == 0,
        now,
    };
    // Not from what is not known: another machine of the account may have.
    let fills: &dyn Fn() -> bool = if known { fills } else { &|| false };
    let after = match session.run(&mut kept, room, push, fills) {
        Ok(after) => after,
        // Rented while this session was under way.
        Err(NodeError::Net(NetError::Refused(_))) if !known && is_news(node, host, now) => {
            return Ok(After::Nothing);
        }
        // It could not have this machine's claim confirmed lately, as when no
        // coordinator answers it: they ask it for proofs themselves.
        Err(NodeError::Net(NetError::Refused(why))) if room > 0 && why == NOT_YOURS_TO_EVICT => {
            kept.waits(
                now,
                "the machine says for days that it cannot tell who asks",
            );
            After::Nothing
        }
        Err(NodeError::Net(NetError::Refused(why))) if room > 0 => {
            let why = format!("the machine does not sign what it holds ({why})");
            kept.fail(FAILED, now, &why);
            After::Nothing
        }
        // The lease is over, and so is what was said of it. What filled the
        // room is known here alone: that goes last, if it takes days.
        Err(NodeError::Net(NetError::Refused(_))) => {
            session.window = window;
            match session.let_go(u64::MAX) {
                Ok(_) | Err(NetError::Refused(_)) => {}
                Err(error) => return Err(error.into()),
            }
            let left = session.note()?;
            if let Some(agreed) = &mut kept.agreed {
                agreed.note = left;
            }
            kept.lets_go = 0;
            After::Nothing
        }
        Err(error) => {
            // This machine's own disk or home failing says nothing of the host.
            if matches!(&error, NodeError::Net(error) if !matches!(error, NetError::Store(_))) {
                kept.fail(BROKE, now, "the machine was lost before it signed");
            }
            kept.write(&node.home, host)?;
            return Err(error);
        }
    };
    if room == 0 && kept.lets_go == 0 && is_closed(kept.agreed.as_ref()) {
        let _ = std::fs::remove_file(path(&node.home, host));
    } else {
        kept.write(&node.home, host)?;
    }
    Ok(after)
}

/// Whether what both signed says that nothing is there but the account's own.
fn is_closed(agreed: Option<&Agreed>) -> bool {
    agreed.is_none_or(|agreed| agreed.note.is_empty())
}

/// How long the account's chunks are. Their ids say nothing of that, so the
/// first of them are as good as any.
fn shape(node: &Node) -> Result<Shape> {
    let (some, _) = node.store.live_chunks_page(None, MEASURED)?;
    let mut lengths = Vec::with_capacity(some.len());
    for chunk in &some {
        lengths.extend(node.store.blobs().size_of(chunk)?);
    }
    Ok(Shape::of(lengths))
}

impl Session<'_> {
    fn run(
        &mut self,
        kept: &mut Kept,
        room: u64,
        push: &PushReport,
        fills: &dyn Fn() -> bool,
    ) -> Result<After> {
        let full = room - slack(room);
        let refused = |why| push.refusals.of(why) > 0;
        let pressed = refused(Refusal::AccountFull) || refused(Refusal::PledgeFull);
        let mut after = After::Nothing;
        let mut stopped = None;
        // Before the host is asked anything: it would tell what came before
        // from what comes after.
        if push.refused == 0 && !push.more && kept.lets_go == 0 && fills() {
            let holds = kept.agreed.as_ref().map_or(0, |it| it.held().bytes);
            let holds = holds.saturating_add(kept.sent);
            if holds + slack(room) / 4 < full {
                let before = self.window.bytes;
                (after, stopped) = self.fill(full - holds, fills)?;
                let grew = self.window.bytes - before;
                kept.sent += grew;
                // The day's share, if it is worth one.
                if grew + push.bytes_sent >= room / 64 {
                    stopped = stopped.filter(|why| *why != Refusal::DailyShare);
                }
            }
        }
        let Some(mut stated) = self.ask(kept)? else {
            kept.fail(FAILED, self.now, "the machine still reads what it had");
            return Ok(if fills() { After::More } else { After::Nothing });
        };
        let over = holds(&stated, kept).saturating_sub(full);
        let mut frees = kept.lets_go;
        if pressed {
            frees = frees.max(room / 16);
        }
        if pressed || over > slack(room) / 2 {
            frees = frees.max(over);
        }
        if frees > 0 {
            // Known before the host is told, or a session cut before both sign
            // would find it short of what it let go of as asked.
            kept.lets_go = frees;
            kept.write(&self.node.home, self.client.peer_device())?;
            if !self.let_go(frees)? {
                kept.lets_go = 0;
            } else if pressed {
                after = After::MadeRoom;
            }
            let Some(again) = self.ask(kept)? else {
                return Ok(After::More);
            };
            stated = again;
        }
        let short = holds(&stated, kept) + slack(room) / 4 < full;
        let good = self.sign(kept, &stated)?;
        if stopped == Some(Refusal::Busy) && short {
            kept.waits(self.now, "the machine says for days that it is overloaded");
        } else if let Some(why) = stopped.filter(|_| short) {
            let why = format!("the machine takes no more ({why:?})");
            kept.fail(FAILED, self.now, &why);
        } else if good {
            kept.failed = (0, 0);
            kept.unknown = 0;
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
    fn ask(&mut self, kept: &mut Kept) -> itsanas_net::Result<Option<Stated>> {
        let until = Instant::now() + READS_FOR;
        loop {
            let Some(stated) = self.client.held(self.me())? else {
                return Err(NetError::Refused("it runs an older ITSaNAS".to_owned()));
            };
            if !stated.reading {
                self.adopt(kept, stated.agreed.as_ref());
                return Ok(Some(stated));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
        }
    }

    /// Go on from what the host `shows` it agreed with another machine of the
    /// account, if that is later than what is kept here.
    fn adopt(&mut self, kept: &mut Kept, shows: Option<&Agreed>) {
        let mine = kept.agreed.as_ref().map(Agreed::held);
        let Some(agreed) = shows.filter(|agreed| {
            self.is_ours(&agreed.said)
                && agreed.verify().is_ok()
                && mine.is_none_or(|mine| agreed.held().follows(mine))
        }) else {
            return;
        };
        if agreed.note.is_empty() {
            // Another machine closed the lease before this one: only what was
            // sent since is there.
            let known = kept.agreed.as_ref();
            if let Some(known) = known.and_then(|it| self.filler.read(&it.note)) {
                self.window.from = known.to;
                self.window.bytes = self.window.bytes.saturating_sub(known.bytes);
            }
            kept.agreed = Some(agreed.clone());
            (kept.told, kept.lets_go) = (false, 0);
            return;
        }
        let Some(window) = self.filler.read(&agreed.note) else {
            return;
        };
        // With what this session sent past it.
        let sent = Window {
            from: window.to,
            to: self.window.to.max(window.to),
            ..window
        };
        let more: u64 = if self.window.shape == window.shape {
            self.filler.held(sent).map(|blank| blank.bytes).sum()
        } else {
            0
        };
        self.window = Window {
            to: if more > 0 { sent.to } else { window.to },
            bytes: window.bytes + more,
            ..window
        };
        kept.agreed = Some(agreed.clone());
        (kept.told, kept.lets_go) = (false, 0);
        // Another machine of the account looked at it since, and signed: what
        // failed here was between these two.
        kept.failed = (0, 0);
    }

    /// Which filler is there, for the account's other machines; nothing once
    /// the lease is over and none is, which the host may read.
    fn note(&self) -> itsanas_net::Result<Vec<u8>> {
        if self.over && self.window.bytes == 0 {
            return Ok(Vec::new());
        }
        let note = self.filler.note(self.window);
        note.map_err(|error| NetError::Refused(format!("no note: {error}")))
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

    /// Send filler until the host has `bytes` more, while `fills`. What is left
    /// to do, and why it stopped if the host refused.
    fn fill(
        &mut self,
        bytes: u64,
        fills: &dyn Fn() -> bool,
    ) -> itsanas_net::Result<(After, Option<Refusal>)> {
        let me = self.me();
        let mut left = bytes;
        // A session cut before both signed left some there.
        while left > 0 && fills() {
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
                left = left.saturating_sub(blank.bytes);
            }
            if there.len() < next.len() {
                break;
            }
        }
        let (filler, window) = (&self.filler, &mut self.window);
        let mut to_send = filler.next(*window);
        let mut to_hear = filler.next(*window);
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
        let more = refused.is_none() && !in_time;
        Ok((if more { After::More } else { After::Nothing }, refused))
    }

    /// Look at some of what the host says it holds, and sign it. Whether it
    /// passed the look of the day.
    fn sign(&mut self, kept: &mut Kept, stated: &Stated) -> itsanas_net::Result<bool> {
        let looks = self.now >= kept.looked.saturating_add(LOOKS_EVERY);
        let held = match (&stated.said, &stated.agreed) {
            (Some(said), _) if self.is_ours(said) => said.held,
            // Nothing to sign: it is what both did.
            (None, Some(agreed)) if kept.agreed.as_ref() == Some(agreed) => *agreed.held(),
            (None, None) if kept.agreed.is_none() && kept.sent == 0 => return Ok(false),
            _ => {
                kept.fail(FAILED, self.now, "the machine does not say what it holds");
                return Ok(false);
            }
        };
        // The same again, when all that changed is that the lease is over.
        let closes = self.over && self.window.bytes == 0 && !is_closed(kept.agreed.as_ref());
        let again = kept.agreed.as_ref().filter(|_| closes);
        let said = stated.said.or_else(|| again.map(|agreed| agreed.said));
        if said.is_none() && !looks {
            return Ok(false);
        }
        let places = if looks { LOOKED_AT_DAILY } else { LOOKED_AT };
        if !self.has_it(&held, places)? {
            kept.fail(
                FAILED,
                self.now,
                "the machine does not have all it was given",
            );
            return Ok(false);
        }
        kept.seen = self.now;
        if let Some(said) = said {
            let agreed = said.agree(&self.node.user, self.note()?);
            if !self.client.agree(&agreed)? {
                // Another machine was first, or more came meanwhile.
                kept.fail(FAILED, self.now, "the machine did not take the signature");
                return Ok(false);
            }
            kept.agreed = Some(agreed);
            (kept.told, kept.sent, kept.lets_go) = (false, 0, 0);
        }
        if looks {
            kept.looked = self.now;
        }
        Ok(looks)
    }

    /// Whether the host shows `places` drawn at random in `held`, and what is
    /// there is the account's: a machine can prove what it made up itself.
    fn has_it(&mut self, held: &Held, places: usize) -> itsanas_net::Result<bool> {
        if held.bytes < self.window.bytes / 16 * 15 {
            return Ok(false);
        }
        let mut drawn = vec![0; 8 * places];
        getrandom::fill(&mut drawn)
            .map_err(|error| NetError::Refused(format!("no entropy: {error}")))?;
        let offsets = drawn.as_chunks::<8>().0.iter();
        let offsets: Vec<_> = offsets
            .filter_map(|word| u64::from_le_bytes(*word).checked_rem(held.bytes))
            .collect();
        let mut wrong = 0;
        for offsets in offsets.chunks(MAX_PIECES_ASKED) {
            for proof in self.client.shown(held, offsets.to_vec())? {
                let mine = match &proof {
                    Some(proof) => self.is_mine(proof)?,
                    None => false,
                };
                wrong += usize::from(!mine);
            }
        }
        Ok(wrong <= places.div_ceil(16))
    }

    /// Whether `proof` is of a chunk of this account, as it was sealed. One
    /// this machine does not have is asked for whole: nobody but the account
    /// seals one that opens under its own name, and what this machine knows of
    /// the name says nothing of the bytes.
    fn is_mine(&mut self, proof: &Proof) -> itsanas_net::Result<bool> {
        let address = proof.address;
        if let Some(index) = self.filler.number(&address) {
            let blank = self.filler.blank(index, &self.window.shape);
            return Ok(proof.is_of(&self.filler.make(&blank)));
        }
        let user = &self.node.user;
        let is_whole = |sealed: &[u8]| {
            let opens = user.open_chunk(&address, sealed);
            opens.is_ok_and(|plain| user.chunk_id(&plain) == address)
        };
        // One this machine's own disk spoilt is no measure of the host's.
        if let Ok(Some(sealed)) = self.node.store.blobs().get(&address)
            && (proof.is_of(&sealed) || is_whole(&sealed))
        {
            return Ok(proof.is_of(&sealed));
        }
        let Some(sealed) = self.client.chunk(self.me(), address)? else {
            return Ok(false);
        };
        Ok(is_whole(&sealed) && proof.is_of(&sealed))
    }
}

/// How much the host holds, by what it says and what both signed.
fn holds(stated: &Stated, kept: &Kept) -> u64 {
    match (&stated.said, &kept.agreed) {
        (Some(said), _) => said.held.bytes,
        (None, Some(agreed)) => agreed.held().bytes,
        (None, None) => 0,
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
        // Its machines let go of what filled the room once it is over, and
        // say when that is done: one away for a month finds it still counted.
        if ends.is_none_or(|ends| now >= ends.saturating_add(LETS_GO_WITHIN)) {
            if is_closed(agreed.as_ref()) || node.vault.held_bytes_for(owner)? == 0 {
                node.vault.forget_held(owner)?;
            }
            continue;
        }
        let Some(agreed) = agreed else { continue };
        // It may be asked of what they signed later, if only the buyer said so.
        let Response::Look { epoch, offsets } = client.ask(&Request::Held(Box::new(agreed)))?
        else {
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
