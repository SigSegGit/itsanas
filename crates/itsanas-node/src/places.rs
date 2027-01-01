//! Where the machines of this account are, for the account's own machines.
//!
//! Off until somebody turns it on *on the machine itself* (`locate` in its
//! configuration); nothing received from another machine turns it on. A
//! machine that does not know where it is says nothing.
//!
//! # Who reads a position
//!
//! The account's machines, and nobody else. A position is sealed with a key
//! only they derive, so the coordinator, a host and a thief of the disk read
//! noise; it travels only between two live machines of the account, on a
//! connection already open for a round. It is signed by the machine it speaks
//! of, so another machine of the account passes it on and cannot change it.
//!
//! # No trail
//!
//! One row per machine. A newer one replaces it wherever it arrives, so the
//! account never holds where a machine *was*, and turning the choice off
//! writes an empty row that replaces the position everywhere. It is not a file
//! of the account, whose versions would be a trail.
//!
//! # What it cannot do
//!
//! A position arrives when two machines of the account meet. A machine that
//! went silent keeps the last one it gave, shown with its age. A withdrawn
//! machine is shown no more, and keeps what it knew before it was withdrawn.
//!
//! # Asked where it is
//!
//! Another machine of the account may ask this one where it is now
//! ([`asks`]); it answers only if a person allowed it here. What a person
//! calls the machines travels the same way ([`names`]), and the version each
//! runs ([`versions`]), and what one machine asks another to change
//! ([`tending`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use itsanas_crypto::{DeviceId, SealContext, Signature, open_random, seal_random, verify};
use itsanas_net::protocol::MAX_RELAYED_ROWS;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::config::Locate;
use crate::error::{NodeError, Result};
use crate::node::Node;

pub mod asks;
pub mod names;
pub mod tending;
pub mod totals;
pub mod versions;

pub use asks::{ASK_LIFE, ASKS_FILE, Pending};
pub use names::NAMES_FILE;

/// In a node's home, the sealed rows.
pub const FILE: &str = "places";

/// The least time between two automatic positions, in seconds: a place, not a
/// track.
pub const SPACING: u64 = 15 * 60;

/// How coarse an approximate position is, in ten-millionths of a degree: a
/// tenth of a degree, about 11 km north to south.
const APPROXIMATE_E7: i32 = 1_000_000;
/// The accuracy an approximate position says, in metres.
const APPROXIMATE_M: u32 = 10_000;

/// One reading and one writing of the file at a time: the listener and the
/// rounds of a daemon are threads of one process.
static WRITING: Mutex<()> = Mutex::new(());

/// A point, and how it was known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// Degrees north, times ten million.
    pub lat_e7: i32,
    /// Degrees east, times ten million.
    pub lon_e7: i32,
    /// The radius the machine is in, in metres, as its system says.
    pub accuracy_m: u32,
    /// When the machine was there, by its own clock.
    pub fixed_unix: u64,
    /// Written by a person rather than read from the system: no reading
    /// replaces it.
    pub typed: bool,
}

impl Place {
    /// The point at `lat`, `lon` degrees, or `None` outside the Earth.
    #[must_use]
    pub fn at(lat: f64, lon: f64, accuracy_m: f64, fixed_unix: u64) -> Option<Self> {
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        // In range by the check above; a float cast saturates, and an
        // accuracy that is no number reads as the widest.
        #[expect(clippy::cast_possible_truncation, reason = "checked above")]
        let e7 = |degrees: f64| (degrees * 1e7).round() as i32;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a cast from a float saturates"
        )]
        let accuracy_m = if accuracy_m.is_nan() {
            u32::MAX
        } else {
            accuracy_m.ceil() as u32
        };
        Some(Self {
            lat_e7: e7(lat),
            lon_e7: e7(lon),
            accuracy_m,
            fixed_unix,
            typed: false,
        })
    }

    /// Degrees north.
    #[must_use]
    pub fn lat(&self) -> f64 {
        f64::from(self.lat_e7) / 1e7
    }

    /// Degrees east.
    #[must_use]
    pub fn lon(&self) -> f64 {
        f64::from(self.lon_e7) / 1e7
    }

    /// Whether this is a point of the Earth: what another machine sent is
    /// read before anything shows it.
    fn on_earth(&self) -> bool {
        (-900_000_000..=900_000_000).contains(&self.lat_e7)
            && (-1_800_000_000..=1_800_000_000).contains(&self.lon_e7)
    }

    /// What leaves this machine under `choice`.
    fn under(self, choice: Locate) -> Option<Self> {
        match choice {
            Locate::Off => None,
            Locate::Exact => Some(self),
            Locate::Approximate => {
                let round = |e7: i32| {
                    (e7 + e7.signum() * (APPROXIMATE_E7 / 2)) / APPROXIMATE_E7 * APPROXIMATE_E7
                };
                Some(Self {
                    lat_e7: round(self.lat_e7),
                    lon_e7: round(self.lon_e7),
                    accuracy_m: self.accuracy_m.max(APPROXIMATE_M),
                    ..self
                })
            }
        }
    }
}

