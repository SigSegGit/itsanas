//! Which country an address is in, by the tables of the registries that hand
//! addresses out (`delegated-*-extended-latest`), given to the coordinator as
//! files. Without them it says nothing of where anybody is.
//!
//! ```text
//! ripencc|PT|ipv4|2.80.0.0|1048576|20100712|allocated
//! ripencc|FR|ipv6|2a01:e00::|26|20061020|allocated
//! ```
//!
//! A range whose country does not exist is one nobody knows: a registry holder
//! that invents one gets nothing for it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use itsanas_ledger::Country;

/// The ranges of each country, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lands {
    v4: Vec<(u32, u32, Country)>,
    v6: Vec<(u128, u128, Country)>,
}

impl Lands {
    /// Add the ranges of one registry's file. What is no range of a country is
    /// passed over.
    pub fn add(&mut self, text: &str) {
        for line in text.lines() {
            let mut words = line.split('|');
            let mut next = || words.next().unwrap_or_default();
            let (_, country, kind, start, size) = (next(), next(), next(), next(), next());
            let Ok(country) = country.parse::<Country>() else {
                continue;
            };
            match kind {
                "ipv4" => {
                    if let (Ok(start), Ok(count)) = (start.parse::<Ipv4Addr>(), size.parse::<u32>())
                        && count > 0
                        && let Some(end) = start.to_bits().checked_add(count - 1)
                    {
                        self.v4.push((start.to_bits(), end, country));
                    }
                }
                "ipv6" => {
                    if let (Ok(start), Ok(length @ 1..=128)) =
                        (start.parse::<Ipv6Addr>(), size.parse::<u32>())
                    {
                        let end = start.to_bits() | u128::MAX.checked_shr(length).unwrap_or(0);
                        self.v6.push((start.to_bits(), end, country));
                    }
                }
                _ => {}
            }
        }
        self.v4.sort_unstable();
        self.v6.sort_unstable();
    }

    /// Whether there is none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.v4.is_empty() && self.v6.is_empty()
    }

    /// How many ranges there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.v4.len() + self.v6.len()
    }

    /// The country `address` was handed out in, when one is known.
    #[must_use]
    pub fn of(&self, address: IpAddr) -> Option<Country> {
        match address.to_canonical() {
            IpAddr::V4(address) => find(&self.v4, address.to_bits()),
            IpAddr::V6(address) => find(&self.v6, address.to_bits()),
        }
    }
}

fn find<N: Copy + Ord>(ranges: &[(N, N, Country)], at: N) -> Option<Country> {
    let after = ranges.partition_point(|(start, _, _)| *start <= at);
    let (_, end, country) = ranges.get(after.checked_sub(1)?)?;
    (at <= *end).then_some(*country)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = concat!(
        "2|ripencc|1700000000|3|19830705|20261224|+0100\n",
        "ripencc|*|ipv4|*|3|summary\n",
        "ripencc|PT|ipv4|192.0.2.0|128|20100712|allocated\n",
        "ripencc|FR|ipv4|198.51.100.0|256|20100712|allocated\n",
        "ripencc|ZZ|ipv4|203.0.113.0|256|20100712|allocated\n",
        "ripencc||ipv4|100.0.0.0|256||available\n",
        "ripencc|FR|asn|64496|1|20100712|allocated\n",
        "ripencc|PT|ipv6|2001:db8::|32|20100712|allocated\n",
        "ripencc|PT|ipv6|2001:db9::|0|20100712|allocated\n",
        "ripencc|FR|ipv4|255.255.255.0|512|20100712|allocated\n",
    );

    /// Sabotage: take a range whose country does not exist.
    #[test]
    fn red_team_an_address_of_an_invented_country_is_in_none() {
        let mut lands = Lands::default();
        lands.add(TABLE);
        assert_eq!(lands.len(), 3);
        let of = |address: &str| {
            let country = lands.of(address.parse().unwrap());
            country.map_or_else(String::new, |country| country.to_string())
        };
        for (address, country) in [
            ("192.0.2.0", "PT"),
            ("192.0.2.127", "PT"),
            ("192.0.2.128", ""),
            ("198.51.100.255", "FR"),
            ("203.0.113.9", ""),
            ("100.0.0.1", ""),
            ("127.0.0.1", ""),
            ("0.0.0.0", ""),
            ("::ffff:192.0.2.1", "PT"),
            ("2001:db8:ffff::1", "PT"),
            ("2001:db9::1", ""),
            ("::1", ""),
        ] {
            assert_eq!(of(address), country, "{address}");
        }
    }
}
