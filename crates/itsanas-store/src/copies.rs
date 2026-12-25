//! What the account asks of the machines that keep its copies: how available
//! they must be, and where they are.
//!
//! One choice for the whole account, because a phone sends its files to the
//! account's other machines and they place the copies: a choice kept on the
//! phone alone would change nothing. It is an empty file of the account whose
//! path says it, under [`PREFIX`], as the traces' choice is
//! ([`crate::traces`]). Two changes made apart leave two such files, and every
//! machine reads the stricter of each part.

use itsanas_placement::{CopiesWhere, HostTier, PLACES, TIERS};

use crate::{Result, store::Store, vault::Vault};

/// Where the account's choice lives.
pub const PREFIX: &str = ".itsanas/copies/";

/// What the account asks of the hosts of its copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Copies {
    /// How available they must be.
    pub hosts: HostTier,
    /// Where they must be.
    pub place: CopiesWhere,
}

impl Copies {
    /// As one path component: `99+2`, `cheapest+anywhere`.
    #[must_use]
    pub fn word(self) -> String {
        format!("{}+{}", self.hosts.name(), self.place.name())
    }

    /// Read [`Self::word`]; `None` for what this build does not offer.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        let (hosts, place) = word.split_once('+')?;
        Some(Self {
            hosts: HostTier::parse(hosts)?,
            place: CopiesWhere::parse(place)?,
        })
    }

    /// The stricter of each part: both are offered from loose to strict.
    fn and(self, other: Self) -> Self {
        let tier = |hosts| TIERS.iter().position(|(tier, _)| *tier == hosts);
        let place = |wanted| PLACES.iter().position(|(place, _)| *place == wanted);
        Self {
            hosts: if tier(self.hosts) >= tier(other.hosts) {
                self.hosts
            } else {
                other.hosts
            },
            place: if place(self.place) >= place(other.place) {
                self.place
            } else {
                other.place
            },
        }
    }
}

/// The choice among the account's files `listed`, if it made one.
#[must_use]
pub fn among(listed: &[String]) -> Option<Copies> {
    listed
        .iter()
        .filter_map(|path| Copies::from_word(path.strip_prefix(PREFIX)?))
        .reduce(Copies::and)
}

/// The account's choice; `None` while it made none.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn account(store: &Store, vault: &Vault) -> Result<Option<Copies>> {
    Ok(among(&crate::catalogue::reserved(store, vault)?))
}

/// Make `copies` the account's only choice.
///
/// # Errors
///
/// When the store cannot be written.
pub fn set(store: &Store, vault: &Vault, copies: Copies) -> Result<()> {
    crate::catalogue::choose(store, vault, PREFIX, &copies.word())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_of_copies_reads_back_and_two_read_as_the_stricter() {
        for (hosts, _) in TIERS {
            for (place, _) in PLACES {
                let copies = Copies { hosts, place };
                assert_eq!(Copies::from_word(&copies.word()), Some(copies));
            }
        }
        for wrong in ["99", "99.99+2", "99+4", "", "+"] {
            assert_eq!(Copies::from_word(wrong), None, "{wrong:?}");
        }
        let listed = |words: &[&str]| -> Vec<String> {
            let mut listed = vec!["photos/a.jpg".to_owned()];
            listed.extend(words.iter().map(|word| format!("{PREFIX}{word}")));
            listed
        };
        assert_eq!(among(&listed(&[])), None, "no choice is not a choice");
        assert_eq!(
            among(&listed(&["99+anywhere", "90+3", "unknown+2"])),
            Copies::from_word("99+3"),
            "two choices made apart did not read as the stricter of each part"
        );
    }
}
