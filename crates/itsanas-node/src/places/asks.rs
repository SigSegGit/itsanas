//! Asking a machine of the account where it is, now.
//!
//! An ask is a row of its own: signed by the machine that asks, sealed with
//! the same key as the positions under another purpose, and exchanged in the
//! same list, after the positions. A machine of an older version does not
//! open it, skips it as it skips any row it cannot open, and still exchanges
//! positions.
//!
//! # Who may ask, and who answers
//!
//! A live machine of the account, about another live one: never a stranger,
//! never a withdrawn machine. The asked machine answers only if a person
//! turned on `answer_locate` on it, and its position is not off; nothing
//! received turns that on. Its answer is a new row, read past [`SPACING`]
//! once, which closes the ask wherever it arrives.
//!
//! # No trail
//!
//! One ask per asked machine, the newest replacing the others. It goes
//! [`ASK_LIFE`] after it was made, or as soon as the asked machine's row is
//! newer than the one the asker knew. An ask dated more than [`SKEW`] ahead
//! of the reader's clock is refused: kept, it would never expire, and as the
//! newest it would shut out every honest ask for that machine.
//!
//! [`SPACING`]: super::SPACING

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::PoisonError;

use itsanas_crypto::{DeviceId, SealContext, Signature, open_random, seal_random, verify};
use serde::{Deserialize, Serialize};

use super::{Known, WRITING};
use crate::config::Locate;
use crate::error::{NodeError, Result};
use crate::node::Node;

/// In a node's home, the asks this machine holds.
pub const ASKS_FILE: &str = "place-asks";

/// How long an ask holds, in seconds, after it was made.
pub const ASK_LIFE: u64 = 24 * 60 * 60;

/// How far ahead of the reader's clock an ask may be dated, in seconds: two
/// machines' clocks differ by that much, not by days.
pub const SKEW: u64 = 5 * 60;

const DOMAIN: &str = "itsanas v1 machine place ask";
const PURPOSE: &str = "machine-place-ask";

/// "Where are you, now?", from one machine of the account to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Ask {
    pub(super) asker: DeviceId,
    pub(super) asked: DeviceId,
    /// The `seq` of the asked machine's row the asker knew; 0 for none. A
    /// row above it is the answer.
    pub(super) after_seq: u64,
    /// When it was asked, by the asker's clock.
    pub(super) made_unix: u64,
}

impl Ask {
    /// Whether it still holds at `now`, given the rows known: dated no more
    /// than [`SKEW`] ahead, not expired counting from its own date, and not
    /// answered.
    fn holds(&self, now: u64, known: &Known) -> bool {
        self.made_unix <= now.saturating_add(SKEW)
            && self.made_unix.saturating_add(ASK_LIFE) > now
            && known
                .get(&self.asked)
                .is_none_or(|(row, _)| row.seq <= self.after_seq)
    }
}

#[derive(Serialize, Deserialize)]
struct SignedAsk {
    ask: Ask,
    signature: Signature,
}

/// The file: the asks held, and the last one this machine answered.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    rows: Vec<Vec<u8>>,
    served: Option<Ask>,
}

/// The asks held, as sealed, by asked machine.
type Asks = BTreeMap<DeviceId, (Ask, Vec<u8>)>;

/// An ask that holds: which machine was asked, by which, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    /// The machine asked where it is.
    pub asked: DeviceId,
    /// The machine that asked.
    pub asker: DeviceId,
    /// When, by the asker's clock.
    pub made_unix: u64,
}

impl Node {
    /// Choose, on this machine, whether it answers when another of the
    /// account asks where it is. Nothing received changes it.
    ///
    /// # Errors
    ///
    /// If the configuration cannot be written.
    pub fn choose_answer_locate(&mut self, on: bool) -> Result<()> {
        self.config.answer_locate = on;
        self.save_config()
    }

    /// Ask `asked`, a live machine of this account, where it is now. It hears
    /// it at its next round that meets this ask, and answers then if it
    /// allows it. `Ok(false)` for this machine itself or a machine that is
    /// not a live one of the account.
    ///
    /// # Errors
    ///
    /// If the files or the roster cannot be read or written.
    pub fn place_ask(&self, asked: &DeviceId, now: u64) -> Result<bool> {
        let me = self.store.device_id();
        if *asked == me || !self.store.is_member(asked)? {
            return Ok(false);
        }
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_places()?;
        let ask = Ask {
            asker: me,
            asked: *asked,
            after_seq: known.get(asked).map_or(0, |(row, _)| row.seq),
            made_unix: now,
        };
        let (mut asks, served) = self.known_asks(now, &known)?;
        asks.insert(*asked, (ask, self.seal_ask(ask)?));
        self.keep_asks(&asks, served)?;
        Ok(true)
    }

