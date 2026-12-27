//! What the cashier does by itself for a rent whose buyer is away.

use itsanas_ledger::book::{Amount, Band, Currency, Fit, Lease, PERIOD, Price, TOKEN, Tariff};

use super::*;
use crate::claim::Presence;
use crate::many::keeping::to_keep;

const GB: u64 = 1_000_000_000;

/// Members 1 to 5 host on machines 11 to 15, member 6 rents. The house is
/// member 5, at 5 000 tokens for both copies of a terabyte.
struct Rented {
    site: Alone,
    chain: Hash,
    offers: Vec<Hash>,
    nonce: u64,
}

impl Rented {
    fn new() -> Self {
        let site = Alone::new(&[device(1)], Trust::OneOperator);
        for (who, name) in (1..).zip(["ana", "bo", "cleo", "dan", "eve", "flo"]) {
            let who_is = user(who);
            site.add(NOW, &[register(&who_is, name)]);
            site.add(NOW, &[enrol(&who_is, &device(10 + who))]);
        }
        let chain = site.directory.chain().unwrap().unwrap().id;
        let mut out = Self {
            site,
            chain,
            offers: Vec::new(),
            nonce: 0,
        };
        for who in 1..7 {
            out.nonce += 1;
            let entry = Entry::Deposit {
                to: user(who).user_id(),
                currency: Currency::Eur,
                cents: 10_000,
                reference: format!("p{who}"),
            };
            out.cashier(NOW, entry);
        }
        let tariff = Tariff {
            host: user(5).user_id(),
            bands: vec![Band {
                from: 0,
                price: 5_000 * TOKEN,
            }],
            year_off_per_mille: 0,
        };
        out.cashier(NOW, Entry::Tariff { tariff, turn: 0 });
        for (who, price) in (1..).zip([1_000, 1_100, 2_400, 2_500]) {
            let offer = Entry::Offer {
                device: device(10 + who).device_id(),
                bytes: 100 * GB,
                price: Price::Asked(price * TOKEN),
                until_unix: NOW + 40 * PERIOD,
                nonce: 1,
            };
            let id = out.member(NOW, who, offer);
            out.offers.push(id);
        }
        out.are_on(NOW);
        out
    }

    /// Every machine but those of the buyer says where it is.
    fn are_on(&self, now: u64) {
        for who in 1..6 {
            let machine = device(10 + who);
            let presence = Presence {
                device: machine.device_id(),
                address: format!("203.0.113.{who}:9"),
                at_unix: now,
                head: 0,
            };
            let signed = presence.sign(&machine);
            self.site.directory.announce(&signed, now).unwrap();
        }
    }

    fn member(&self, at: u64, who: u8, entry: Entry) -> Hash {
        let signed = SignedEntry::member(&self.chain, &user(who), entry);
        let id = signed.id(&self.chain);
        self.site.add(at, &[Fact::Book(Box::new(signed))]);
        id
    }

    fn cashier(&self, at: u64, entry: Entry) {
        let signed = SignedEntry::cashier(&self.chain, &self.site.keys, entry);
        self.site.add(at, &[Fact::Book(Box::new(signed))]);
    }

    fn rent(&self, fit: Fit) -> Hash {
        let take = Entry::Take {
            offers: self.offers[..2].to_vec(),
            bytes: 10 * GB,
            periods: 2,
            most: Amount::MAX,
            renews: true,
            fit,
            nonce: 1,
        };
        self.member(NOW, 6, take)
    }

    /// What it would do at `now`, done.
    fn keeps(&self, now: u64) -> Vec<Entry> {
        let chain = self.site.directory.chain().unwrap().unwrap();
        let entries = to_keep(&self.site.directory, &chain, now).unwrap();
        for entry in &entries {
            self.cashier(now, entry.clone());
        }
        entries
    }

    fn copies(&self, now: u64) -> Vec<Lease> {
        let chain = self.site.directory.chain().unwrap().unwrap();
        let book = self.site.directory.book(&chain).unwrap();
        let wallet = book.wallet(user(6).user_id()).unwrap();
        let all = wallet.leases.iter();
        let all = all.map(|id| book.lease(id).unwrap().unwrap());
        all.filter(|lease| now < lease.until_unix).collect()
    }
}

