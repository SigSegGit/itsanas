//! Looking after a machine of the account from another one: the space it
//! offers, and a pause. For a NAS or a Pi, which has no screen.
//!
//! Two rows of their own in the list the positions travel in, so no port is
//! opened for it and it works from another house. A machine says how it
//! stands ([`Stands`]) and whether it lets the others change that; another
//! machine of the account writes a wish for it ([`Change`]), and the machine
//! answers in its own next row. A machine of an older version skips both.
//!
//! # Who may ask, and who obeys
//!
//! A live machine of the account, about another live one: never a stranger,
//! never a withdrawn machine. The asked machine obeys only if a person turned
//! `tended` on *there*; nothing received turns it on, and turned off it drops
//! every wish wherever its row arrives.
//!
//! # What a wish cannot do
//!
//! Delete, read, disconnect, change a folder or an address. What is held is
//! kept when less is offered. A pause has an end, [`LONGEST_PAUSE`] away at
//! most: a paused machine dials nobody, and one nobody can dial would never
//! hear that it should resume.
//!
//! # Once
//!
//! One wish per asked machine, the newest replacing the others, for
//! [`WISH_LIFE`]. The answer carries the wish's date: no wish up to that date
//! is obeyed again, whoever still holds it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use itsanas_crypto::DeviceId;
use serde::{Deserialize, Serialize};

use super::asks::SKEW;
use super::{Said, WRITING, read_or_empty};
use crate::config::Tended as Choice;
use crate::error::Result;
use crate::node::Node;

/// In a node's home, how each machine says it stands.
pub const TENDED_FILE: &str = "machine-tended";

/// In a node's home, the wishes this machine holds.
pub const WISHES_FILE: &str = "machine-wishes";

/// How long a wish holds, in seconds, after it was made.
pub const WISH_LIFE: u64 = 24 * 60 * 60;

/// The longest pause another machine may ask for, in seconds.
pub const LONGEST_PAUSE: u64 = 24 * 60 * 60;

/// How a machine stands, said by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stands {
    /// Whether it lets the account's other machines change what follows.
    pub allows: bool,
    /// What it offers to other accounts, in bytes.
    pub offer: u64,
    /// Until when syncing is paused there; `u64::MAX` until resumed.
    pub paused_until: Option<u64>,
}

/// What another machine wishes; what is `None` stays as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// Offer this many bytes.
    pub offer: Option<u64>,
    /// Pause for this many seconds; 0 resumes.
    pub pause: Option<u64>,
}

/// What became of a wish.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// Done.
    Done,
    /// Its disk can offer this much at most.
    Most(u64),
    /// What it keeps of the account's files needs this much offered.
    Least(u64),
    /// It could not be done.
    Failed,
}

/// The last wish a machine answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    /// The machine that wished.
    pub asker: DeviceId,
    /// When, by its clock.
    pub made_unix: u64,
    /// What became of it.
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Tended {
    pub(super) device: DeviceId,
    /// Higher is newer, per machine.
    pub(super) seq: u64,
    pub(super) stands: Stands,
    pub(super) answered: Option<Answered>,
}

impl Said for Tended {
    const DOMAIN: &'static str = "itsanas v1 machine tended";
    const PURPOSE: &'static str = "machine-tended";

    fn signer(&self) -> DeviceId {
        self.device
    }
}

/// A wish that holds: from one machine of the account, for another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    /// The machine that wishes.
    pub asker: DeviceId,
    /// The one it is for.
    pub asked: DeviceId,
    /// When, by the asker's clock.
    pub made_unix: u64,
    /// What it wishes.
    pub change: Change,
}

impl Wish {
    /// Whether it still holds at `now`: dated no more than [`SKEW`] ahead,
    /// not expired, for a machine that allows it and has not answered a wish
    /// of that date or later.
    fn holds(&self, now: u64, known: &Known) -> bool {
        self.made_unix <= now.saturating_add(SKEW)
            && self.made_unix.saturating_add(WISH_LIFE) > now
            && known.get(&self.asked).is_some_and(|(row, _)| {
                row.stands.allows
                    && row
                        .answered
                        .is_none_or(|last| last.made_unix < self.made_unix)
            })
    }
}

impl Said for Wish {
    const DOMAIN: &'static str = "itsanas v1 machine wish";
    const PURPOSE: &'static str = "machine-wish";

