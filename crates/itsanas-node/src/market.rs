//! Room rented through the coordinators' ledger, on this node: what it says
//! of the account's leases, kept beside the room given by name
//! ([`crate::rooms`]), and what this machine does of it by itself.
//!
//! A lease is of one machine. That machine gives the buyer the room, all of it
//! in use from the first ([`crate::filling`]), and the ledger pays it for the
//! time it was there. One that fails is left, and the lease goes on elsewhere
//! when its buyer wanted it to.
//!
//! The ledger is the coordinator's word. A false one could make a machine give
//! room nobody paid for, never more than it offers to everybody.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use itsanas_coord::protocol::{LedgerView, MANY_VERSION, OfferRow, Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::book::{GRACE, Lease, Price, Record, Rent, Wanted};
use itsanas_ledger::{Entry, Hash, SignedEntry};
use itsanas_store::PROBATION_CEILING;

pub use itsanas_ledger::Country;
pub use itsanas_ledger::book::{Amount, Currency, PERIOD, Tariff};

use crate::coordinator::dial;
use crate::node::Node;
use crate::{NodeError, Result};

/// The file in the home, a [`Rented`] a line.
const LEASES: &str = "leases";

/// What its first line begins with.
const KNOWN_AT: &str = "at ";

/// Room of one machine that an account rents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rented {
    pub id: Hash,
    pub host: UserId,
    pub device: DeviceId,
    pub buyer: UserId,
    pub bytes: u64,
    pub from: u64,
    pub until: u64,
}

impl Rented {
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        Some(Self {
            id: *words.next()?.parse::<DeviceId>().ok()?.as_bytes(),
            host: words.next()?.parse().ok()?,
            device: words.next()?.parse().ok()?,
            buyer: words.next()?.parse().ok()?,
            bytes: words.next()?.parse().ok()?,
            from: words.next()?.parse().ok()?,
            until: words.next()?.parse().ok()?,
        })
    }

    /// Whether it runs at `now`.
    #[must_use]
    pub const fn runs(&self, now: u64) -> bool {
        now < self.until
    }
}

/// A lease or an offer, as a person types it: the start is enough.
#[must_use]
pub fn hex(id: &Hash) -> String {
    DeviceId::from_bytes(*id).to_hex()
}

/// The account's leases, those that ended included, as last heard.
#[must_use]
pub fn leases(home: &Path) -> Vec<Rented> {
    std::fs::read_to_string(home.join(LEASES))
        .map(|text| text.lines().filter_map(Rented::parse).collect())
        .unwrap_or_default()
}

/// When the ledger last said which leases there are.
pub(crate) fn leases_known(home: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(home.join(LEASES)).ok()?;
    text.lines().next()?.strip_prefix(KNOWN_AT)?.parse().ok()
}

fn keep(home: &Path, view: &LedgerView, now: u64) -> Result<()> {
    let path = home.join(LEASES);
    // An account that never rented has no use for the hour.
    if view.leases.is_empty() && !path.exists() {
        return Ok(());
    }
    let mut text = format!("{KNOWN_AT}{now}\n");
    for (id, lease) in &view.leases {
        let _ = writeln!(
            text,
            "{} {} {} {} {} {} {}",
            hex(id),
            lease.host.to_hex(),
            lease.device.to_hex(),
            lease.buyer.to_hex(),
            lease.bytes,
            lease.from_unix,
            lease.until_unix
        );
    }
    crate::files::replace_quick(&path, text)
}

/// What the ledger says of this account; `None` where no ledger is kept.
///
/// # Errors
///
/// If the coordinator does not say.
pub fn ledger(node: &Node, client: &mut CoordClient) -> Result<Option<LedgerView>> {
    if client.version() < MANY_VERSION {
        return Ok(None);
    }
    let view = match client.ask(&Request::Ledger)? {
        Response::Ledger(view) => view.map(|view| *view),
        Response::Refused(why) => return Err(NodeError::Usage(why)),
        other => return Err(NodeError::Usage(format!("unexpected answer: {other:?}"))),
    };
    // One that keeps no ledger says nothing of what the others do.
    if let Some(view) = &view {
        keep(&node.home, view, itsanas_store::now_unix())?;
    }
    Ok(view)
}

/// Room offered, and room wanted.
pub type Listed = (Vec<OfferRow>, Vec<(Hash, Wanted, Record)>);