/// THE ATTACK: a host leaves while its buyer is away with every machine off.
/// The copy goes on all the same, on the cheapest machine there is for it that
/// is no other's twin, to the day that was paid, and the buyer pays nothing;
/// and the rent goes on at its end. Sabotages: wait for the buyer; take any
/// machine; do it twice.
#[test]
fn red_team_a_rent_is_looked_after_while_its_buyer_is_away() {
    let rented = Rented::new();
    let id = rented.rent(Fit::default());
    assert_eq!(rented.keeps(NOW + 60), [], "nothing is to be done");
    let free = || {
        let chain = rented.site.directory.chain().unwrap().unwrap();
        let book = rented.site.directory.book(&chain).unwrap();
        book.wallet(user(6).user_id()).unwrap().free
    };
    let left = NOW + 86_400;
    let paid = free();
    let end = Entry::End {
        lease: id,
        moves: false,
    };
    rented.member(left, 1, end);
    rented.are_on(left);
    let replace = Entry::Replace {
        lease: id,
        offer: rented.offers[2],
    };
    assert_eq!(rented.keeps(left), [replace]);
    assert_eq!(rented.keeps(left), [], "done twice");
    let copies = rented.copies(left);
    assert_eq!(copies.len(), 2);
    assert!(copies.iter().all(|it| it.agreed_end == NOW + 2 * PERIOD));
    assert!(free() >= paid, "it was charged for it");

    // The dearer one is past what was agreed to: the other goes on alone, and
    // the day its twin is gone, one within the price would be looked for.
    let last = NOW + 2 * PERIOD - 86_400;
    rented.are_on(last);
    let went_on = rented.keeps(last);
    assert!(matches!(went_on[..], [Entry::Extend { .. }]), "{went_on:?}");
    assert_eq!(rented.copies(NOW + 2 * PERIOD).len(), 1);
    assert_eq!(rented.keeps(last), [], "at any price");
}

/// A copy that has to be where no other is goes nowhere else, and what was put
/// aside for it is given back once its time is over. Sabotages: forget what
/// was asked of its machine; look for it for ever.
#[test]
fn red_team_a_copy_goes_nowhere_it_was_not_to_be() {
    let rented = Rented::new();
    let id = rented.rent(Fit {
        least_there: 900,
        ..Fit::default()
    });
    let left = NOW + 86_400;
    let end = Entry::End {
        lease: id,
        moves: false,
    };
    rented.member(left, 1, end);
    rented.are_on(left);
    assert_eq!(rented.keeps(left), [], "on a machine nobody measured");
    let over = NOW + 2 * PERIOD;
    let leases = vec![id];
    assert!(rented.keeps(over).contains(&Entry::Lapse { leases }));
}

/// THE ATTACK: offers of next to nothing, with nothing behind them, or a claim
/// to be where the honest machines are, fill the list everybody chooses from.
/// Sabotages: list what stands on nothing; count a machine where it says it is.
#[test]
fn red_team_no_offer_hides_those_of_honest_hosts() {
    let rented = Rented::new();
    let listed = || {
        let rows = rented.site.directory.offers(NOW).unwrap();
        let mut ids: Vec<_> = rows.into_iter().map(|row| row.id).collect();
        ids.sort_unstable();
        ids
    };
    let mut honest = rented.offers.clone();
    honest.sort_unstable();
    assert_eq!(listed(), honest);
    // Seven has no tokens; all it has it says, and says it is where others are.
    let seven = user(7);
    rented.site.add(NOW, &[register(&seven, "gil")]);
    rented.site.add(NOW, &[enrol(&seven, &device(17))]);
    let presence = Presence {
        device: device(17).device_id(),
        address: "203.0.113.1:9,203.0.113.2:9,203.0.113.3:9,203.0.113.4:9".to_owned(),
        at_unix: NOW,
        head: 0,
    };
    let signed = presence.sign(&device(17));
    rented.site.directory.announce(&signed, NOW).unwrap();
    let offers = |price, nonces: std::ops::Range<u64>| {
        for nonce in nonces {
            let offer = Entry::Offer {
                device: device(17).device_id(),
                bytes: GB,
                price: Price::Asked(price),
                until_unix: NOW + 40 * PERIOD,
                nonce,
            };
            rented.member(NOW, 7, offer);
        }
    };
    offers(TOKEN, 0..20);
    assert_eq!(listed(), honest, "on its word alone");
    let deposit = Entry::Deposit {
        to: seven.user_id(),
        currency: Currency::Eur,
        cents: 10_000,
        reference: "p7".to_owned(),
    };
    rented.cashier(NOW, deposit);
    let all = listed();
    assert!(
        honest.iter().all(|id| all.contains(id)),
        "hidden by a claim"
    );
}

