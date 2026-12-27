//! Which machines a rent goes to. A person says how much, once: this finds as
//! many machines as there are to be copies, each with somebody else and behind
//! another address, for the least all of them cost. The cashier finds where a
//! lost copy goes the same way.

use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::book::{Amount, Fit, Lease, PERIOD, Price, Rent, Tariff, stake};
use itsanas_ledger::{Country, Hash, Terms};

use crate::protocol::{OfferRow, PlaceRow, Spot};

/// What a machine nobody has probed enough yet is taken to be there, among
/// others: worse than most, so that they come first, and not last.
pub const THERE_UNKNOWN: u16 = 800;

/// Offers put together, the cheapest first: every way four of them go together
/// is looked at.
const LOOKED_AT: usize = 24;

/// The room looked for.
#[derive(Clone, Copy, Debug)]
pub struct Sought<'a> {
    pub me: UserId,
    /// In each place.
    pub bytes: u64,
    pub periods: u8,
    pub copies: u8,
    pub fit: &'a Fit,
    pub terms: &'a Terms,
    pub tariff: Option<&'a Tariff>,
    /// For so long, when not for `periods`, and for that much at most.
    pub within: Option<(u64, Amount)>,
    /// An offer that is to be among them.
    pub with: Option<Hash>,
    /// The member and the machine the copy leaves.
    pub but: Option<(UserId, DeviceId)>,
    /// Where copies of the same already are.
    pub beside: &'a [(&'a Lease, Option<&'a Spot>)],
    pub now: u64,
}

/// The offers a rent takes, and what each costs.
#[derive(Clone, Debug)]
pub struct Chosen<'a> {
    pub places: Vec<(&'a OfferRow, Amount)>,
}

impl Chosen<'_> {
    #[must_use]
    pub fn total(&self) -> Amount {
        let costs = self.places.iter().map(|(_, cost)| *cost);
        costs.fold(0, Amount::saturating_add)
    }

    #[must_use]
    pub fn names(&self) -> Vec<Hash> {
        self.places.iter().map(|(row, _)| row.id).collect()
    }
}

/// What may be lost together with another.
#[derive(Clone, Debug)]
struct Where {
    host: UserId,
    device: DeviceId,
    house: bool,
    networks: Vec<[u8; 8]>,
    country: Option<Country>,
}

impl Where {
    fn of(row: &OfferRow, now: u64) -> Self {
        Self {
            host: row.offer.host,
            device: row.offer.device,
            house: row.offer.price == Price::House,
            networks: row.networks.clone(),
            country: country_of(row, now),
        }
    }

    fn of_lease((lease, spot): &(&Lease, Option<&Spot>), now: u64) -> Self {
        Self {
            host: lease.host,
            device: lease.device,
            house: matches!(lease.rent, Rent::Flat { .. }),
            networks: spot.map_or_else(Vec::new, |spot| spot.networks.clone()),
            country: spot.and_then(|spot| said_by(&spot.place, lease.device, now)),
        }
    }

    fn shares_a_home(&self, other: &Self) -> bool {
        self.networks.iter().any(|it| other.networks.contains(it))
    }

    /// Whether a copy on each is two copies. The house keeps two on two of its
    /// machines.
    fn is_apart(&self, other: &Self, countries: bool) -> bool {
        let known = self.country.is_some() && other.country.is_some();
        (self.host != other.host || (self.house && other.house))
            && self.device != other.device
            && !self.shares_a_home(other)
            && (!countries || (known && self.country != other.country))
    }
}

fn said_by(place: &PlaceRow, device: DeviceId, now: u64) -> Option<Country> {
    (place.device == device)
        .then(|| place.country(now))
        .flatten()
}

/// Where the machine of an offer says it is, by its own signature.
#[must_use]
pub fn country_of(row: &OfferRow, now: u64) -> Option<Country> {
    said_by(&row.place, row.offer.device, now)
}

/// Whether a machine that says it is in `said`, and is seen in `seen`, is where
/// `fit` wants it.
fn is_placed(fit: &Fit, said: Option<Country>, seen: Option<Country>) -> bool {
    let within = |country| fit.countries.is_empty() || fit.countries.contains(&country);
    if fit.countries.is_empty() && !fit.apart {
        return true;
    }
    said.is_some_and(within) && seen.is_none_or(within)
}

