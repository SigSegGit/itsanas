//! Which country a host is in: the codes there are, and that of a clock.

use serde::{Deserialize, Serialize};

/// Every code of ISO 3166-1, in order. What is not in it is no country, so an
/// address registered under an invented one is one nobody knows.
const ISO: &str = include_str!("country/iso3166.txt");

/// The country of each time zone that is in one alone, from the tables of the
/// time zone database, which are in the public domain.
const ZONES: &str = include_str!("country/zones.txt");

/// A country, as its two ISO 3166 letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "[u8; 2]", into = "[u8; 2]")]
pub struct Country([u8; 2]);

impl TryFrom<[u8; 2]> for Country {
    type Error = &'static str;

    fn try_from(letters: [u8; 2]) -> std::result::Result<Self, Self::Error> {
        if all().any(|country| country.0 == letters) {
            Ok(Self(letters))
        } else {
            Err("there is no such country: it is two letters, as in FR")
        }
    }
}

/// Every country, by its letters.
pub fn all() -> impl Iterator<Item = Country> {
    ISO.split_whitespace()
        .filter_map(|word| word.as_bytes().try_into().ok().map(Country))
}

/// The country of the time zone `name`, as in `Europe/Paris`.
#[must_use]
pub fn of_zone(name: &str) -> Option<Country> {
    zones().find(|(zone, _)| *zone == name).map(|(_, at)| at)
}

/// Every time zone of one country, with it.
pub fn zones() -> impl Iterator<Item = (&'static str, Country)> {
    ZONES.lines().filter_map(|line| {
        let (zone, country) = line.split_once(' ')?;
        Some((zone, country.parse().ok()?))
    })
}

impl From<Country> for [u8; 2] {
    fn from(country: Country) -> Self {
        country.0
    }
}

impl std::str::FromStr for Country {
    type Err = &'static str;

    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        let letters: [u8; 2] = text
            .to_ascii_uppercase()
            .as_bytes()
            .try_into()
            .map_err(|_| "a country is two letters, as in FR")?;
        Self::try_from(letters)
    }
}

impl std::fmt::Display for Country {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", char::from(self.0[0]), char::from(self.0[1]))
    }
}

/// Read a list of countries as a person writes it: `PT, FR` or `pt fr`.
///
/// # Errors
///
/// What the first word that is no country should have been.
pub fn parse_list(text: &str) -> Result<std::collections::BTreeSet<Country>, &'static str> {
    text.split(|c: char| c == ',' || c == ';' || c == '+' || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .map(str::parse)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_country_is_two_letters_and_a_list_reads_as_written_by_hand() {
        let list = parse_list("pt, FR;pt").unwrap();
        let words: Vec<String> = list.iter().map(ToString::to_string).collect();
        assert_eq!(words, ["FR", "PT"]);
        assert!(parse_list("  ").unwrap().is_empty());
        for wrong in ["PRT", "F", "1A", "é", "FR, Portugal"] {
            assert!(parse_list(wrong).is_err(), "{wrong:?}");
        }
    }

    /// Sabotage: take any two capitals.
    #[test]
    fn red_team_a_country_that_does_not_exist_is_none() {
        for invented in ["ZZ", "XX", "AA", "EU", "UK", "QQ"] {
            assert!(invented.parse::<Country>().is_err(), "{invented}");
        }
        // What a signed place or an offer is read through.
        assert!(Country::try_from(*b"ZZ").is_err());
        assert_eq!(all().count(), 249);
        assert!(all().is_sorted());
    }

    #[test]
    fn a_time_zone_names_its_country_and_a_neutral_one_none() {
        let of = |zone| of_zone(zone).map(|country| country.to_string());
        assert_eq!(of("Europe/Paris").as_deref(), Some("FR"));
        assert_eq!(of("Atlantic/Madeira").as_deref(), Some("PT"));
        assert_eq!(of("Asia/Calcutta").as_deref(), Some("IN"));
        for neutral in ["UTC", "Etc/GMT-1", "CET", "Mars/Olympus"] {
            assert_eq!(of(neutral), None, "{neutral}");
        }
        assert_eq!(zones().count(), ZONES.lines().count());
    }
}
