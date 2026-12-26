//! What is asked of a coordinator that is one of several: by the others, by
//! members looking for them, and about rented room.

use std::collections::BTreeMap;
use std::net::IpAddr;

use itsanas_crypto::held::Agreed;
use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::book::{OFFERS, Record, WANTS, Wanted, named, wants_after};
use itsanas_ledger::{BookError, Hash, Trust};

use super::{CoordService, PRESENCE_TTL};
use crate::directory::{NO_CHAIN, Pass, SignedRegistration};
use crate::error::{CoordError, Result};
use crate::invitation::Secret;
use crate::many::fact::Fact;
use crate::protocol::{
    LedgerView, MAX_MEASURED_ASKED, MAX_OFFERS_RETURNED, OfferRow, PlaceRow, Request, Response,
};

pub(crate) const NOT_BETWEEN_OPERATORS: &str =
    "coordinators run by several people keep no recovery blob and no email address";

/// Offers looked at, at most, the cheapest first: those of machines that are
/// off or suspended are passed over.
const OFFERS_SCANNED: usize = 16_384;

/// Offers, and rooms wanted, of one account in a list.
const LISTED_OF_ONE: usize = 8;

/// Whether `user` has fewer than [`LISTED_OF_ONE`] among those of `counted`.
fn has_a_place(counted: &mut BTreeMap<UserId, usize>, user: UserId) -> bool {
    let count = counted.entry(user).or_default();
    *count += 1;
    *count <= LISTED_OF_ONE
}

