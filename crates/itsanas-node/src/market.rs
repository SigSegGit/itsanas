//! Room rented through the coordinators' ledger, on this node: what it says
//! of the account's leases, kept beside the room given by name
//! ([`crate::rooms`]), and what this machine says of each period in return.
//!
//! A lease is of one machine. That machine gives the buyer the room; the
//! buyer's machines keep copies there. After a period both say what was kept,
//! from the count each made by itself ([`crate::rooms::meter`]), and the
//! ledger pays the lesser.
//!
//! The ledger is the coordinator's word. A false one could make a machine give
//! room nobody paid for, never more than it offers to everybody.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use itsanas_coord::protocol::{LedgerView, MANY_VERSION, OfferRow, Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::book::{GRACE, Lease, Record, Rent, SO_FAR_TIMES, Wanted, period_of};
use itsanas_ledger::{Entry, Hash, SignedEntry};
use itsanas_store::PROBATION_CEILING;

pub use itsanas_ledger::Country;
pub use itsanas_ledger::book::{Amount, Currency, PERIOD};

use crate::coordinator::dial;
use crate::node::Node;
use crate::rooms::meter::{self, Count};
use crate::{NodeError, Result};

/// The file in the home, a [`Rented`] a line.
const LEASES: &str = "leases";

/// How long a buyer's machine that counted less than the host lets another of
/// the account, which may have seen more, speak first.
const LETS_ANOTHER_SPEAK: u64 = 2 * 86_400;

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

