//! Which country a host is in, by its own word.

use serde::{Deserialize, Serialize};

/// A country, as its two ISO 3166 letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "[u8; 2]", into = "[u8; 2]")]
pub struct Country([u8; 2]);

impl TryFrom<[u8; 2]> for Country {
    type Error = &'static str;

    fn try_from(letters: [u8; 2]) -> std::result::Result<Self, Self::Error> {
        if letters.iter().all(u8::is_ascii_uppercase) {
            Ok(Self(letters))
        } else {
            Err("a country is two capital letters, as in FR")
        }
    }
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
}
