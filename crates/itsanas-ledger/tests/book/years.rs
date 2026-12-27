//! Two years of a small network: hosts that are always on, off at night, that
//! leave or that lose what they keep, and the house. What each earns is what
//! makes it worth staying, and what each buyer pays is the price of its room.

use std::fmt::Write as _;

use itsanas_ledger::book::{Lease, Record};

use super::*;

const MONTHS: u32 = 24;
const HOSTS: usize = 16;
const BUYERS: usize = 32;
/// The machines of the network's own, at the tariff.
const HOUSE: usize = HOSTS + BUYERS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    /// There 99 % of the time.
    Steady,
    /// There 60 % of the time.
    Evenings,
    /// Always there, and gone in the middle of its third month.
    Leaves,
    /// Always on, and its disk dies in the middle of its fifth month: the
    /// tests find it three days after.
    Loses,
}

const KINDS: [Host; 4] = [Host::Steady, Host::Evenings, Host::Leaves, Host::Loses];

impl Host {
    const fn there(self) -> u16 {
        match self {
            Self::Steady | Self::Leaves | Self::Loses => 990,
            Self::Evenings => 600,
        }
    }
}

struct Network {
    cashier: DeviceKeys,
    members: Vec<UserKeys>,
    terms: Terms,
    kept: Undone,
    nonce: u64,
    paid_in: u64,
    /// Offers, by who made them.
    offers: Vec<(usize, [u8; 32], Amount)>,
    leases: Vec<(usize, usize, [u8; 32])>,
    /// How many months each was paid for: a lease forgets its first ones.
    months: BTreeMap<[u8; 32], u8>,
    /// The leases that go on from another, elsewhere.
    moved: usize,
}

impl Network {
    fn new() -> Self {
        let cashier = DeviceKeys::from_seed(&SecretBytes::new([200; 32]));
        let member = |n: usize| {
            let mut seed = [1; 32];
            seed[0] = u8::try_from(n).unwrap();
            UserKeys::derive(&MasterSecret::from_bytes(seed))
        };
        Self {
            terms: Terms {
                rates: Rates { eur: PAR, usd: PAR },
                copies: 1,
                unbacked: u64::MAX,
                ..Terms::rehearsed(cashier.device_id())
            },
            cashier,
            members: (0..=HOUSE).map(member).collect(),
            kept: Undone::default(),
            nonce: 0,
            paid_in: 0,
            offers: Vec::new(),
            leases: Vec::new(),
            months: BTreeMap::new(),
            moved: 0,
        }
    }

    fn put(&mut self, signed: &SignedEntry, now: u64) -> Result<[u8; 32], BookError> {
        let done = Book {
            chain: CHAIN,
            terms: &self.terms,
            rows: &mut self.kept,
        }
        .apply(signed, now);
        self.kept.close(done.is_ok());
        done.map(|()| signed.id(&CHAIN))
    }

    fn say(&mut self, who: usize, entry: Entry, now: u64) -> Result<[u8; 32], BookError> {
        let signed = SignedEntry::member(&CHAIN, &self.members[who], entry);
        self.put(&signed, now)
    }

    fn cashier(&mut self, entry: Entry, now: u64) {
        let signed = SignedEntry::cashier(&CHAIN, &self.cashier, entry);
        self.put(&signed, now).unwrap();
    }

