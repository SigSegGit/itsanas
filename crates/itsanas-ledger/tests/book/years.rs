//! Two years of a small network: hosts that are always on, off at night, that
//! leave or that lie, buyers that count nothing, and the house. What each
//! earns is what makes it worth being honest, or not.

use std::fmt::Write as _;

use itsanas_ledger::book::Lease;

use super::*;

const MONTHS: u32 = 24;
const HOSTS: usize = 16;
const BUYERS: usize = 32;
/// The machines of the network's own, at the tariff.
const HOUSE: usize = HOSTS + BUYERS;

/// Rows that can be put back as they were: an entry refused changes nothing.
#[derive(Debug, Default)]
struct Undone {
    rows: Rows,
    before: Vec<(Vec<u8>, Option<Vec<u8>>)>,
}

impl itsanas_ledger::book::Rows for &mut Undone {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, BookError> {
        Ok(self.rows.get(key).cloned())
    }

    fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), BookError> {
        let was = self.rows.insert(key.to_vec(), value.to_vec());
        self.before.push((key.to_vec(), was));
        Ok(())
    }

    fn remove(&mut self, key: &[u8]) -> Result<(), BookError> {
        let was = self.rows.remove(key);
        self.before.push((key.to_vec(), was));
        Ok(())
    }

    fn first(&self, prefix: &[u8]) -> Result<Option<Vec<u8>>, BookError> {
        itsanas_ledger::book::Rows::first(&self.rows, prefix)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Host {
    /// There 99 % of the time.
    Steady,
    /// There 60 % of the time.
    Evenings,
    /// Always there, and gone in the middle of its third month.
    Leaves,
    /// There 60 % of the time, and counts the room full all along.
    Lies,
}

const KINDS: [Host; 4] = [Host::Steady, Host::Evenings, Host::Leaves, Host::Lies];

impl Host {
    const fn there(self) -> u16 {
        match self {
            Self::Steady | Self::Leaves => 990,
            Self::Evenings | Self::Lies => 600,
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
    /// Whether those who lie do.
    lies: bool,
}

impl Network {
    fn new(lies: bool) -> Self {
        let cashier = DeviceKeys::from_seed(&SecretBytes::new([200; 32]));
        let member = |n: usize| {
            let mut seed = [1; 32];
            seed[0] = u8::try_from(n).unwrap();
            UserKeys::derive(&MasterSecret::from_bytes(seed))
        };
        Self {
            terms: Terms {
                rates: Rates { eur: PAR, usd: PAR },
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
            lies,
        }
    }

    fn put(&mut self, signed: &SignedEntry, now: u64) -> Result<[u8; 32], BookError> {
        let done = Book {
            chain: CHAIN,
            terms: &self.terms,
            rows: &mut self.kept,
        }
        .apply(signed, now);
        let before = std::mem::take(&mut self.kept.before);
        if done.is_err() {
            for (key, was) in before.into_iter().rev() {
                match was {
                    Some(value) => self.kept.rows.insert(key, value),
                    None => self.kept.rows.remove(&key),
                };
            }
        }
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
            Price::ByUse(price) => price,
            Price::House => 5 * KILO,
        };
        self.offers.push((who, id, price));
    }

    /// A buyer pays for what it wants and takes it of who costs least for the
    /// time it was seen there; the house is always there.
    fn rent(&mut self, buyer: usize, bytes: u64, now: u64) {
        let mut offers = self.offers.clone();
        offers.sort_by_key(|(host, id, price)| (price * 1000 / u64::from(there_of(*host)), *id));
        let cents = cost(whole(bytes, PERIOD), 6 * KILO) / TOKEN / 10 + 1;
        self.pay(buyer, cents, now);
        for (host, offer, _) in offers {
            self.nonce += 1;
            let take = Entry::Take {
                offer,
                bytes,
                periods: 1,
                most: Amount::MAX,
                renews: true,
                nonce: self.nonce,
            };
            if let Ok(id) = self.say(buyer, take, now) {
                self.leases.push((host, buyer, id));
                self.months.insert(id, 1);
                return;
            }
        }
    }

    /// What the host and the buyer of a lease each count, when `most` is all
    /// of the room.
    fn counted(&self, host: usize, buyer: usize, most: u64) -> [(usize, u64); 2] {
        let kept = most / 1000 * u64::from(there_of(host)) / 10 * 7;
        let host_says = match kind_of(host) {
            Some(Host::Lies) if self.lies => most,
            _ => kept,
        };
        let stingy = self.lies && is_stingy(buyer);
        [(host, host_says), (buyer, if stingy { 0 } else { kept })]
    }

    /// The last hour of a lease: each says what it counted, and the buyer pays
    /// the next month of the same room, if the ledger lets them.
    fn go_on(&mut self, (host, buyer, id): (usize, usize, [u8; 32])) {
        let lease = self.lease(&id);
        let now = lease.until_unix - 3_600;
        let period = period_of(now);
        let until_now = whole(lease.bytes, PERIOD - 3_600);
        for (who, used) in self.counted(host, buyer, until_now) {
            if used > 0 && host != HOUSE {
                let entry = Entry::SoFar {
                    lease: id,
                    period,
                    used,
                };
                self.say(who, entry, now).unwrap();
            }
        }
        let entry = Entry::Extend {
            lease: id,
            until_unix: lease.until_unix,
        };
        let cents = lease.rent.ahead(lease.bytes, 1) / TOKEN / 10 + 1;
        self.pay(buyer, cents, now);
        if self.say(buyer, entry, now).is_ok() {
            *self.months.get_mut(&id).unwrap() += 1;
        }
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

    /// What `lease` comes to for `period`, by its two sides and the probes.
    fn settle(&mut self, (host, buyer, id): (usize, usize, [u8; 32]), period: u32) {
        let lease = self.lease(&id);
        if lease.closed || !lease.periods().contains(&period) {
            return;
        }
        let now = lease.span(period).0 + 60;
        for (who, used) in self.counted(host, buyer, lease.most(period)) {
            let count = Entry::Count {
                lease: id,
                period,
                used,
            };
            self.say(who, count, now).unwrap();
        }
        let said = Entry::There {
            period,
            leases: vec![(id, there_of(host))],
        };
        self.cashier(said, now);
    }

    fn lease(&mut self, id: &[u8; 32]) -> Lease {
        self.read(|book| book.lease(id).unwrap().unwrap())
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

/// One buyer in four says it kept nothing, whatever it kept.
const fn is_stingy(buyer: usize) -> bool {
    buyer.is_multiple_of(4)
}

/// One month: what goes on goes on, who has no room rents some, who leaves
/// leaves, and all of it is settled.
fn month(network: &mut Network, month: u32) {
    let begins = START + u64::from(month) * PERIOD;
    for buyer in HOSTS..HOUSE {
        let mine = network.leases.clone().into_iter();
        let mine: Vec<_> = mine.filter(|(_, other, _)| *other == buyer).collect();
        let runs = |network: &mut Network| {
            let mut mine = mine.iter();
            mine.any(|(_, _, id)| begins < network.lease(id).until_unix)
        };
        if !runs(network) {
            let bytes = TB / 5 * (1 + buyer as u64 % 7);
            network.rent(buyer, bytes, begins);
        }
    }
    let running = network.leases.clone();
    if month == 2 {
        for &(host, _, lease) in &running {
            if kind_of(host) == Some(Host::Leaves) {
                let _ = network.say(host, Entry::End { lease }, begins + PERIOD / 2);
            }
        }
        let offers = network.offers.clone();
        for (host, id, _) in offers {
            if kind_of(host) == Some(Host::Leaves) {
                let gone = Entry::Withdraw { id };
                network.say(host, gone, begins + PERIOD / 2).unwrap();
            }
        }
        network
            .offers
            .retain(|(host, _, _)| kind_of(*host) != Some(Host::Leaves));
    }
    if month + 1 < MONTHS {
        for lease in &running {
            let runs = network.lease(&lease.2);
            if runs.until_unix == begins + PERIOD && runs.ended_by.is_none() {
                network.go_on(*lease);
            }
        }
    }
    for lease in running {
        network.settle(lease, period_of(begins));
    }
}

/// Two years of it, checked to the last thousandth of a token.
fn two_years(lies: bool) -> Network {
    let mut network = Network::new(lies);
    for host in 0..HOSTS {
        // Who is there less asks less, or nobody would come.
        let asks = 3 * KILO + host as u64 / 4 * 200 * TOKEN;
        let price = asks * u64::from(there_of(host)) * 9 / 10_000;
        network.offer(host, 2 * TB, Price::ByUse(price));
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
    assert_eq!(totals.supply, all + totals.pot);
    assert_eq!(totals.supply, network.paid_in * 10 * TOKEN);
    network
}

/// The months the leases of some lasted, on average, in tenths.
fn lasted(network: &mut Network, whose: impl Fn(usize, usize) -> bool) -> usize {
    let mut months = Vec::new();
    for (host, buyer, id) in network.leases.clone() {
        if whose(host, buyer) {
            months.push(usize::from(network.months[&id]));
        }
    }
    assert!(!months.is_empty());
    months.iter().sum::<usize>() * 10 / months.len()
}

/// Of a thousand of what the leases of some hosts come to when full, what was
/// paid.
fn paid_of_full(network: &mut Network, whose: impl Fn(usize, usize) -> bool) -> u64 {
    let (mut paid, mut full) = (0, 0);
    for (host, buyer, id) in network.leases.clone() {
        let lease = network.lease(&id);
        if lease.closed && host != HOUSE && whose(host, buyer) {
            let months = network.months[&id];
            paid += lease.paid;
            full += lease.rent.ahead(lease.bytes, months);
        }
    }
    assert!(full > 0);
    paid * 1000 / full
}

/// THE ATTACKS, over two years: hosts that are half there, that leave, that
/// count more than they kept, buyers that count nothing. A host gains nothing
/// by its lies, a buyer still pays for the room it had set apart, and who
/// leaves is known for it. Sabotages: pay by the host's count; leave the room
/// itself out of the price.
#[test]
fn red_team_two_years_of_a_network_pay_who_is_there_and_nobody_else() {
    let (mut honest, mut lying) = (two_years(false), two_years(true));
    let mut report = String::new();
    for kind in KINDS {
        let is = |host| kind_of(host) == Some(kind);
        let had = [&mut honest, &mut lying].map(|network| {
            let hosts = (0..HOSTS).filter(|host| is(*host));
            hosts.map(|host| network.has(host)).sum::<Amount>() / TOKEN
        });
        let paid = [&mut honest, &mut lying]
            .map(|network| paid_of_full(network, |host, buyer| is(host) && !is_stingy(buyer)));
        let _ = writeln!(
            report,
            "{kind:?}: {had:?} tokens, {paid:?} of 1000 of the price"
        );
        // Whether they lie or not, with buyers that do not.
        assert!(paid[1] <= paid[0], "{report}");
    }
    for network in [&mut honest, &mut lying] {
        let stingy = paid_of_full(network, |host, buyer| {
            kind_of(host) == Some(Host::Steady) && is_stingy(buyer)
        });
        let totals = network.read(|book| book.totals().unwrap());
        let house = network.has(HOUSE) / TOKEN;
        let _ = writeln!(
            report,
            "those who count nothing {stingy} of 1000, house {house}, commission {}, bought {}",
            totals.pot / TOKEN,
            totals.supply / TOKEN
        );
        assert!(stingy >= 490, "room for nothing: {report}");
    }
    let steady = |host: usize| host == HOUSE || kind_of(host) == Some(Host::Steady);
    let [fair, stingy, liars] = [
        lasted(&mut lying, |host, buyer| steady(host) && !is_stingy(buyer)),
        lasted(&mut lying, |host, buyer| host != HOUSE && is_stingy(buyer)),
        lasted(&mut lying, |host, _| kind_of(host) == Some(Host::Lies)),
    ];
    let _ = writeln!(report, "tenths of months: {fair}, {stingy}, {liars}");
    println!("{report}");
    // Who does not own to what is kept moves all of it, every month.
    assert!(fair >= 200, "{report}");
    assert_eq!([stingy, liars], [10, 10], "{report}");
    let known = |network: &mut Network, who: usize| {
        let who = network.members[who].user_id();
        network.read(|book| book.record(who).unwrap())
    };
    let left = known(&mut honest, 2);
    assert!(left.left > 0 && left.kept > 0, "{left:?}");
    assert_eq!(known(&mut honest, 3).disputed, 0);
    assert!(known(&mut lying, 3).disputed > 0);
    let steady = known(&mut honest, 0);
    assert_eq!(steady.left, 0, "{steady:?}");
}