/// What `row` costs for all the time `sought`, if it will do.
fn cost(row: &OfferRow, sought: &Sought<'_>) -> Option<Amount> {
    let (bytes, offer) = (sought.bytes, &row.offer);
    let paid = sought
        .now
        .saturating_add(u64::from(sought.periods) * PERIOD);
    let ends = sought.within.map_or(paid, |(until, _)| until);
    let least = sought.fit.least_there;
    // Of the house, one machine is not another: its offer is off the list.
    let house = offer.price == Price::House;
    let leaves = sought
        .but
        .is_some_and(|(host, device)| host == offer.host && !(house && device != offer.device));
    let fits = offer.open
        && offer.left >= bytes
        && offer.until_unix >= ends
        && offer.host != sought.me
        && !leaves
        && (house || row.record.failed == 0)
        && (least == 0 || row.there.is_some_and(|there| there >= least))
        && is_placed(sought.fit, country_of(row, sought.now), row.place.seen);
    let place = |periods| {
        let tariff = sought.tariff;
        tariff.map(|tariff| tariff.a_place(bytes, periods, sought.terms.copies))
    };
    let rent = match offer.price {
        Price::Asked(price) => Rent::Asked(price),
        Price::House => Rent::Flat {
            price: place(sought.periods)?,
            off: 0,
        },
    };
    // On its word alone, a price nobody could keep to would win every time.
    let (asks, usual) = (rent.ahead(bytes, 1), place(1).unwrap_or(0));
    let seconds = u128::from(ends.saturating_sub(sought.now));
    let needs = u128::from(stake(asks, usual, sought.terms.stake_per_mille)) * seconds;
    let needs = u64::try_from(needs / u128::from(PERIOD)).unwrap_or(Amount::MAX);
    let bears = house || row.backs.bears((bytes, asks, usual), needs);
    let costs = match sought.within {
        None => rent.ahead(bytes, sought.periods),
        Some((until, _)) => rent.over(bytes, until.saturating_sub(sought.now)),
    };
    let affords = sought.within.is_none_or(|(_, most)| costs <= most);
    (fits && bears && affords).then_some(costs)
}