    fn read<T>(&mut self, look: impl FnOnce(&Book<'_, &mut Undone>) -> T) -> T {
        look(&Book {
            chain: CHAIN,
            terms: &self.terms,
            rows: &mut self.kept,
        })
    }

    fn offer(&mut self, who: usize, bytes: u64, price: Price) {
        self.nonce += 1;
        let entry = Entry::Offer {
            device: self.cashier.device_id(),
            bytes,
            price,
            until_unix: START + 40 * PERIOD,
            nonce: self.nonce,
        };
        let id = self.say(who, entry, START).unwrap();
        let price = match price {
            Price::Asked(price) => price,
            Price::House => 5 * KILO,
        };
        self.offers.push((who, id, price));
    }

    /// A buyer pays for what it wants and takes it of who costs least for the
    /// time it was seen there; the house is always there.
    fn rent(&mut self, buyer: usize, (bytes, from): (u64, Option<[u8; 32]>), now: u64) {
        let mut offers = self.offers.clone();
        offers.retain(|(host, _, _)| self.record(*host).failed == 0);
        offers.sort_by_key(|(host, id, price)| (price * 1000 / u64::from(there_of(*host)), *id));
        let cents = cost(whole(bytes, PERIOD), 6 * KILO) / TOKEN / 10 + 1;
        self.pay(buyer, cents, now);
        for (host, offer, _) in offers {
            self.nonce += 1;
            let take = Entry::Take {
                offers: vec![offer],
                bytes,
                periods: 1,
                most: Amount::MAX,
                renews: true,
                fit: Fit::default(),
                nonce: self.nonce,
            };
            let done = match from {
                None => self.say(buyer, take, now),
                Some(lease) => self.elsewhere(lease, offer, now),
            };
            if let Ok(id) = done {
                self.leases.push((host, buyer, id));
                self.months.insert(id, 1);
                self.moved += usize::from(from.is_some());
                return;
            }
        }
    }

    fn elsewhere(
        &mut self,
        lease: [u8; 32],
        offer: [u8; 32],
        now: u64,
    ) -> Result<[u8; 32], BookError> {
        let entry = Entry::Replace { lease, offer };
        let signed = SignedEntry::cashier(&CHAIN, &self.cashier, entry);
        self.put(&signed, now)
    }

    /// The last hour of a lease: the buyer pays the next month of the same room.
    fn go_on(&mut self, (_, buyer, id): (usize, usize, [u8; 32])) {
        let lease = self.lease(&id);
        let now = lease.until_unix - 3_600;
        let entry = Entry::Extend {
            lease: id,
            until_unix: lease.until_unix,
        };
        let cents = lease.rent.ahead(lease.bytes, 1) / TOKEN / 10 + 1;
        self.pay(buyer, cents, now);
        // One that went on elsewhere for the time paid costs what it does.
        let me = self.members[buyer].user_id();
        let yes = Entry::Renew {
            lease: id,
            on: true,
            agreed: lease.a_period(),
            turn: lease.turn(me),
        };
        self.say(buyer, yes, now).unwrap();
        self.say(buyer, entry, now).unwrap();
        *self.months.get_mut(&id).unwrap() += 1;
    }

    fn pay(&mut self, buyer: usize, cents: u64, now: u64) {
        self.nonce += 1;
        let deposit = Entry::Deposit {
            to: self.members[buyer].user_id(),
            currency: Currency::Eur,
            cents,
            reference: format!("n{}", self.nonce),
        };
        self.cashier(deposit, now);
        self.paid_in += cents;
    }

    /// What `lease` comes to for `period`, by the tests.
    fn settle(&mut self, (host, _, id): (usize, usize, [u8; 32]), period: u32) {
        let lease = self.lease(&id);
        if lease.closed
            || lease.said.iter().any(|said| said.period == period)
            || !lease.periods().contains(&period)
        {
            return;
        }
        let now = lease.span(period).0 + 60;
        let said = Entry::There {
            period,
            leases: vec![(id, there_of(host))],
        };
        self.cashier(said, now);
    }

    fn lease(&mut self, id: &[u8; 32]) -> Lease {
        self.read(|book| book.lease(id).unwrap().unwrap())
    }

    fn record(&mut self, who: usize) -> Record {
        let who = self.members[who].user_id();
        self.read(|book| book.record(who).unwrap())
    }

    fn has(&mut self, who: usize) -> Amount {
        let who = self.members[who].user_id();
        let wallet = self.read(|book| book.wallet(who).unwrap());
        wallet.free + wallet.held + wallet.caution
    }
}

const fn kind_of(host: usize) -> Option<Host> {
    if host < HOSTS {
        Some(KINDS[host % KINDS.len()])
    } else {
        None
    }
}

fn there_of(host: usize) -> u16 {
    kind_of(host).map_or(1000, Host::there)
}

/// What happens in the middle of the month that begins at `begins`: some hosts
/// leave, or the tests find that they lost what they kept.
fn halfway(network: &mut Network, begins: u64, kind: Host) {
    let of = |host: usize| kind_of(host) == Some(kind);
    let running = network.leases.clone();
    let now = begins + PERIOD / 2;
    let mut gone = Vec::new();
    for (host, _, lease) in running.into_iter().filter(|(host, _, _)| of(*host)) {
        if network.lease(&lease).closed {
            continue;
        }
        if kind == Host::Leaves {
            let end = Entry::End {
                lease,
                moves: false,
            };
            network.say(host, end, now).unwrap();
            network.settle((host, 0, lease), period_of(begins));
        } else {
            gone.push(lease);
        }
    }
    if kind == Host::Leaves {
        for (host, id, _) in network.offers.clone() {
            if of(host) {
                let _ = network.say(host, Entry::Withdraw { id }, now);
            }
        }
    } else {
        network.cashier(Entry::Failed { leases: gone }, now);
    }
}

/// Whoever has no room rents some, from where its last lease stopped if it was
/// left without.
fn seek(network: &mut Network, now: u64) {
    for buyer in HOSTS..HOUSE {
        let mut mine = network.leases.clone().into_iter();
        let last = mine.rfind(|(_, other, _)| *other == buyer);
        let last = last.map(|(_, _, id)| (id, network.lease(&id)));
        if last.as_ref().is_some_and(|(_, was)| now < was.until_unix) {
            continue;
        }
        let bytes = TB / 5 * (1 + buyer as u64 % 7);
        let from = last.filter(|(id, was)| {
            network
                .read(|book| book.sought(id, was, now).unwrap())
                .is_some()
        });
        let from = from.map(|(id, _)| id);
        network.rent(buyer, (bytes, from), now);
    }
}

/// One month: who has no room rents some, who leaves or fails does, what goes
/// on goes on, and all of it is settled.
fn month(network: &mut Network, month: u32) {
    let begins = START + u64::from(month) * PERIOD;
    seek(network, begins);
    if let Some(kind) = [(2, Host::Leaves), (4, Host::Loses)]
        .into_iter()
        .find_map(|(at, kind)| (at == month).then_some(kind))
    {
        halfway(network, begins, kind);
        seek(network, begins + PERIOD / 2);
    }
    let running = network.leases.clone();
    for lease in &running {
        let runs = network.lease(&lease.2);
        let last = begins + PERIOD;
        let more = runs.until_unix < last || month + 1 < MONTHS;
        if more && !runs.closed && runs.instead.is_none() && runs.until_unix <= last {
            network.go_on(*lease);
        }
    }
    for lease in running {
        network.settle(lease, period_of(begins));
    }
}

/// Two years of it, checked to the last thousandth of a token.
fn two_years() -> Network {
    let mut network = Network::new();
    for host in 0..HOSTS {
        // What it loses if it leaves: its price is under the usual one.
        network.pay(host, 5_000, START);
        // Who is there less asks less, or nobody would come.
        let asks = 3 * KILO + host as u64 / 4 * 200 * TOKEN;
        let price = asks * u64::from(there_of(host)) * 9 / 10_000;
        network.offer(host, 2 * TB, Price::Asked(price));
    }
    let tariff = Tariff {
        host: network.members[HOUSE].user_id(),
        bands: vec![Band {
            from: 0,
            price: 5 * KILO,
        }],
        year_off_per_mille: 0,
    };
    network.cashier(Entry::Tariff { tariff, turn: 0 }, START);
    network.offer(HOUSE, 40 * TB, Price::House);
    for at in 0..MONTHS {
        month(&mut network, at);
    }
    let totals = network.read(|book| book.totals().unwrap());
    let all: Amount = (0..=HOUSE).map(|who| network.has(who)).sum();
    assert_eq!(totals.supply, all + totals.pot + totals.backed);
    assert_eq!(totals.supply, network.paid_in * 10 * TOKEN);
    network
}

/// Over two years a host earns its price for the time it is there, one that
/// leaves or loses what it keeps earns no more and is known for it, and every
/// buyer it left has room elsewhere the same day, once. Sabotages: pay
/// whatever the tests found; leave a failed host its month.
#[test]
fn red_team_two_years_of_a_network_pay_who_is_there_and_nobody_else() {
    let mut network = two_years();
    let mut report = String::new();
    let mut paid = Vec::new();
    for kind in KINDS {
        let hosts = (0..HOSTS).filter(|host| kind_of(*host) == Some(kind));
        let had = hosts.map(|host| network.has(host)).sum::<Amount>() / TOKEN;
        let (mut had_paid, mut full) = (0, 0);
        for (host, _, id) in network.leases.clone() {
            if kind_of(host) == Some(kind) {
                let lease = network.lease(&id);
                had_paid += lease.paid;
                full += lease.rent.ahead(lease.bytes, network.months[&id]);
            }
        }
        paid.push(had_paid * 1000 / full);
        let _ = writeln!(
            report,
            "{kind:?}: {had} tokens, {} of 1000 of the price",
            paid.last().unwrap()
        );
    }
    let totals = network.read(|book| book.totals().unwrap());
    let house = network.has(HOUSE) / TOKEN;
    let _ = writeln!(
        report,
        "house {house}, commission {}, bought {}, moved {}",
        totals.pot / TOKEN,
        totals.supply / TOKEN,
        network.moved
    );
    println!("{report}");
    assert!((980..=990).contains(&paid[0]), "{report}");
    assert!((590..=600).contains(&paid[1]), "{report}");
    assert!(paid[2] < 900 && paid[3] < 900, "{report}");
    for host in 0..HOSTS {
        let known = network.record(host);
        let kind = kind_of(host).unwrap();
        assert_eq!(known.failed > 0, kind == Host::Loses, "{host}: {known:?}");
        let left = matches!(kind, Host::Leaves | Host::Loses);
        assert_eq!(known.left > 0, left, "{host}: {known:?}");
    }
    // Nobody rents twice, and nobody is left without.
    let mut open = BTreeMap::<usize, usize>::new();
    for (_, buyer, id) in network.leases.clone() {
        let long = network.lease(&id).until_unix >= START + u64::from(MONTHS) * PERIOD;
        *open.entry(buyer).or_default() += usize::from(long);
    }
    let one_each = open.len() == BUYERS && open.values().all(|n| *n == 1);
    assert!(one_each, "{open:?}");
    let once = network.leases.len() - BUYERS;
    assert!(network.moved > 0 && network.moved == once, "{report}");
}
