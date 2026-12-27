//! Room for rent, and where its machines are.

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::book::{Backs, Book, LEAST_BYTES, OFFERS, Offered, Rent, Rows, named, stake};

use super::Directory;
use crate::error::{CoordError, Result};
use crate::protocol::{MAX_OFFERS_RETURNED, OfferRow, PlaceRow, Spot};
use crate::service::{PRESENCE_TTL, today};

/// Offers looked at, at most, the cheapest first: those of machines that are
/// off or suspended are passed over.
pub(crate) const OFFERS_SCANNED: usize = 16_384;

/// Of one account, or one home, at most.
const LISTED_OF_ONE: usize = 8;

pub(crate) fn has_a_place(counted: &mut BTreeMap<UserId, usize>, user: UserId) -> bool {
    let count = counted.entry(user).or_default();
    *count += 1;
    *count <= LISTED_OF_ONE
}

/// What the host of `offer` has behind it: no more than what all of it
/// needs for a year, since what it has beyond is nobody's business, and nearly
/// what it has below that when it is shown to `members`.
fn shown_backs<R: Rows>(
    book: &Book<'_, R>,
    offer: &Offered,
    (now, members): (u64, bool),
) -> Result<Backs> {
    let mut backs = book.backs(offer.host, now)?;
    let asks = offer.asks();
    let price = asks.map_or(0, |price| Rent::Asked(price).ahead(offer.left, 1));
    let usual = book.usual(offer.left)?;
    let most = stake(price, usual, book.terms.stake_per_mille);
    let most = most.saturating_mul(12);
    if backs.free >= most {
        // Rounded as well, it would be less than what it has all of.
        backs.free = most;
    } else if members {
        let low = backs.free.checked_ilog2().unwrap_or(0).saturating_sub(5);
        backs.free = backs.free >> low << low;
    }
    backs.unbacked = backs.unbacked.min(offer.left);
    Ok(backs)
}

/// Whether its host could let the least there is of `offer` for a period.
fn bears_a_little<R: Rows>(book: &Book<'_, R>, offer: &Offered, backs: &Backs) -> Result<bool> {
    let Some(price) = offer.asks() else {
        return Ok(true);
    };
    let bytes = LEAST_BYTES.min(offer.left);
    let asks = Rent::Asked(price).ahead(bytes, 1);
    let usual = book.usual(bytes)?;
    let needs = stake(asks, usual, book.terms.stake_per_mille);
    Ok(backs.bears((bytes, asks, usual), needs))
}

impl Directory {
    pub(crate) fn place_row(&self, device: DeviceId) -> Result<PlaceRow> {
        Ok(PlaceRow {
            device,
            said: self.place_of(device)?,
            seen: self.seen_in(device)?,
        })
    }

    pub(crate) fn spot_of(&self, device: DeviceId) -> Result<Spot> {
        Ok(Spot {
            place: self.place_row(device)?,
            networks: self.networks_of(device)?,
        })
    }

    /// The room for rent at `now`, as members are shown it: the cheapest first,
    /// of which something stands behind the price.
    pub fn offers(&self, now: u64) -> Result<Vec<OfferRow>> {
        self.listed((now, true), MAX_OFFERS_RETURNED)
    }

    /// The first `most` offers of machines that are on, of members in good
    /// standing, that are not on their word alone.
    pub(crate) fn offered(&self, now: u64, most: usize) -> Result<Vec<OfferRow>> {
        self.listed((now, false), most)
    }

    fn listed(&self, (now, members): (u64, bool), most: usize) -> Result<Vec<OfferRow>> {
        let mut of_one_home: BTreeMap<[u8; 8], usize> = BTreeMap::new();
        let chain = self
            .chain()?
            .ok_or(CoordError::Rejected("no ledger is kept here"))?;
        let book = self.book(&chain)?;
        let (mut out, mut counted) = (Vec::new(), BTreeMap::new());
        for (key, _) in self.book_rows((OFFERS, OFFERS), OFFERS_SCANNED)? {
            let Some(id) = named(&key) else {
                continue;
            };
            let Some(offer) = book.offer(&id)? else {
                continue;
            };
            let heard = self.last_seen(offer.device)?.unwrap_or(0);
            if !offer.open
                || offer.left == 0
                || offer.until_unix <= now
                || now.saturating_sub(heard) > PRESENCE_TTL
                || self.is_suspended(offer.host)?
            {
                continue;
            }
            // One home fills no list, however many accounts it has.
            // By where it calls from: what it says of itself would let it hide
            // the machines of others.
            if !has_a_place(&mut counted, offer.host) {
                continue;
            }
            if let Some(network) = self.seen_network(offer.device)? {
                let count = of_one_home.entry(network).or_default();
                *count += 1;
                if *count > LISTED_OF_ONE {
                    continue;
                }
            }
            let backs = shown_backs(&book, &offer, (now, members))?;
            if !bears_a_little(&book, &offer, &backs)? {
                continue;
            }
            let networks = self.networks_of(offer.device)?;
            let place = self.place_row(offer.device)?;
            let measure = self.fresh_measure_of(offer.device, now)?;
            out.push(OfferRow {
                id,
                place,
                networks,
                there: measure.lower_bound(),
                year: self.year_of(offer.device, today(now))?,
                record: book.record(offer.host)?,
                backs,
                offer,
            });
            if out.len() == most {
                break;
            }
        }
        Ok(out)
    }
}