/// The offers for what is `sought`: as many as there are to be copies, none in
/// the way of another. The cheapest for the time they are really there.
#[must_use]
pub fn choose<'a>(offers: &'a [OfferRow], sought: &Sought<'_>) -> Option<Chosen<'a>> {
    let copies = usize::from(sought.copies);
    let mut rows: Vec<(u128, Where, &OfferRow, Amount)> = offers
        .iter()
        .filter_map(|row| {
            let cost = cost(row, sought)?;
            let there = row.there.unwrap_or(THERE_UNKNOWN).max(1);
            let weight = u128::from(cost) * 1000 / u128::from(there);
            Some((weight, Where::of(row, sought.now), row, cost))
        })
        .collect();
    let beside = sought.beside.iter();
    let beside: Vec<Where> = beside
        .map(|lease| Where::of_lease(lease, sought.now))
        .collect();
    let apart = |one: &Where, other: &Where| one.is_apart(other, sought.fit.apart);
    rows.retain(|(_, spot, _, _)| beside.iter().all(|other| apart(spot, other)));
    rows.sort_by_key(|(weight, _, row, _)| (sought.with != Some(row.id), *weight, row.id));
    if sought.with.is_some() && rows.first().map(|(_, _, row, _)| row.id) != sought.with {
        return None;
    }
    // The cheapest may all be of one member, one home or one country, where no
    // two go together: a few of each are enough, and leave room for others.
    let mut before: Vec<Where> = Vec::new();
    rows.retain(|(_, spot, _, _)| {
        let alike = |same: &dyn Fn(&Where) -> bool| {
            before.iter().filter(|other| same(other)).count() < copies
        };
        let few = alike(&|other| other.host == spot.host)
            && alike(&|other| other.shares_a_home(spot))
            && (!sought.fit.apart || alike(&|other| other.country == spot.country));
        if few {
            before.push(spot.clone());
        }
        few
    });
    rows.truncate(LOOKED_AT);

    let mut best: Option<(u128, Vec<usize>)> = None;
    let mut waiting: Vec<(u128, Vec<usize>)> = vec![(0, Vec::new())];
    while let Some((weight, taken)) = waiting.pop() {
        if best.as_ref().is_some_and(|(least, _)| *least <= weight) {
            continue;
        }
        if taken.len() == copies {
            best = Some((weight, taken));
            continue;
        }
        let from = taken.last().map_or(0, |last| last + 1);
        // The one that is to be among them comes first, and nothing before it.
        let to = if taken.is_empty() && sought.with.is_some() {
            rows.len().min(1)
        } else {
            rows.len()
        };
        for at in (from..to).rev() {
            let (more, spot, _, _) = &rows[at];
            if taken.iter().all(|other| apart(spot, &rows[*other].1)) {
                let mut taken = taken.clone();
                taken.push(at);
                waiting.push((weight + more, taken));
            }
        }
    }
    let places = best?.1.into_iter().map(|at| (rows[at].2, rows[at].3));
    Some(Chosen {
        places: places.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Year;
    use itsanas_ledger::book::{Backs, Band, Offered, Record, TB, TOKEN};

    const NOW: u64 = 700 * PERIOD;

    fn offer(id: u8, host: u8, price: u64) -> OfferRow {
        let device = DeviceId::from_bytes([id; 32]);
        OfferRow {
            id: [id; 32],
            offer: Offered {
                host: UserId::from_bytes([host; 32]),
                device,
                bytes: 2 * TB,
                left: 2 * TB,
                price: if price == 0 {
                    Price::House
                } else {
                    Price::Asked(price * TOKEN)
                },
                until_unix: NOW + 99 * PERIOD,
                open: true,
                failed: false,
            },
            place: PlaceRow {
                device,
                said: None,
                seen: None,
            },
            networks: vec![[id; 8]],
            there: Some(1000),
            year: Year::default(),
            record: Record::default(),
            backs: Backs {
                free: 1_000_000 * TOKEN,
                unbacked: 0,
            },
        }
    }

    fn found(offers: &[OfferRow], change: impl FnOnce(&mut Sought<'_>)) -> Option<Vec<u8>> {
        found_like(offers, &Fit::default(), change)
    }

    fn found_like(
        offers: &[OfferRow],
        fit: &Fit,
        change: impl FnOnce(&mut Sought<'_>),
    ) -> Option<Vec<u8>> {
        let tariff = Tariff {
            host: UserId::from_bytes([9; 32]),
            bands: vec![Band {
                from: 0,
                price: 5_000 * TOKEN,
            }],
            year_off_per_mille: 0,
        };
        let terms = Terms::rehearsed(DeviceId::from_bytes([1; 32]));
        let mut sought = Sought {
            me: UserId::from_bytes([50; 32]),
            bytes: TB,
            periods: 1,
            copies: 2,
            fit,
            terms: &terms,
            tariff: Some(&tariff),
            within: None,
            with: None,
            but: None,
            beside: &[],
            now: NOW,
        };
        change(&mut sought);
        let chosen = choose(offers, &sought)?;
        let mut names: Vec<u8> = chosen.names().iter().map(|id| id[0]).collect();
        names.sort_unstable();
        Some(names)
    }

    /// THE ATTACK: the two cheapest offers are of one person, or of one home,
    /// and both copies go the same day. Sabotages: look at the price alone; at
    /// the member and not the address.
    #[test]
    fn red_team_two_copies_are_with_two_people_in_two_homes() {
        let mut offers = vec![
            offer(1, 1, 1_000),
            offer(2, 1, 1_000),
            offer(3, 3, 2_000),
            offer(4, 4, 3_000),
        ];
        assert_eq!(found(&offers, |_| {}), Some(vec![1, 3]));
        offers[2].networks = offers[0].networks.clone();
        // The other machine of the same person is in another home.
        assert_eq!(found(&offers, |_| {}), Some(vec![2, 3]));
        offers[1].networks = offers[0].networks.clone();
        assert_eq!(found(&offers, |_| {}), Some(vec![1, 4]));
        assert_eq!(found(&offers[..2], |_| {}), None, "one is not two");
        assert_eq!(found(&offers[..1], |_| {}), None);
        assert_eq!(found(&offers, |sought| sought.copies = 3), None);
    }

    /// Taking the cheapest first may leave nobody to go with it. Sabotage:
    /// take the cheapest, then the next that goes with it.
    #[test]
    fn red_team_the_cheapest_is_left_when_nothing_goes_with_it_for_less() {
        let mut offers = vec![
            offer(1, 1, 1_000),
            offer(2, 2, 1_100),
            offer(3, 3, 1_200),
            offer(4, 4, 9_000),
        ];
        offers[1].networks = offers[0].networks.clone();
        offers[2].networks = offers[0].networks.clone();
        assert_eq!(found(&offers, |_| {}), Some(vec![1, 4]));
        offers[2].networks = vec![[3; 8]];
        assert_eq!(found(&offers, |_| {}), Some(vec![1, 3]));
        // One that is there half the time costs twice as much for what it is.
        offers[0].there = Some(400);
        assert_eq!(found(&offers, |_| {}), Some(vec![2, 3]));
        let asked = |sought: &mut Sought<'_>| sought.with = Some([4; 32]);
        assert_eq!(found(&offers, asked), Some(vec![2, 4]));
        let gone = |sought: &mut Sought<'_>| sought.with = Some([8; 32]);
        assert_eq!(found(&offers, gone), None, "another than the one asked");
    }

    /// THE ATTACK: one home offers more room, for less, than all that is looked
    /// at, under as many names. Sabotage: look at the cheapest whoever they are.
    #[test]
    fn red_team_one_home_under_many_names_hides_nobody() {
        let mut offers: Vec<_> = (1..=40).map(|id| offer(id, id, 1)).collect();
        for row in &mut offers {
            row.networks.push([99; 8]);
        }
        offers.extend([offer(41, 41, 4_000), offer(42, 42, 5_000)]);
        assert_eq!(found(&offers, |_| {}), Some(vec![1, 41]));
        let three = |sought: &mut Sought<'_>| sought.copies = 3;
        assert_eq!(found(&offers, three), Some(vec![1, 41, 42]));
    }

    /// Sabotages: rent of who lost what it was given; of oneself; where there
    /// is too little; from a machine that is too seldom there.
    #[test]
    fn red_team_no_place_is_one_that_will_not_do() {
        let good = [offer(1, 1, 1_000), offer(2, 2, 1_000)];
        assert!(found(&good, |_| {}).is_some());
        let least = |least_there| Fit {
            least_there,
            ..Fit::default()
        };
        let (all, most) = (least(1000), least(950));
        assert!(found_like(&good, &all, |_| {}).is_some());
        let spoil: [fn(&mut OfferRow); 6] = [
            |row| row.record.failed = 1,
            |row| row.offer.host = UserId::from_bytes([50; 32]),
            |row| row.offer.left = TB - 1,
            |row| row.offer.until_unix = NOW + PERIOD - 1,
            |row| row.offer.open = false,
            |row| row.there = Some(900),
        ];
        for (at, spoil) in spoil.into_iter().enumerate() {
            let mut offers = good.clone();
            spoil(&mut offers[1]);
            assert_eq!(found_like(&offers, &most, |_| {}), None, "{at}");
        }
    }

    /// One machine of the house died: its others are as good as before, for a
    /// new rent and for the copy that was on it. A member's are not. Sabotages:
    /// judge the house as a member; leave the member and not the machine.
    #[test]
    fn red_team_one_dead_machine_of_the_house_bars_no_other() {
        let mut offers = [offer(1, 9, 0), offer(2, 9, 0), offer(3, 3, 1_000)];
        for row in &mut offers[..2] {
            row.record.failed = 1;
        }
        assert_eq!(found(&offers[..2], |_| {}), Some(vec![1, 2]));
        let leaves = |id: usize| {
            let row = offers[id - 1].offer.clone();
            move |sought: &mut Sought<'_>| {
                sought.copies = 1;
                sought.but = Some((row.host, row.device));
            }
        };
        assert_eq!(found(&offers[..2], leaves(1)), Some(vec![2]));
        let mut others = [offer(3, 3, 1_000), offer(4, 3, 1_000)];
        assert_eq!(found(&others, leaves(3)), None, "with whom it left");
        others[0].record.failed = 1;
        assert_eq!(found(&others[..1], |sought| sought.copies = 1), None);
    }

    /// THE ATTACK: the cheapest of all, with nothing behind it. A fair price on
    /// a little room needs nothing. Sabotage: take it on its word.
    #[test]
    fn red_team_a_price_nothing_stands_behind_is_not_the_cheapest() {
        let mut offers = [offer(1, 1, 100), offer(2, 2, 2_500), offer(3, 3, 2_600)];
        assert_eq!(found(&offers, |_| {}), Some(vec![1, 2]));
        offers[0].backs.free = 3_000 * TOKEN;
        assert_eq!(found(&offers, |_| {}), Some(vec![2, 3]));
        offers[1].backs = Backs {
            free: 0,
            unbacked: TB - 1,
        };
        assert_eq!(found(&offers, |_| {}), None);
        offers[1].backs.unbacked = TB;
        assert_eq!(found(&offers, |_| {}), Some(vec![2, 3]));
    }

    /// Sabotage: hold the house to one machine.
    #[test]
    fn the_house_keeps_both_when_it_has_two_machines_in_two_homes() {
        let mut offers = [offer(1, 9, 0), offer(2, 9, 0)];
        assert_eq!(found(&offers, |_| {}), Some(vec![1, 2]));
        offers[1].networks = offers[0].networks.clone();
        assert_eq!(found(&offers, |_| {}), None);
    }

    /// An account that wants its copies in as many countries has them there.
    /// Sabotage: do not look at the countries.
    #[test]
    fn red_team_two_copies_in_one_country_are_refused_to_who_wants_them_apart() {
        let offers = [offer(1, 1, 1_000), offer(2, 2, 1_000)];
        let spots = |one: &str, other: &str| {
            let mut both = [Where::of(&offers[0], NOW), Where::of(&offers[1], NOW)];
            both[0].country = one.parse().ok();
            both[1].country = other.parse().ok();
            both[0].is_apart(&both[1], true)
        };
        assert!(spots("FR", "PT"));
        assert!(!spots("FR", "FR"));
        assert!(!spots("", "FR") && !spots("FR", ""), "nobody knows");
    }
}