/// A machine of somebody cut off keeps nothing new, and nothing goes on with
/// it: another has the copy. Sabotage: ask it of members alone.
#[test]
fn red_team_nothing_goes_on_with_somebody_cut_off() {
    let rented = Rented::new();
    let id = rented.rent(Fit::default());
    let last = NOW + 2 * PERIOD - 86_400;
    rented.are_on(last);
    let what = crate::many::fact::What::Suspend(user(1).user_id());
    let order = Order { serial: 0, what }.sign(&rented.chain, &device(1));
    rented.site.add(last, &[Fact::Order(Box::new(order))]);
    let extend = Entry::Extend {
        lease: id,
        until_unix: NOW + 2 * PERIOD,
    };
    let chain = rented.site.directory.chain().unwrap().unwrap();
    let signed = SignedEntry::cashier(&rented.chain, &rented.site.keys, extend);
    let said = rented.site.directory.would_book(&chain, &signed, last);
    assert!(said.is_err(), "it goes on with a host cut off");
    for entry in rented.keeps(last) {
        assert!(!matches!(entry, Entry::Extend { lease, .. } if lease == id));
    }
    // Nor by its twin's going on.
    let after = rented.copies(NOW + 2 * PERIOD);
    let hosts: Vec<_> = after.iter().map(|lease| lease.host).collect();
    assert_eq!(hosts, [user(2).user_id()], "a year more with it");
}

/// What stood behind an offer was shown rounded down: all of it for a year, or
/// nearly all it could bear, could be had of nobody. Sabotage: round what is
/// enough.
#[test]
fn red_team_all_of_an_offer_can_be_chosen_for_as_long_as_there_is() {
    let rented = Rented::new();
    let chain = rented.site.directory.chain().unwrap().unwrap();
    let book = rented.site.directory.book(&chain).unwrap();
    let tariff = book.tariff().unwrap();
    let offers = rented.site.directory.offers(NOW).unwrap();
    let fit = Fit::default();
    let sought = crate::choosing::Sought {
        me: user(6).user_id(),
        bytes: 100 * GB,
        periods: 12,
        copies: 2,
        fit: &fit,
        terms: &chain.terms,
        tariff: tariff.as_ref(),
        within: None,
        with: None,
        but: None,
        beside: &[],
        now: NOW,
    };
    let chosen = crate::choosing::choose(&offers, &sought).expect("nobody");
    let mut names = chosen.names();
    names.sort_unstable();
    let mut cheapest = rented.offers[..2].to_vec();
    cheapest.sort_unstable();
    assert_eq!(names, cheapest);
}

/// THE ATTACK: bid first from every address, or country, at the most there is:
/// nobody else there may ask less, and the price stays. Sabotage: keep a bid
/// apart from the one it takes the place of.
#[test]
fn red_team_who_bids_first_keeps_no_neighbour_from_asking_less() {
    let rented = Rented::new();
    for (who, ip) in [(1, "9.9.9.9"), (2, "8.8.8.8"), (3, "8.8.8.8")] {
        let machine = device(10 + who).device_id();
        let ip = ip.parse().unwrap();
        rented.site.directory.note_network(machine, ip).unwrap();
    }
    let want = Entry::Want {
        copies: 2,
        bytes: 10 * GB,
        periods: 1,
        ceiling: 5_000 * TOKEN,
        fit: Fit::default(),
        closes_unix: NOW + 86_400,
        renews: false,
        nonce: 1,
    };
    let want = rented.member(NOW, 6, want);
    let bid = |who: u8, price: Amount, instead: Option<u8>| Entry::Bid {
        want,
        offer: rented.offers[usize::from(who) - 1],
        price: price * TOKEN,
        instead: instead.map(|who| user(who).user_id()),
    };
    let taken = |who: u8, price, instead| {
        let chain = rented.site.directory.chain().unwrap().unwrap();
        let entry = bid(who, price, instead);
        let signed = SignedEntry::member(&rented.chain, &user(who), entry);
        rented.site.directory.would_book(&chain, &signed, NOW + 60)
    };
    rented.member(NOW, 2, bid(2, 4_900, None));
    assert!(taken(3, 2_500, None).is_err(), "two copies at one address");
    assert!(taken(3, 2_500, Some(2)).is_ok(), "the first there");
    assert!(
        taken(3, 4_890, Some(2)).is_err(),
        "for next to nothing less"
    );
    rented.member(NOW, 1, bid(1, 5_000, None));
    assert!(taken(3, 2_500, None).is_err(), "beside the one it is near");
    assert!(
        taken(3, 2_500, Some(2)).is_ok(),
        "one just under the dearest"
    );
}