    fn signer(&self) -> DeviceId {
        self.asker
    }
}

type Known = BTreeMap<DeviceId, (Tended, Vec<u8>)>;
type Wishes = BTreeMap<DeviceId, (Wish, Vec<u8>)>;

impl Node {
    /// How each machine of the account that ever let the others look after it
    /// says it stands, and the last wish it answered.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read.
    pub fn machines_tended(&self) -> Result<BTreeMap<DeviceId, (Stands, Option<Answered>)>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .known_tended()?
            .into_iter()
            .map(|(device, (row, _))| (device, (row.stands, row.answered)))
            .collect())
    }

    /// Say how this machine stands, if that is news, with the wish just
    /// `answered` if there is one. A machine that never let the others look
    /// after it says nothing. Returns whether anything was said.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read or written.
    pub fn say_stands(&self, stands: Stands, answered: Option<Answered>) -> Result<bool> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = self.known_tended()?;
        let me = self.store.device_id();
        let had = known.get(&me).map(|(row, _)| *row);
        if had.is_none() && !stands.allows {
            return Ok(false);
        }
        let mut answered = answered.or_else(|| had.and_then(|row| row.answered));
        if !stands.allows && had.is_some_and(|row| row.stands.allows) {
            // What was wished until now is refused for good: let again
            // later, this machine does not find it waiting.
            answered = Some(Answered {
                asker: me,
                made_unix: answered
                    .map_or(0, |last| last.made_unix)
                    .max(itsanas_discover::now_unix()),
                outcome: Outcome::Failed,
            });
        }
        if had.is_some_and(|row| row.stands == stands && row.answered == answered) {
            return Ok(false);
        }
        let row = Tended {
            device: me,
            seq: had.map_or(0, |row| row.seq).saturating_add(1),
            stands,
            answered,
        };
        let sealed = self.seal_said(&row)?;
        known.insert(me, (row, sealed));
        Self::keep_rows(
            &self.tended_file(),
            known.values().map(|(_, sealed)| sealed),
        )?;
        Ok(true)
    }

    /// Wish `change` for `asked`, over what this machine already wishes for
    /// it and has no answer to. `Ok(false)` for this machine itself, one that
    /// is not a live one of the account, one that does not allow it, or one
    /// whose clock is further ahead than [`SKEW`].
    ///
    /// # Errors
    ///
    /// If the files or the roster cannot be read or written.
    pub fn wish(&self, asked: &DeviceId, change: Change, now: u64) -> Result<bool> {
        let me = self.store.device_id();
        if *asked == me || !self.store.is_member(asked)? {
            return Ok(false);
        }
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_tended()?;
        let Some((row, _)) = known.get(asked).filter(|(row, _)| row.stands.allows) else {
            return Ok(false);
        };
        let mut wishes = self.known_wishes(now, &known)?;
        let waiting = wishes.get(asked).map(|(wish, _)| *wish);
        let before = waiting.map_or_else(Change::default, |wish| wish.change);
        // Later than every wish known for it, whatever this clock says: one
        // dated before the last answer would be dropped in silence.
        let made_unix = [
            waiting.map(|wish| wish.made_unix),
            row.answered.map(|last| last.made_unix),
        ]
        .into_iter()
        .flatten()
        .map(|last| last.saturating_add(1))
        .fold(now, u64::max);
        let wish = Wish {
            asker: me,
            asked: *asked,
            made_unix,
            change: Change {
                offer: change.offer.or(before.offer),
                pause: change.pause.or(before.pause),
            },
        };
        // The last answer came from a clock far ahead: nobody would hold this.
        if !wish.holds(now, &known) {
            return Ok(false);
        }
        wishes.insert(*asked, (wish, self.seal_said(&wish)?));
        self.keep_wishes(&wishes)?;
        Ok(true)
    }

    /// The wishes that hold at `now`, as far as this machine knows.
    ///
    /// # Errors
    ///
    /// If the files or the roster cannot be read.
    pub fn wishes(&self, now: u64) -> Result<Vec<Wish>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_tended()?;
        let wishes = self.known_wishes(now, &known)?;
        Ok(wishes.into_values().map(|(wish, _)| wish).collect())
    }

    /// The wish this machine is to answer, if a person lets the others look
    /// after it here.
    ///
    /// # Errors
    ///
    /// As [`Node::wishes`].
    pub fn wish_here(&self, now: u64) -> Result<Option<Wish>> {
        if self.config.tended == Choice::Refused {
            return Ok(None);
        }
        let me = self.store.device_id();
        Ok(self.wishes(now)?.into_iter().find(|wish| wish.asked == me))
    }

    /// The rows to give a machine of the account, at most `room`.
    pub(super) fn tending_rows(&self, room: usize, now: u64) -> Result<Vec<Vec<u8>>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let known = self.known_tended()?;
        let wishes = self.known_wishes(now, &known)?;
        Ok(known
            .into_values()
            .map(|(_, sealed)| sealed)
            .chain(wishes.into_values().map(|(_, sealed)| sealed))
            .take(room)
            .collect())
    }

    /// Take in what machines say of themselves and wish of each other among
    /// `rows`. One that does not open as its kind, is not signed by the
    /// machine whose word it is, speaks of one that is not a live one of the
    /// account, is no newer than the one known or no longer holds, changes
    /// nothing.
    pub(super) fn take_tending(&self, rows: &[Vec<u8>], now: u64) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = self.known_tended()?;
        let mut changed = false;
        for sealed in rows {
            // This machine's own too, from before its home was put back from a
            // copy: what it answered since is not obeyed twice.
            if let Some(row) = self.open_said::<Tended>(sealed)
                && known
                    .get(&row.device)
                    .is_none_or(|(had, _)| had.seq < row.seq)
                && self.places_of(&row.device)?
            {
                known.insert(row.device, (row, sealed.clone()));
                changed = true;
            }
        }
        if changed {
            Self::keep_rows(
                &self.tended_file(),
                known.values().map(|(_, sealed)| sealed),
            )?;
        }
        let mut wishes = self.known_wishes(now, &known)?;
        let mut changed = false;
        for sealed in rows {
            if let Some(wish) = self.open_said::<Wish>(sealed)
                && wishes
                    .get(&wish.asked)
                    .is_none_or(|(had, _)| had.made_unix < wish.made_unix)
                && wish.holds(now, &known)
                && self.may_wish(&wish)?
            {
                wishes.insert(wish.asked, (wish, sealed.clone()));
                changed = true;
            }
        }
        if changed {
            self.keep_wishes(&wishes)?;
        }
        Ok(())
    }

    /// Whether `wish` is between two live machines of the account.
    fn may_wish(&self, wish: &Wish) -> Result<bool> {
        Ok(wish.asker != wish.asked
            && self.places_of(&wish.asker)?
            && self.places_of(&wish.asked)?)
    }

    fn tended_file(&self) -> PathBuf {
        self.home.join(TENDED_FILE)
    }

    /// The rows in the file at `path`; one that does not read holds none:
    /// each machine says its own again.
    fn kept_rows(path: &Path) -> Result<Vec<Vec<u8>>> {
        Ok(postcard::from_bytes(&read_or_empty(path)?).unwrap_or_default())
    }

    fn keep_rows<'a>(path: &Path, rows: impl Iterator<Item = &'a Vec<u8>>) -> Result<()> {
        let rows: Vec<&Vec<u8>> = rows.collect();
        crate::files::replace(path, postcard::to_stdvec(&rows).unwrap_or_default())
    }

    fn known_tended(&self) -> Result<Known> {
        let mut known = Known::new();
        for sealed in Self::kept_rows(&self.tended_file())? {
            if let Some(row) = self.open_said::<Tended>(&sealed)
                && self.places_of(&row.device)?
            {
                known.insert(row.device, (row, sealed));
            }
        }
        Ok(known)
    }

    fn known_wishes(&self, now: u64, known: &Known) -> Result<Wishes> {
        let mut wishes = Wishes::new();
        for sealed in Self::kept_rows(&self.home.join(WISHES_FILE))? {
            if let Some(wish) = self.open_said::<Wish>(&sealed)
                && wish.holds(now, known)
                && self.may_wish(&wish)?
            {
                wishes.insert(wish.asked, (wish, sealed));
            }
        }
        Ok(wishes)
    }

    fn keep_wishes(&self, wishes: &Wishes) -> Result<()> {
        Self::keep_rows(
            &self.home.join(WISHES_FILE),
            wishes.values().map(|(_, sealed)| sealed),
        )
    }
}