/// The cheapest offers of machines that are on, and the room others want.
///
/// # Errors
///
/// If the coordinator does not say.
pub fn offers(client: &mut CoordClient) -> Result<Listed> {
    match client.ask(&Request::Offers)? {
        Response::Offers { offers, wants } => Ok((offers, wants)),
        Response::Refused(why) => Err(NodeError::Usage(why)),
        other => Err(NodeError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// Have `entry`, signed by the account, written in the ledger named `chain`.
///
/// # Errors
///
/// If its rules say no, in their words.
pub fn say(node: &Node, client: &mut CoordClient, chain: &Hash, entry: Entry) -> Result<()> {
    let signed = SignedEntry::member(chain, &node.user, entry);
    match client.ask(&Request::Book(Box::new(signed)))? {
        Response::Done => Ok(()),
        Response::Refused(why) => Err(NodeError::Usage(why)),
        other => Err(NodeError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// Buy tokens for `cents`, at the coordinator that takes payments: where
/// to pay it, if anywhere, and that coordinator.
///
/// # Errors
///
/// If it cannot be reached, or takes none.
pub fn pay_in(
    node: &Node,
    cashier: DeviceId,
    (currency, cents): (Currency, u64),
) -> Result<(Option<String>, CoordClient)> {
    let Response::Seats(seats) = dial(node)?.ask(&Request::Seats)? else {
        return Err(NodeError::Usage("the coordinators are not known".into()));
    };
    let seat = seats
        .iter()
        .find(|seat| seat.device == cashier)
        .ok_or_else(|| NodeError::Usage("nobody takes payments at present".into()))?;
    let mut till = CoordClient::connect(seat.address.as_str(), &node.device, Some(cashier))?;
    match till.ask(&Request::PayIn { currency, cents })? {
        Response::PayIn(at) => Ok((at, till)),
        Response::Refused(why) => Err(NodeError::Usage(why)),
        other => Err(NodeError::Usage(format!("unexpected answer: {other:?}"))),
    }
}

/// Read the account's leases, and do what nobody has to press a button for. On
/// the hourly publication's connection.
///
/// # Errors
///
/// If the coordinator does not answer. An entry it refuses is said and left:
/// another machine of the account may have said it first.
pub fn refresh(node: &Node, client: &mut CoordClient, now: u64) -> Result<()> {
    let Some(mut view) = ledger(node, client)? else {
        return Ok(());
    };
    let me = (node.store.owner(), node.store.device_id());
    let lost = to_leave(&view.leases, me.0, |device| {
        // Hours of rounds, none passed: what it was given is gone.
        let record = node.store.reliability(device).unwrap_or_default();
        record.paused && record.consecutive_failures >= PROBATION_CEILING
            || crate::filling::gave_up(&node.home, *device)
    });
    for lease in &lost {
        println!(
            concat!(
                "rented room: the machine of lease {} no longer has what it was given. ",
                "The lease ends now, and nothing more is paid for it."
            ),
            &hex(lease)[..8]
        );
    }
    let mut due = overdue(&view.leases, me, now);
    due.extend(to_carry_on(&view, me, now));
    due.retain(|entry| !matches!(entry, Entry::Extend { lease, .. } if lost.contains(lease)));
    due.extend(
        lost.into_iter()
            .map(|lease| Entry::End { lease, moves: true }),
    );
    if !due.is_empty() {
        for entry in due {
            if let Err(error) = say(node, client, &view.chain, entry) {
                println!("rented room: {error}");
            }
        }
        view = ledger(node, client)?.unwrap_or(view);
    }
    let moving = |(_, lease): &&(Hash, Lease)| lease.buyer == me.0 && lease.may_move(now);
    if view.leases.iter().any(|lease| moving(&lease)) {
        let (offers, _) = offers(client)?;
        for (id, lease) in view.leases.iter().filter(moving) {
            let old = &hex(id)[..8];
            let Some(take) = elsewhere(&offers, (id, lease), view.tariff.as_ref(), now) else {
                println!("rented room: nobody offers what lease {old} was, at about its price");
                continue;
            };
            match say(node, client, &view.chain, take) {
                Ok(()) => println!("rented room: lease {old} goes on, on another machine"),
                Err(error) => println!("rented room: {error}"),
            }
        }
        ledger(node, client)?;
    }
    crate::filling::tell(node, client, now)
}

/// Room to go on from `lease` in: the cheapest of another host that never lost
/// what it was given, where the lease may be, for a quarter more at most.
fn elsewhere(
    offers: &[OfferRow],
    (id, lease): (&Hash, &Lease),
    tariff: Option<&Tariff>,
    now: u64,
) -> Option<Entry> {
    let ends = now.saturating_add(u64::from(lease.ahead) * PERIOD);
    let costs = |row: &OfferRow| {
        let rent = match row.offer.price {
            Price::Asked(price) => Rent::Asked(price),
            Price::House => Rent::Flat {
                price: tariff?.a_period(lease.bytes, lease.ahead),
                off: 0,
            },
        };
        Some(rent.ahead(lease.bytes, lease.ahead))
    };
    let was = lease.rent.ahead(lease.bytes, lease.ahead);
    let (most, offer) = offers
        .iter()
        .filter(|row| row.offer.open && row.offer.left >= lease.bytes)
        .filter(|row| row.offer.host != lease.host && row.offer.host != lease.buyer)
        .filter(|row| row.record.failed == 0 && row.offer.until_unix >= ends)
        .filter(|row| {
            let country = row.place.country(now);
            lease.countries.is_empty()
                || country.is_some_and(|country| lease.countries.contains(&country))
        })
        .filter_map(|row| Some((costs(row)?, row.id)))
        .min()?;
    (most <= was.saturating_add(was / 4)).then(|| Entry::Take {
        offer,
        bytes: lease.bytes,
        periods: lease.ahead,
        most,
        renews: true,
        countries: lease.countries.clone(),
        instead: Some(*id),
        nonce: now,
    })
}

/// The leases `me` has on machines that lost what they were given, by `lost`:
/// it pays for no more of them, and its copies are already made elsewhere.
fn to_leave(leases: &[(Hash, Lease)], me: UserId, lost: impl Fn(&DeviceId) -> bool) -> Vec<Hash> {
    leases
        .iter()
        .filter(|(_, lease)| !lease.closed && lease.ended_by.is_none())
        .filter(|(_, lease)| lease.buyer == me && lost(&lease.device))
        .map(|(id, _)| *id)
        .collect()
}

/// What nobody has to press a button for: a lease that goes on is paid again,
/// and room whose time to bid is over is taken.
fn to_carry_on(view: &LedgerView, me: (UserId, DeviceId), now: u64) -> Vec<Entry> {
    let leases = view.leases.iter();
    let go_on = leases
        .filter(|(_, lease)| lease.buyer == me.0 && lease.may_extend(now))
        .map(|(id, lease)| Entry::Extend {
            lease: *id,
            until_unix: lease.until_unix,
        });
    let wants = view.wants.iter();
    let over = wants
        .filter(|(_, want)| now >= want.closes_unix)
        .filter(|(_, want)| want.buyer == me.0 || want.best.is_some_and(|best| best.device == me.1))
        .map(|(id, _)| Entry::Close { want: *id });
    go_on.chain(over).collect()
}

/// The periods that ended and that the coordinators said nothing of in time: a
/// side of each lease has it settled as it is.
fn overdue(leases: &[(Hash, Lease)], me: (UserId, DeviceId), now: u64) -> Vec<Entry> {
    let mut out = Vec::new();
    for (id, lease) in leases {
        let hosting = lease.host == me.0;
        if lease.closed || (hosting && lease.device != me.1) {
            continue;
        }
        for period in lease.periods() {
            let mut said = lease.said.iter().filter(|said| said.period == period);
            let paid = said.any(|said| said.paid.is_some());
            if !paid && now >= lease.span(period).0.saturating_add(GRACE) {
                out.push(Entry::Settle { lease: *id, period });
            }
        }
    }
    out
}

/// Add to the room this machine gives, `given`, what is rented on it: the
/// bytes to each account, when they end, and the most it was ever given.
pub(crate) fn add_rented(
    given: &mut BTreeMap<UserId, (itsanas_net::Room, u64)>,
    rented: &[Rented],
    me: (UserId, DeviceId),
    now: u64,
) {
    for lease in rented {
        if (lease.host, lease.device) != me {
            continue;
        }
        let (room, most) = given.entry(lease.buyer).or_default();
        *most = most.saturating_add(lease.bytes);
        if !lease.runs(now) {
            continue;
        }
        if room.at(now) == 0 {
            (room.bytes, room.until) = (0, 0);
        }
        room.bytes = room.bytes.saturating_add(lease.bytes);
        room.until = match room.until {
            0 => lease.until,
            until => until.min(lease.until),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_ledger::book::{Best, EXTENDS_WITHIN, Rent, Said, TOKEN};

    const GB: u64 = 1_000_000_000;
    const START: u64 = 700 * PERIOD;

    fn user(seed: u8) -> UserId {
        UserId::from_bytes([seed; 32])
    }

    fn device(seed: u8) -> DeviceId {
        DeviceId::from_bytes([seed; 32])
    }

    /// Account 2 rents `gigabytes` on machine 1 of account 1.
    fn lease(gigabytes: u64, from: u64) -> Lease {
        Lease {
            offer: [9; 32],
            host: user(1),
            device: device(1),
            buyer: user(2),
            bytes: gigabytes * GB,
            rent: Rent::Asked(5_000 * TOKEN),
            from_unix: from,
            until_unix: from + 2 * PERIOD,
            held: TOKEN,
            caution: 0,
            paid: 0,
            first: 0,
            said: Vec::new(),
            ahead: 2,
            renews: false,
            countries: Vec::new(),
            declined: false,
            turns: (0, 0),
            ended_by: None,
            owes: 0,
            instead: None,
            closed: false,
        }
    }

    /// Sabotages: pay again a lease nobody asked to go on; take the room
    /// before the time to bid is over.
    #[test]
    fn red_team_a_machine_goes_on_with_what_the_account_asked_and_nothing_else() {
        let mut once = lease(8, START);
        let ends = once.until_unix;
        let mut view = LedgerView {
            chain: [0; 32],
            terms: itsanas_ledger::Terms::rehearsed(device(3)),
            rates: itsanas_ledger::book::Rates::rehearsed(),
            tariff: None,
            totals: itsanas_ledger::book::Totals::default(),
            wallet: itsanas_ledger::book::Wallet::default(),
            offers: Vec::new(),
            leases: vec![([1; 32], once.clone())],
            wants: Vec::new(),
            moves: Vec::new(),
        };
        let buyer = (user(2), device(5));
        let last = ends - EXTENDS_WITHIN;
        assert_eq!(to_carry_on(&view, buyer, last), [], "nobody asked");
        once.renews = true;
        view.leases = vec![([1; 32], once)];
        assert_eq!(to_carry_on(&view, buyer, last - 1), []);
        let extend = Entry::Extend {
            lease: [1; 32],
            until_unix: ends,
        };
        assert_eq!(to_carry_on(&view, buyer, last), [extend]);
        assert_eq!(to_carry_on(&view, (user(1), device(1)), last), []);

        let wanted = Wanted {
            buyer: user(2),
            bytes: GB,
            periods: 1,
            ceiling: TOKEN,
            countries: Vec::new(),
            least_there: 0,
            renews: false,
            closes_unix: START,
            latest_unix: START,
            held: 0,
            best: Some(Best {
                host: user(1),
                device: device(1),
                offer: [9; 32],
                price: 1,
            }),
        };
        (view.leases, view.wants) = (Vec::new(), vec![([4; 32], wanted)]);
        let close = [Entry::Close { want: [4; 32] }];
        for (me, closes) in [
            (buyer, true),
            ((user(1), device(1)), true),
            ((user(1), device(7)), false),
            ((user(6), device(6)), false),
        ] {
            assert_eq!(to_carry_on(&view, me, START - 1), []);
            assert_eq!(to_carry_on(&view, me, START) == close, closes, "{me:?}");
        }
    }

    /// THE ATTACK: a host deletes what it was given, leaves its machine on, and
    /// is paid for the room itself. Sabotages: stay; leave a machine that is
    /// fine, or where this account is the host.
    #[test]
    fn red_team_a_buyer_leaves_the_machine_that_lost_what_it_was_given() {
        let mut leases = vec![([1; 32], lease(8, START))];
        let gone = |found: &DeviceId| *found == device(1);
        assert_eq!(to_leave(&leases, user(2), gone), [[1; 32]]);
        let none: [Hash; 0] = [];
        assert_eq!(to_leave(&leases, user(2), |_| false), none);
        assert_eq!(to_leave(&leases, user(1), gone), none);
        leases[0].1.ended_by = Some(user(2));
        assert_eq!(to_leave(&leases, user(2), gone), none, "twice");
    }

    /// Sabotages: settle before the coordinators had their time; settle twice;
    /// for another machine of the host.
    #[test]
    fn red_team_a_period_nobody_judged_is_settled_by_either_side() {
        let mut leases = vec![([1; 32], lease(8, START))];
        let (host, buyer) = ((user(1), device(1)), (user(2), device(5)));
        let late = START + PERIOD + GRACE;
        let settle = Entry::Settle {
            lease: [1; 32],
            period: 700,
        };
        for me in [host, buyer] {
            assert_eq!(overdue(&leases, me, late - 1), []);
            assert_eq!(overdue(&leases, me, late), std::slice::from_ref(&settle));
        }
        assert_eq!(overdue(&leases, (user(1), device(7)), late), []);
        leases[0].1.said.push(Said {
            period: 700,
            there: Some(900),
            paid: None,
        });
        assert_eq!(overdue(&leases, host, late), [settle]);
        leases[0].1.said[0].paid = Some(1);
        assert_eq!(overdue(&leases, host, late), []);
    }

    fn offered(host: u8, price: u64) -> OfferRow {
        OfferRow {
            id: [host; 32],
            offer: itsanas_ledger::book::Offered {
                host: user(host),
                device: device(host),
                bytes: 20 * GB,
                left: 10 * GB,
                price: Price::Asked(price * TOKEN),
                until_unix: START + 99 * PERIOD,
                open: true,
                failed: false,
            },
            place: itsanas_coord::protocol::PlaceRow {
                device: device(host),
                said: None,
                seen: None,
            },
            there: None,
            year: itsanas_coord::protocol::Year::default(),
            record: Record::default(),
        }
    }

    /// Sabotages: take it from the host that failed, or one that failed
    /// others; pay any price; take it where the buyer did not want it.
    #[test]
    fn red_team_a_lease_goes_on_with_the_cheapest_host_that_never_failed() {
        let mut lease = lease(8, START);
        lease.ahead = 1;
        let take = |offers: &[OfferRow], lease: &Lease| {
            elsewhere(offers, (&[1; 32], lease), None, START).map(|entry| match entry {
                Entry::Take {
                    offer,
                    instead: Some([1, ..]),
                    ..
                } => offer[0],
                other => panic!("{other:?}"),
            })
        };
        let mut offers = [1, 2, 3, 4, 5].map(|host| offered(host, 4_000 + u64::from(host)));
        offers[2].record.failed = 1;
        assert_eq!(take(&offers, &lease), Some(4));
        offers[3].offer.left = GB;
        assert_eq!(take(&offers, &lease), Some(5));
        offers[4].offer.until_unix = START + PERIOD - 1;
        assert_eq!(take(&offers, &lease), None);
        assert_eq!(
            take(&[offered(6, 6_249)], &lease),
            Some(6),
            "a quarter more"
        );
        assert_eq!(take(&[offered(6, 6_300)], &lease), None);
        assert_eq!(take(&[offered(6, 5_000)], &lease), Some(6));
        lease.countries = vec!["FR".parse().unwrap()];
        assert_eq!(
            take(&[offered(6, 5_000)], &lease),
            None,
            "it does not say where"
        );
    }

    #[test]
    fn red_team_rented_room_ends_with_its_lease_and_not_the_room_given() {
        let me = (user(1), device(1));
        let rented = Rented {
            id: [1; 32],
            host: user(1),
            device: device(1),
            buyer: user(2),
            bytes: 8 * GB,
            from: START,
            until: START + 100,
        };
        assert_eq!(
            Rented::parse(&format!(
                "{} {} {} {} {} {} {}",
                hex(&rented.id),
                rented.host.to_hex(),
                rented.device.to_hex(),
                rented.buyer.to_hex(),
                rented.bytes,
                rented.from,
                rented.until
            )),
            Some(rented)
        );
        let room = |given: Option<itsanas_net::Room>, now| {
            let mut all = BTreeMap::new();
            if let Some(given) = given {
                all.insert(user(2), (given, given.bytes));
            }
            let elsewhere = Rented {
                device: device(3),
                ..rented
            };
            add_rented(&mut all, &[rented, elsewhere], me, now);
            let (room, most) = all[&user(2)];
            (room.at(now), most)
        };
        assert_eq!(room(None, START), (8 * GB, 8 * GB));
        assert_eq!(room(None, START + 100), (0, 8 * GB));
        let free = itsanas_net::Room {
            bytes: GB,
            ..itsanas_net::Room::default()
        };
        assert_eq!(room(Some(free), START), (9 * GB, 9 * GB));
        assert_eq!(room(Some(free), START + 100), (GB, 9 * GB));
        let ended = itsanas_net::Room {
            until: START - 1,
            ..free
        };
        assert_eq!(room(Some(ended), START), (8 * GB, 9 * GB));
    }
}