fn keep(home: &Path, view: Option<&LedgerView>) -> Result<()> {
    let mut text = String::new();
    for (id, lease) in view.into_iter().flat_map(|view| &view.leases) {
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
    let path = home.join(LEASES);
    if std::fs::read_to_string(&path).unwrap_or_default() != text {
        crate::files::replace_quick(&path, text)?;
    }
    Ok(())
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
    keep(&node.home, view.as_ref())?;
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

/// Read the account's leases, and say what this machine has to of the periods
/// that ended. On the hourly publication's connection.
///
/// # Errors
///
/// If the coordinator does not answer. An entry it refuses is said and left:
/// another machine of the account may have said it first.
pub fn refresh(node: &Node, client: &mut CoordClient, now: u64) -> Result<()> {
    let Some(view) = ledger(node, client)? else {
        return Ok(());
    };
    let me = (node.store.owner(), node.store.device_id());
    let counts = meter::counts(&node.home);
    let mut counted = to_say(&view.leases, &counts, me, now);
    // Before a lease is paid again: the ledger looks at both counts then.
    counted.extend(to_say_so_far(&view.leases, &counts, me, now));
    let lost = to_leave(&view.leases, me.0, |device| {
        // Hours of rounds, none passed: what it was given is gone.
        let record = node.store.reliability(device).unwrap_or_default();
        record.paused && record.consecutive_failures >= PROBATION_CEILING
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
    let mut due = to_carry_on(&view, me, now);
    due.retain(|entry| !matches!(entry, Entry::Extend { lease, .. } if lost.contains(lease)));
    due.extend(lost.into_iter().map(|lease| Entry::End { lease }));
    if counted.is_empty() && due.is_empty() {
        return Ok(());
    }
    for entry in counted.into_iter().chain(due) {
        if let Err(error) = say(node, client, &view.chain, entry) {
            println!("rented room: {error}");
        }
    }
    ledger(node, client)?;
    Ok(())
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

/// What `me` counted of the periods that run, each time it is a tenth of the
/// room more: neither side can say less at the end, and both see early that
/// they do not agree.
fn to_say_so_far(
    leases: &[(Hash, Lease)],
    counts: &[Count],
    me: (UserId, DeviceId),
    now: u64,
) -> Vec<Entry> {
    let mut out = Vec::new();
    for (id, lease) in leases {
        let hosting = lease.host == me.0;
        let by_use = matches!(lease.rent, Rent::ByUse(_));
        if lease.closed || !by_use || (hosting && lease.device != me.1) {
            continue;
        }
        let period = period_of(now);
        let (ends, lasts) = lease.span(period);
        if !lease.periods().contains(&period) || now >= ends {
            continue;
        }
        let Some(used) = share(leases, (id, lease), counts, period) else {
            continue;
        };
        // No more than the room until now, which the ledger refuses.
        let until_now = (lease.bytes >> 20).saturating_mul(now.saturating_sub(ends - lasts));
        let used = used.min(until_now);
        let said = lease.said.iter().find(|said| said.period == period);
        let said = said.map_or(0, |said| {
            if hosting {
                said.so_far.0
            } else {
                said.so_far.1
            }
        });
        if used >= said.saturating_add((lease.most(period) / SO_FAR_TIMES).max(1)) {
            out.push(Entry::SoFar {
                lease: *id,
                period,
                used,
            });
        }
    }
    out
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

/// What `me`, a machine of an account, has to say of `leases` at `now`, from
/// its own `counts`.
fn to_say(
    leases: &[(Hash, Lease)],
    counts: &[Count],
    me: (UserId, DeviceId),
    now: u64,
) -> Vec<Entry> {
    let mut out = Vec::new();
    for (id, lease) in leases.iter().filter(|(_, lease)| !lease.closed) {
        let hosting = lease.host == me.0;
        if hosting && lease.device != me.1 {
            continue;
        }
        for period in lease.periods() {
            let (ends, _) = lease.span(period);
            if now < ends {
                break;
            }
            let said = lease.said.iter().find(|said| said.period == period);
            if said.is_some_and(|said| said.paid.is_some()) {
                continue;
            }
            let overdue = now >= ends.saturating_add(GRACE);
            let (mine, theirs) = said.map_or((None, None), |said| {
                if hosting {
                    (said.host, said.buyer)
                } else {
                    (said.buyer, said.host)
                }
            });
            if mine.is_some() {
                // The other side had its time.
                if overdue {
                    out.push(Entry::Settle { lease: *id, period });
                }
                continue;
            }
            // A buyer's machine that is new, or was off, knows nothing: were it to
            // say so as a count, the host would not be paid.
            let counted = share(leases, (id, lease), counts, period);
            let Some(used) = counted.or(hosting.then_some(0)) else {
                // Nobody else may be left to end it.
                if overdue {
                    out.push(Entry::Settle { lease: *id, period });
                }
                continue;
            };
            let agrees = theirs.is_some_and(|theirs| used >= theirs / 100 * 95);
            if hosting || agrees || now >= ends.saturating_add(LETS_ANOTHER_SPEAK) {
                out.push(Entry::Count {
                    lease: *id,
                    period,
                    used,
                });
            }
        }
    }
    out
}

/// What of the count of `period` is `lease`'s: the two sides count what one
/// account keeps on one machine, and it fills its leases there from the first.
/// `None` when this machine counted nothing.
fn share(
    leases: &[(Hash, Lease)],
    (id, lease): (&Hash, &Lease),
    counts: &[Count],
    period: u32,
) -> Option<u64> {
    let of = |count: &&Count| {
        count.period == u64::from(period)
            && match count.device {
                None => count.account == lease.buyer,
                Some(device) => count.account == lease.host && device == lease.device,
            }
    };
    let mut left = counts.iter().find(of)?.used;
    let place = |(id, lease): (&Hash, &Lease)| (lease.from_unix, *id);
    let mut before: Vec<_> = leases
        .iter()
        .map(|(id, lease)| (id, lease))
        .filter(|(_, other)| (other.device, other.buyer) == (lease.device, lease.buyer))
        .filter(|(_, other)| other.periods().contains(&period))
        .filter(|other| place(*other) < place((id, lease)))
        .collect();
    before.sort_unstable_by_key(|other| Reverse(place(*other)));
    for (_, other) in before {
        left = left.saturating_sub(other.most(period));
    }
    Some(left.min(lease.most(period)))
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
            rent: Rent::ByUse(5_000 * TOKEN),
            from_unix: from,
            until_unix: from + 2 * PERIOD,
            held: TOKEN,
            caution: 0,
            paid: 0,
            first: 0,
            said: Vec::new(),
            ahead: 2,
            renews: false,
            declined: false,
            turns: (0, 0),
            ended_by: None,
            owes: 0,
            closed: false,
        }
    }

    /// Machine 1's count of what it kept for account 2: ten hours of `bytes`.
    fn ten_hours(home: &Path, bytes: u64) -> Vec<Count> {
        for hour in 0..=10 {
            let _ = meter::given(home, user(2), bytes, 0, START + hour * 3600);
        }
        meter::counts(home)
    }

    fn used(entries: &[Entry]) -> Vec<u64> {
        entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Count { used, .. } => Some(*used),
                _ => None,
            })
            .collect()
    }

    /// Sabotages: count for another machine of the account; say nothing once
    /// the other is overdue; count a period that is not over.
    #[test]
    fn red_team_a_host_counts_its_own_machine_once_a_period_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let counts = ten_hours(dir.path(), 4 * GB);
        let mut leases = vec![([1; 32], lease(8, START))];
        let me = (user(1), device(1));
        let ends = START + PERIOD;
        assert_eq!(to_say(&leases, &counts, me, ends - 1), []);
        let kept = ((4 * GB) >> 20) * 36_000;
        assert_eq!(used(&to_say(&leases, &counts, me, ends)), [kept]);
        assert_eq!(to_say(&leases, &counts, (user(1), device(7)), ends), []);

        leases[0].1.said.push(Said {
            period: 700,
            host: Some(kept),
            ..Said::default()
        });
        assert_eq!(to_say(&leases, &counts, me, ends), [], "said twice");
        let late = to_say(&leases, &counts, me, ends + GRACE);
        let settle = Entry::Settle {
            lease: [1; 32],
            period: 700,
        };
        assert_eq!(late, [settle]);
        leases[0].1.said[0].paid = Some(1);
        assert_eq!(to_say(&leases, &counts, me, ends + GRACE), []);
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

    /// Sabotages: say more than the room until now; say it each hour; for
    /// another machine of the host; of room paid by time.
    #[test]
    fn red_team_each_side_says_on_the_way_what_it_counted_a_tenth_at_a_time() {
        let of = |lease: &Lease, used: u64, me, now| {
            let dir = tempfile::tempdir().unwrap();
            let who = if me == (user(1), device(1)) {
                format!("{} -", user(2))
            } else {
                format!("{} {}", user(1), device(1))
            };
            let line = format!("{who} 700 {used} 0 - 0 {START}\n");
            std::fs::write(dir.path().join("room-meter"), line).unwrap();
            let counts = meter::counts(dir.path());
            assert_eq!(counts.len(), 1);
            let said = to_say_so_far(&[([1; 32], lease.clone())], &counts, me, now);
            said.into_iter()
                .map(|entry| match entry {
                    Entry::SoFar { used, period, .. } => (period, used),
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>()
        };
        let mut lease = lease(8, START);
        let most = lease.most(700);
        let half = START + PERIOD / 2;
        let (host, buyer) = ((user(1), device(1)), (user(2), device(5)));
        for me in [host, buyer] {
            assert_eq!(of(&lease, most / 4, me, half), [(700, most / 4)]);
            assert_eq!(of(&lease, most, me, half), [(700, most / 2)], "past now");
            assert_eq!(of(&lease, most / 11, me, half), []);
            assert_eq!(of(&lease, most / 4, me, START + 2 * PERIOD), []);
        }
        assert_eq!(of(&lease, most / 4, (user(1), device(7)), half), []);
        lease.said.push(Said {
            period: 700,
            so_far: (most / 5, 0),
            ..Said::default()
        });
        assert_eq!(of(&lease, most / 4, host, half), [], "hardly more");
        assert_eq!(of(&lease, most / 4, buyer, half), [(700, most / 4)]);
        lease.rent = Rent::Flat { price: 1, off: 0 };
        assert_eq!(of(&lease, most / 4, buyer, half), []);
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

    /// A phone that saw little of what the account keeps would settle the
    /// period for less than is owed. Sabotages: say it at once; say nothing was
    /// kept from a machine that never looked.
    #[test]
    fn a_buyers_machine_that_saw_less_lets_another_speak_first() {
        let mut leases = vec![([1; 32], lease(8, START))];
        let me = (user(2), device(5));
        let ends = START + PERIOD;
        let dir = tempfile::tempdir().unwrap();
        for hour in 0..=3 {
            let whose = (user(1), device(1));
            meter::taken(dir.path(), whose, (0, 0), START + hour * 3600, || {
                (GB, 1000)
            });
        }
        let counts = meter::counts(dir.path());
        let kept = counts[0].used;
        assert!(kept > 0);
        let late = ends + LETS_ANOTHER_SPEAK;
        assert_eq!(to_say(&leases, &counts, me, ends), []);
        assert_eq!(used(&to_say(&leases, &counts, me, late)), [kept]);
        assert_eq!(to_say(&leases, &[], me, late), [], "it knows nothing");
        let settle = Entry::Settle {
            lease: [1; 32],
            period: 700,
        };
        let gone = to_say(&leases, &[], me, ends + GRACE);
        assert_eq!(gone, [settle], "its money is held for ever");
        leases[0].1.said.push(Said {
            period: 700,
            host: Some(kept),
            ..Said::default()
        });
        let said = used(&to_say(&leases, &counts, me, ends));
        assert_eq!(said, [kept], "they agree");
        assert_eq!(to_say(&leases, &[], me, late), []);
        // A host that kept nothing says so.
        let host = (user(1), device(1));
        leases[0].1.said.clear();
        assert_eq!(used(&to_say(&leases, &[], host, ends)), [0]);
    }

    /// Sabotage: count the whole for each lease.
    #[test]
    fn red_team_two_leases_on_one_machine_share_one_count() {
        let dir = tempfile::tempdir().unwrap();
        let counts = ten_hours(dir.path(), 5 * GB);
        let kept = counts[0].used;
        let mut short = lease(1, START);
        short.until_unix = START + 18_000;
        let first = short.most(700);
        let leases = [([1; 32], short), ([2; 32], lease(8, START + 5))];
        let said = used(&to_say(
            &leases,
            &counts,
            (user(1), device(1)),
            START + PERIOD,
        ));
        assert_eq!(said, [first, kept - first]);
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