impl CoordService<'_> {
    /// Make a change for good: with the others when there are others.
    pub(super) fn change(&self, fact: &Fact, now: u64) -> Response {
        let done = match self.many {
            Some(many) => many.submit(fact),
            None => fact.apply(self.directory, self.admission, (now, Pass::Alone)),
        };
        done.map_or_else(
            |error| Response::Refused(error.to_string()),
            |_| Response::Done,
        )
    }

    /// Whether `device` is another coordinator of this chain.
    pub(crate) fn is_a_seat(&self, device: DeviceId) -> bool {
        self.many.is_some_and(|many| many.knows(device))
    }

    /// Whether `request` registers an account not known yet.
    pub(crate) fn begins_an_account(&self, request: &Request) -> bool {
        let signed = match request {
            Request::Register(signed) => signed,
            Request::RegisterInvited { registration, .. } => registration,
            _ => return false,
        };
        let known = self.directory.account_of(signed.registration.user.id);
        known.is_ok_and(|account| account.is_none())
    }

    /// Whether this coordinator is the one to probe `device`: with several,
    /// each host is measured by one of those that are up. Run by several people
    /// they do not take each other's word for it: each measures them all, and
    /// the cashier pays by what it found itself.
    pub(crate) fn probes(&self, device: DeviceId) -> bool {
        let Some(many) = self.many else {
            return true;
        };
        if self.is_between_operators() {
            return true;
        }
        let there = many.there();
        let turn = u64::from_le_bytes(std::array::from_fn(|i| device.as_bytes()[i]));
        let count = u64::try_from(there.len()).unwrap_or(1).max(1);
        let pick = usize::try_from(turn % count).unwrap_or(0);
        there.get(pick).is_none_or(|seat| many.is_me(*seat))
    }

    /// This coordinator's part of what a caller may do in all, so that going
    /// from one to the next gives nobody more.
    pub(super) fn share_of(&self, allowed: u32) -> u32 {
        let seats = self
            .many
            .map_or(1, |many| many.chain().seats.all().len().max(1));
        (allowed / u32::try_from(seats).unwrap_or(u32::MAX)).max(1)
    }

    /// Whether other people run some of the coordinators.
    pub(super) fn is_between_operators(&self) -> bool {
        self.many
            .is_some_and(|many| many.chain().seats.trust() == Trust::SeveralOperators)
    }

    pub(super) fn register(
        &self,
        signed: &SignedRegistration,
        secret: Option<Secret>,
        now: u64,
    ) -> Result<Response> {
        let fact = Fact::Register(Box::new(signed.clone()), secret);
        let answer = self.change(&fact, now);
        if !matches!(answer, Response::Done) {
            return Ok(answer);
        }
        let account = self.directory.account_of(signed.registration.user.id)?;
        Ok(account.map_or(Response::Missing, |account| {
            Response::Account(Box::new(account))
        }))
    }

    pub(super) fn among_many(
        &self,
        request: &Request,
        caller: DeviceId,
        now: u64,
    ) -> Result<Response> {
        match request {
            Request::Seat(_) | Request::State { .. } => self.to_a_seat(request, caller),
            Request::Seats => {
                Ok(Response::Seats(self.many.map_or_else(Vec::new, |many| {
                    many.chain().seats.all().to_vec()
                })))
            }
            Request::Place(signed) if signed.place.device == caller => {
                Ok(self.change(&Fact::Place(signed.clone()), now))
            }
            Request::Place(_) => Ok(refused("a device may only say where it is itself")),
            Request::Places { devices } => self.places(caller, devices, now),
            // Asked of one that keeps a ledger or not, and answered alike.
            Request::Book(entry) => Ok(self.change(&Fact::Book(entry.clone()), now)),
            Request::Ledger => {
                let Some(mine) = self.live_claim(caller, now)? else {
                    return Ok(refused("only an enrolled device may ask this"));
                };
                Ok(Response::Ledger(self.ledger_of(mine.claim.owner)?))
            }
            Request::Offers => {
                if self.active_claim(caller, now)?.is_none() {
                    return Ok(refused("only an enrolled device may ask this"));
                }
                Ok(Response::Offers {
                    offers: self.offers(now)?,
                    wants: self.wants(now)?,
                })
            }
            Request::PayIn { currency, cents } => {
                let Some(mine) = self.active_claim(caller, now)? else {
                    return Ok(refused("only an enrolled device may ask this"));
                };
                let Some(many) = self.many else {
                    return Ok(refused("this coordinator keeps no ledger"));
                };
                Ok(many
                    .pay_in(mine.claim.owner, *currency, *cents)
                    .map_or_else(|error| refused(&error.to_string()), Response::PayIn))
            }
            Request::Held(agreed) => self.held(agreed, caller, now),
            Request::Proved { owner, proofs } => {
                let shown = match self.many {
                    Some(many) => many.seen_held(caller, *owner, proofs, now)?,
                    None => false,
                };
                Ok(if shown {
                    Response::Done
                } else {
                    refused("that is not what was asked for")
                })
            }
            _ => Ok(refused("not a question for several coordinators")),
        }
    }

    /// What a host holds for a buyer, told by one of the two.
    fn held(&self, agreed: &Agreed, caller: DeviceId, now: u64) -> Result<Response> {
        let held = agreed.held();
        let owner = self.live_claim(caller, now)?.map(|mine| mine.claim.owner);
        if owner.is_none() || (caller != held.device && owner != Some(held.owner)) {
            return Ok(refused("only a host or its buyer may say what it holds"));
        }
        let Some(many) = self.many else {
            return Ok(refused("this coordinator keeps no ledger"));
        };
        Ok(match many.watch(agreed, now) {
            Ok((epoch, offsets)) => Response::Look { epoch, offsets },
            Err(CoordError::Rejected(why)) => refused(why),
            Err(error) => return Err(error),
        })
    }

    fn to_a_seat(&self, request: &Request, caller: DeviceId) -> Result<Response> {
        let Some(many) = self.many.filter(|many| many.knows(caller)) else {
            return Ok(refused("this is between coordinators"));
        };
        Ok(match request {
            Request::Seat(say) => Response::Seat(Box::new(many.answer(caller, (**say).clone())?)),
            Request::State { part } => {
                let (bytes, parts) = many.part(caller, *part)?;
                Response::State { bytes, parts }
            }
            _ => refused("not from one coordinator to another"),
        })
    }

    fn places(&self, caller: DeviceId, devices: &[DeviceId], now: u64) -> Result<Response> {
        if self.active_claim(caller, now)?.is_none() {
            return Ok(refused("only an enrolled device may ask where others are"));
        }
        if devices.len() > MAX_MEASURED_ASKED {
            return Ok(refused("too many devices in one question"));
        }
        let mut out = Vec::new();
        for device in devices {
            let row = self.place_row(*device)?;
            if row.said.is_some() || row.seen.is_some() {
                out.push(row);
            }
        }
        Ok(Response::Places(out))
    }

    fn place_row(&self, device: DeviceId) -> Result<PlaceRow> {
        Ok(PlaceRow {
            device,
            said: self.directory.place_of(device)?,
            seen: self.directory.seen_in(device)?,
        })
    }

    /// Note where the address `from` of a machine that announced itself is.
    pub(crate) fn note_address(&self, device: DeviceId, from: IpAddr, now: u64) {
        let Some(lands) = self.lands.filter(|lands| !lands.is_empty()) else {
            return;
        };
        let country = lands.of(from);
        let at_home = match from.to_canonical() {
            IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
            IpAddr::V6(ip) => {
                ip.is_unique_local() || ip.is_loopback() || ip.is_unicast_link_local()
            }
        };
        // One of the coordinator's own network says nothing of a country, nor
        // that the machine left the one it is in.
        if country.is_some() || !at_home {
            // It is written again with the next announcement.
            let _ = self.directory.note_seen_in(device, country, now);
        }
    }

    fn ledger_of(&self, user: UserId) -> Result<Option<Box<LedgerView>>> {
        let Some(chain) = self.directory.chain()? else {
            return Ok(None);
        };
        let book = self.directory.book(&chain)?;
        let wallet = book.wallet(user)?;
        let mut offers = Vec::new();
        for id in &wallet.offers {
            offers.extend(book.offer(id)?.map(|offer| (*id, offer)));
        }
        let mut leases = Vec::new();
        for id in wallet.leases.iter().chain(&wallet.closed) {
            leases.extend(book.lease(id)?.map(|lease| (*id, lease)));
        }
        let mut wants = Vec::new();
        for id in wallet.wants.iter().chain(&wallet.bids) {
            wants.extend(book.want(id)?.map(|want| (*id, want)));
        }
        Ok(Some(Box::new(LedgerView {
            chain: chain.id,
            terms: chain.terms.clone(),
            rates: book.posted()?.rates,
            tariff: book.tariff()?,
            totals: book.totals()?,
            moves: book.moves(user)?,
            wallet,
            offers,
            leases,
            wants,
        })))
    }

    fn wants(&self, now: u64) -> Result<Vec<(Hash, Wanted, Record)>> {
        let chain = self.directory.chain()?.ok_or(NO_CHAIN)?;
        let book = self.directory.book(&chain)?;
        let (mut out, mut counted) = (Vec::new(), BTreeMap::new());
        // What nobody closed stays for its buyer, and in nobody's way.
        let after = wants_after(now);
        for (key, _) in self.directory.book_rows((WANTS, &after), OFFERS_SCANNED)? {
            let want = named(&key).map(|id| Ok::<_, BookError>((id, book.want(&id)?)));
            if let Some((id, Some(want))) = want.transpose()?
                && now < want.closes_unix
                && !self.directory.is_suspended(want.buyer)?
                && has_a_place(&mut counted, want.buyer)
            {
                let record = book.record(want.buyer)?;
                out.push((id, want, record));
            }
            if out.len() == MAX_OFFERS_RETURNED {
                break;
            }
        }
        Ok(out)
    }

    fn offers(&self, now: u64) -> Result<Vec<OfferRow>> {
        let chain = self.directory.chain()?.ok_or(NO_CHAIN)?;
        let book = self.directory.book(&chain)?;
        let (mut out, mut counted) = (Vec::new(), BTreeMap::new());
        for (key, _) in self.directory.book_rows((OFFERS, OFFERS), OFFERS_SCANNED)? {
            let Some(id) = named(&key) else {
                continue;
            };
            let Some(offer) = book.offer(&id)? else {
                continue;
            };
            let heard = self.directory.last_seen(offer.device)?.unwrap_or(0);
            if !offer.open
                || offer.left == 0
                || offer.until_unix <= now
                || now.saturating_sub(heard) > PRESENCE_TTL
                || self.directory.is_suspended(offer.host)?
                || !has_a_place(&mut counted, offer.host)
            {
                continue;
            }
            let place = self.place_row(offer.device)?;
            let measure = self.directory.fresh_measure_of(offer.device, now)?;
            out.push(OfferRow {
                id,
                place,
                there: measure.lower_bound(),
                year: self.directory.year_of(offer.device, super::today(now))?,
                record: book.record(offer.host)?,
                offer,
            });
            if out.len() == MAX_OFFERS_RETURNED {
                break;
            }
        }
        Ok(out)
    }
}

fn refused(why: &str) -> Response {
    Response::Refused(why.to_owned())
}