/// What one machine says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    device: DeviceId,
    /// Higher is newer, per machine.
    seq: u64,
    /// `None` from a machine that gives no position any more.
    place: Option<Place>,
}

impl Said for Row {
    const DOMAIN: &'static str = "itsanas v1 machine place";
    const PURPOSE: &'static str = "machine-place";

    fn signer(&self) -> DeviceId {
        self.device
    }
}

/// A row machines of the account hand on to each other, signed by the one it
/// is the word of and sealed for the account. Its bytes are pinned per kind
/// (`tests/sealed.rs`): neither constant moves.
trait Said: Serialize + DeserializeOwned {
    /// What its signature is made under.
    const DOMAIN: &'static str;
    /// What it is sealed under: a row of one kind does not open as another.
    const PURPOSE: &'static str;

    /// The machine whose word it is.
    fn signer(&self) -> DeviceId;
}

#[derive(Serialize, Deserialize)]
struct Signed<T> {
    row: T,
    signature: Signature,
}

/// The rows known, as sealed, by machine.
type Known = BTreeMap<DeviceId, (Row, Vec<u8>)>;

impl Node {
    /// Every machine of the account that gives a position, this one included.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read.
    pub fn places(&self) -> Result<Vec<(DeviceId, Place)>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .known_places()?
            .into_iter()
            .filter_map(|(device, (row, _))| Some((device, row.place?)))
            .collect())
    }

    /// Every machine of the account whose last word is that it gives no
    /// position: its choice is off, or was turned off. A machine never heard
    /// from is not here.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read.
    pub fn places_withheld(&self) -> Result<Vec<DeviceId>> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(self
            .known_places()?
            .into_iter()
            .filter(|(_, (row, _))| row.place.is_none())
            .map(|(device, _)| device)
            .collect())
    }

    /// This machine's system says, at `now`, that it is at `place`. Returns
    /// whether that was news: nothing is written while the choice is off, over
    /// a position a person wrote, nor within [`SPACING`] of the last.
    ///
    /// A date in the future is read as `now`, and one kept from a clock since
    /// set back holds nothing up: either would freeze the position for as long
    /// as it was ahead.
    ///
    /// Asked where it is ([`Node::place_asked`]), it reads past [`SPACING`]
    /// once and writes a newer row even for the same point, a position a
    /// person wrote included: that row is the answer, and closes the ask.
    ///
    /// # Errors
    ///
    /// If the file cannot be read or written.
    pub fn place_read(&self, place: Place, now: u64) -> Result<bool> {
        self.place_read_under(self.config.locate, place, now)
    }

    /// [`Node::place_read`] under `choice`, just made and not yet in force.
    ///
    /// # Errors
    ///
    /// As [`Node::place_read`].
    pub fn place_read_under(&self, choice: Locate, place: Place, now: u64) -> Result<bool> {
        let fixed_unix = place.fixed_unix.min(now);
        let asked = self.unanswered(now)?;
        let spacing = if asked.is_some() { 0 } else { SPACING };
        let told = self.say_place_under(choice, asked.is_some(), |before| match before {
            Some(had)
                if had.typed
                    || (had.fixed_unix <= now
                        && fixed_unix < had.fixed_unix.saturating_add(spacing)) =>
            {
                before
            }
            _ => Some(Place {
                typed: false,
                fixed_unix,
                ..place
            }),
        })?;
        if let Some(ask) = asked {
            self.ask_served(ask, now)?;
        }
        Ok(told)
    }

    /// A person wrote where this machine is, or (`None`) takes it back for
    /// the system to say again.
    ///
    /// # Errors
    ///
    /// If the file cannot be read or written.
    pub fn place_typed(&self, place: Option<Place>) -> Result<bool> {
        self.place_typed_under(self.config.locate, place)
    }

    /// [`Node::place_typed`] under `choice`, just made and not yet in force.
    ///
    /// # Errors
    ///
    /// As [`Node::place_typed`].
    pub fn place_typed_under(&self, choice: Locate, place: Option<Place>) -> Result<bool> {
        self.say_place_under(choice, false, |_| {
            place.map(|place| Place {
                typed: true,
                ..place
            })
        })
    }

    /// Choose what this machine says of where it is, and say it at once: off
    /// erases its position here and, as each is met, on every machine.
    ///
    /// # Errors
    ///
    /// If the configuration or the file cannot be written.
    pub fn choose_locate(&mut self, choice: Locate) -> Result<()> {
        let before = self.config.locate;
        self.config.locate = choice;
        self.save_config()?;
        self.place_follows(before, choice)
    }

    /// Say at once what this machine gives now that its choice went from
    /// `before` to `choice`, which the configuration already says.
    ///
    /// # Errors
    ///
    /// If the file cannot be written.
    pub fn place_follows(&self, before: Locate, choice: Locate) -> Result<()> {
        let finer = choice == Locate::Exact && before == Locate::Approximate;
        // A rounded position stays rounded: the next reading is taken at once
        // rather than after `SPACING`.
        self.say_place_under(choice, false, |had| {
            had.filter(|place| place.typed || !finer)
        })?;
        Ok(())
    }

    /// Whether the system is worth asking where this machine is at `now`: the
    /// choice is on, and another machine asked where it is
    /// ([`Node::place_asked`]) or nobody wrote the position and the last is
    /// `SPACING` old.
    #[must_use]
    pub fn place_due(&self, now: u64) -> bool {
        if self.config.locate == Locate::Off {
            return false;
        }
        if self.place_asked(now) {
            return true;
        }
        let me = self.store.device_id();
        self.places()
            .unwrap_or_default()
            .iter()
            .all(|(device, place)| {
                *device != me
                    || (!place.typed
                        && (place.fixed_unix > now
                            || place.fixed_unix.saturating_add(SPACING) <= now))
            })
    }

    /// Replace this machine's own row by what `next` makes of its position,
    /// under the choice made here, if that says anything new or (`force`)
    /// to answer an ask.
    fn say_place_under(
        &self,
        choice: Locate,
        force: bool,
        next: impl FnOnce(Option<Place>) -> Option<Place>,
    ) -> Result<bool> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = self.known_places()?;
        let me = self.store.device_id();
        let had = known.get(&me).map(|(row, _)| *row);
        let before = had.and_then(|row| row.place);
        let place = next(before).and_then(|place| place.under(choice));
        if place == before && !force {
            return Ok(false);
        }
        let row = Row {
            device: me,
            seq: had.map_or(0, |row| row.seq).saturating_add(1),
            place,
        };
        let sealed = self.seal_said(&row)?;
        known.insert(me, (row, sealed));
        self.keep_places(&known)?;
        Ok(true)
    }

    /// The rows to give a machine of the account: the positions, then the
    /// asks that hold, [`MAX_RELAYED_ROWS`] in all.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read.
    pub fn place_rows(&self) -> Result<Vec<Vec<u8>>> {
        // The choice as it is now: one turned off in the file by hand, or
        // whose erasing was cut short, gives no position.
        self.say_place_under(self.config.locate, false, |before| before)?;
        let mut rows: Vec<Vec<u8>> = {
            let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
            self.known_places()?
                .into_values()
                .map(|(_, sealed)| sealed)
                .take(MAX_RELAYED_ROWS)
                .collect()
        };
        let room = MAX_RELAYED_ROWS.saturating_sub(rows.len());
        rows.extend(self.ask_rows(room, itsanas_discover::now_unix())?);
        let room = MAX_RELAYED_ROWS.saturating_sub(rows.len());
        rows.extend(self.name_rows(room)?);
        let room = MAX_RELAYED_ROWS.saturating_sub(rows.len());
        rows.extend(self.version_rows(room)?);
        let room = MAX_RELAYED_ROWS.saturating_sub(rows.len());
        rows.extend(self.total_rows(room)?);
        let room = MAX_RELAYED_ROWS.saturating_sub(rows.len());
        rows.extend(self.tending_rows(room, itsanas_discover::now_unix())?);
        Ok(rows)
    }

    /// Take in what another machine of the account knows. A row that does not
    /// open with the account's key, is not signed by the machine it speaks
    /// of, speaks of a machine that is not a live one of the account, or is
    /// no newer than the one known, changes nothing. The asks among them are
    /// taken after the positions ([`asks`]), and one for this machine with a
    /// position a person wrote is answered at once.
    ///
    /// # Errors
    ///
    /// If the file or the roster cannot be read or written.
    pub fn take_places(&self, rows: &[Vec<u8>]) -> Result<()> {
        let rows = &rows[..rows.len().min(MAX_RELAYED_ROWS)];
        let now = itsanas_discover::now_unix();
        self.take_rows(rows)?;
        self.take_asks(rows, now)?;
        self.take_names(rows)?;
        self.take_versions(rows)?;
        self.take_totals(rows)?;
        self.take_tending(rows, now)?;
        self.answer_typed(now)
    }

    /// The positions among `rows`.
    fn take_rows(&self, rows: &[Vec<u8>]) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let mut known = self.known_places()?;
        let me = self.store.device_id();
        let mut changed = false;
        for sealed in rows {
            let Some(row) = self.open_place(sealed) else {
                continue;
            };
            let newer = known
                .get(&row.device)
                .is_none_or(|(had, _)| had.seq < row.seq);
            if !newer || !self.places_of(&row.device)? {
                continue;
            }
            // This machine's own row, from before its home was put back from
            // a copy: what it says now must be newer than that everywhere.
            let (row, sealed) = if row.device == me {
                let now = Row {
                    place: known.get(&me).and_then(|(had, _)| had.place),
                    seq: row.seq.saturating_add(1),
                    device: me,
                };
                (now, self.seal_said(&now)?)
            } else {
                (row, sealed.clone())
            };
            known.insert(row.device, (row, sealed));
            changed = true;
        }
        if changed {
            self.keep_places(&known)?;
        }
        Ok(())
    }

    /// Give `client` the positions known here and take its own, if it is a
    /// machine of this account. `Ok(false)` when nothing was exchanged.
    ///
    /// # Errors
    ///
    /// If the connection, the file or the roster fails.
    pub fn exchange_places(&self, client: &mut itsanas_net::PeerClient) -> Result<bool> {
        if !self.store.is_member(&client.peer_device())? {
            return Ok(false);
        }
        let Some(rows) = client.places(self.place_rows()?)? else {
            return Ok(false);
        };
        self.take_places(&rows)?;
        Ok(true)
    }

    /// Whether `device` is this machine or a live one of its account.
    fn places_of(&self, device: &DeviceId) -> Result<bool> {
        Ok(*device == self.store.device_id() || self.store.is_member(device)?)
    }

    fn file(&self) -> PathBuf {
        self.home.join(FILE)
    }

    fn known_places(&self) -> Result<Known> {
        let bytes = read_or_empty(&self.file())?;
        // A file that does not read is no position: the machines say theirs
        // again at the next round.
        let rows: Vec<Vec<u8>> = postcard::from_bytes(&bytes).unwrap_or_default();
        let mut known = Known::new();
        for sealed in rows {
            if let Some(row) = self.open_place(&sealed)
                && self.places_of(&row.device)?
            {
                known.insert(row.device, (row, sealed));
            }
        }
        Ok(known)
    }

    fn keep_places(&self, known: &Known) -> Result<()> {
        let rows: Vec<&Vec<u8>> = known.values().map(|(_, sealed)| sealed).collect();
        let bytes = postcard::to_stdvec(&rows).unwrap_or_default();
        crate::files::replace(&self.file(), bytes)
    }

    fn said_context<T: Said>(&self) -> SealContext<'static> {
        SealContext {
            purpose: T::PURPOSE,
            owner: self.store.owner(),
            address: &[],
        }
    }

    /// `row` signed by this machine and sealed for the account.
    fn seal_said<T: Said>(&self, row: &T) -> Result<Vec<u8>> {
        let signature = self
            .device
            .sign(T::DOMAIN, &postcard::to_stdvec(row).unwrap_or_default());
        let signed = postcard::to_stdvec(&Signed { row, signature }).unwrap_or_default();
        Ok(seal_random(
            &self.user.places_key(),
            &self.said_context::<T>(),
            &signed,
        )?)
    }

    /// The row in `sealed`, if the account's key opens it as one of this kind
    /// and the machine whose word it is signed it.
    fn open_said<T: Said>(&self, sealed: &[u8]) -> Option<T> {
        let context = self.said_context::<T>();
        let bytes = open_random(&self.user.places_key(), &context, sealed).ok()?;
        let Signed::<T> { row, signature } = postcard::from_bytes(&bytes).ok()?;
        let message = postcard::to_stdvec(&row).ok()?;
        verify(row.signer().as_bytes(), T::DOMAIN, &message, signature).ok()?;
        Some(row)
    }

    /// The position in `sealed`, if it opens and names a point of the Earth.
    fn open_place(&self, sealed: &[u8]) -> Option<Row> {
        self.open_said(sealed)
            .filter(|row: &Row| row.place.is_none_or(|place| place.on_earth()))
    }
}

/// What the file at `path` holds, nothing for one that is not there.
fn read_or_empty(path: &Path) -> Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        read => read.map_err(|source| NodeError::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

impl itsanas_net::Places for Node {
    fn exchange(&self, caller: DeviceId, rows: &[Vec<u8>]) -> Option<Vec<Vec<u8>>> {
        if !self.store.is_member(&caller).unwrap_or(false) {
            return None;
        }
        // A file that cannot be written loses this exchange, not the session.
        let _ = self.take_places(rows);
        self.place_rows().ok()
    }
}

#[cfg(test)]
mod tests;