    /// The asks that hold at `now`, as far as this machine knows.
    ///
    /// # Errors
    ///
    /// If the files or the roster cannot be read.
    pub fn place_asks(&self, now: u64) -> Result<Vec<Pending>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_places()?;
        Ok(self
            .known_asks(now, &known)?
            .0
            .into_values()
            .map(|(ask, _)| Pending {
                asked: ask.asked,
                asker: ask.asker,
                made_unix: ask.made_unix,
            })
            .collect())
    }

    /// Whether this machine was asked where it is and answers now: a person
    /// turned the answer on here, its position is not off, and an ask for it
    /// holds that it has not answered yet.
    #[must_use]
    pub fn place_asked(&self, now: u64) -> bool {
        self.unanswered(now).ok().flatten().is_some()
    }

    /// The ask for this machine it answers now, if any.
    pub(super) fn unanswered(&self, now: u64) -> Result<Option<Ask>> {
        if !self.config.answer_locate || self.config.locate == Locate::Off {
            return Ok(None);
        }
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_places()?;
        let (asks, served) = self.known_asks(now, &known)?;
        Ok(asks
            .get(&self.store.device_id())
            .map(|(ask, _)| *ask)
            .filter(|ask| Some(*ask) != served))
    }

    /// The ask answered by the row this machine just wrote: kept as served,
    /// so that it is answered once.
    pub(super) fn ask_served(&self, ask: Ask, now: u64) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_places()?;
        let (asks, _) = self.known_asks(now, &known)?;
        self.keep_asks(&asks, Some(ask))
    }

    /// Answer an ask with a position a person wrote: the same point, in a
    /// newer row, which closes the ask. A position the system reads is
    /// answered by [`Node::place_read`].
    pub(super) fn answer_typed(&self, now: u64) -> Result<()> {
        let Some(ask) = self.unanswered(now)? else {
            return Ok(());
        };
        let me = self.store.device_id();
        let typed = self
            .places()?
            .iter()
            .any(|(device, place)| *device == me && place.typed);
        if typed {
            self.say_place(true, |before| before)?;
            self.ask_served(ask, now)?;
        }
        Ok(())
    }

    /// The asks to give a machine of the account, at most `room`.
    pub(super) fn ask_rows(&self, room: usize, now: u64) -> Result<Vec<Vec<u8>>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_places()?;
        Ok(self
            .known_asks(now, &known)?
            .0
            .into_values()
            .map(|(_, sealed)| sealed)
            .take(room)
            .collect())
    }

    /// Take in the asks among `rows`. One that does not open as an ask, is
    /// not signed by its asker, comes from or names a machine that is not a
    /// live one of the account, no longer holds, or is older than the one
    /// held for the same machine, changes nothing.
    pub(super) fn take_asks(&self, rows: &[Vec<u8>], now: u64) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_places()?;
        let (mut asks, served) = self.known_asks(now, &known)?;
        let mut changed = false;
        for sealed in rows {
            let Some(ask) = self.open_ask(sealed) else {
                continue;
            };
            let newer = asks
                .get(&ask.asked)
                .is_none_or(|(had, _)| had.made_unix < ask.made_unix);
            if newer && ask.holds(now, &known) && self.may_ask(&ask)? {
                asks.insert(ask.asked, (ask, sealed.clone()));
                changed = true;
            }
        }
        if changed {
            self.keep_asks(&asks, served)?;
        }
        Ok(())
    }

    /// Whether `ask` is between two live machines of the account.
    fn may_ask(&self, ask: &Ask) -> Result<bool> {
        Ok(ask.asker != ask.asked && self.places_of(&ask.asker)? && self.places_of(&ask.asked)?)
    }

    fn asks_file(&self) -> PathBuf {
        self.home.join(ASKS_FILE)
    }

    /// The asks that hold, and the last one answered here.
    fn known_asks(&self, now: u64, known: &Known) -> Result<(Asks, Option<Ask>)> {
        let path = self.asks_file();
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(source) => return Err(NodeError::Io { path, source }),
        };
        // A file that does not read holds no ask: the asker's is still held
        // by the asker.
        let kept: Kept = postcard::from_bytes(&bytes).unwrap_or_default();
        let mut asks = Asks::new();
        for sealed in kept.rows {
            if let Some(ask) = self.open_ask(&sealed)
                && ask.holds(now, known)
                && self.may_ask(&ask)?
            {
                asks.insert(ask.asked, (ask, sealed));
            }
        }
        Ok((asks, kept.served))
    }

    fn keep_asks(&self, asks: &Asks, served: Option<Ask>) -> Result<()> {
        let kept = Kept {
            rows: asks.values().map(|(_, sealed)| sealed.clone()).collect(),
            served,
        };
        let bytes = postcard::to_stdvec(&kept).unwrap_or_default();
        let path = self.asks_file();
        let aside = path.with_extension("new");
        std::fs::File::create(&aside)
            .and_then(|mut file| {
                std::io::Write::write_all(&mut file, &bytes)?;
                file.sync_all()
            })
            .and_then(|()| std::fs::rename(&aside, &path))
            .map_err(|source| NodeError::Io { path, source })
    }

    fn ask_context(&self) -> SealContext<'static> {
        SealContext {
            purpose: PURPOSE,
            owner: self.store.owner(),
            address: &[],
        }
    }

    pub(super) fn seal_ask(&self, ask: Ask) -> Result<Vec<u8>> {
        let signature = self
            .device
            .sign(DOMAIN, &postcard::to_stdvec(&ask).unwrap_or_default());
        let signed = postcard::to_stdvec(&SignedAsk { ask, signature }).unwrap_or_default();
        Ok(seal_random(
            &self.user.places_key(),
            &self.ask_context(),
            &signed,
        )?)
    }

    /// The ask in `sealed`, if the account's key opens it as one and its
    /// asker signed it.
    fn open_ask(&self, sealed: &[u8]) -> Option<Ask> {
        let bytes = open_random(&self.user.places_key(), &self.ask_context(), sealed).ok()?;
        let SignedAsk { ask, signature } = postcard::from_bytes(&bytes).ok()?;
        let message = postcard::to_stdvec(&ask).ok()?;
        verify(ask.asker.as_bytes(), DOMAIN, &message, signature).ok()?;
        Some(ask)
    }
}
