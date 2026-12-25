//! The countries an account allows its copies in.
//!
//! One choice for the whole account, an empty file whose path says it, as
//! that of [`crate::copies`] is. Two made apart allow only what both do.
//!
//! What it comes to on this machine is a [`Fence`]: a small text file beside
//! the store, read before any of the account's data goes to a host. It says
//! which countries are allowed and which host said it is in which, so a host
//! nobody has asked about is out until it is known to be in. The account's
//! own machines are never fenced off, and what a host already keeps stays
//! there: the fence is about what is sent.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::DeviceId;
use itsanas_placement::{Country, country::parse_list};

use crate::{Result, store::Store, vault::Vault};

/// Where the account's choice lives.
pub const PREFIX: &str = ".itsanas/countries/";

const ANYWHERE: &str = "anywhere";

/// The fence's file, beside the store.
const RECORD: &str = "countries";

/// How long a host's answer is good for before it is asked again.
pub const ASKED_AGAIN_AFTER: u64 = 6 * 3600;

/// The choice among the account's files `listed`; `None` is anywhere.
#[must_use]
pub fn among(listed: &[String]) -> Option<BTreeSet<Country>> {
    listed
        .iter()
        .filter_map(|path| path.strip_prefix(PREFIX))
        .filter(|word| *word != ANYWHERE)
        // A word this build cannot read allows no country it knows of.
        .map(|word| parse_list(word).unwrap_or_default())
        .reduce(|one, other| one.intersection(&other).copied().collect())
}

/// The account's choice; `None` is anywhere.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn account(store: &Store, vault: &Vault) -> Result<Option<BTreeSet<Country>>> {
    Ok(among(&crate::catalogue::reserved_under(
        store, vault, PREFIX,
    )?))
}

/// Make `countries` the account's only choice; none is anywhere.
///
/// # Errors
///
/// When the store cannot be written.
pub fn set(store: &Store, vault: &Vault, countries: &BTreeSet<Country>) -> Result<()> {
    let word = if countries.is_empty() {
        ANYWHERE.to_owned()
    } else {
        written(countries, "+")
    };
    crate::catalogue::choose(store, vault, PREFIX, &word)
}

/// `FR, PT`, with `between` in place of the comma.
#[must_use]
pub fn written(countries: &BTreeSet<Country>, between: &str) -> String {
    let words: Vec<String> = countries.iter().map(ToString::to_string).collect();
    words.join(between)
}

/// Which hosts may be sent the account's data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fence {
    /// The countries allowed; `None` is anywhere.
    pub allowed: Option<BTreeSet<Country>>,
    /// What each host said, if anything, and when it was asked.
    pub said: BTreeMap<DeviceId, (Option<Country>, u64)>,
}

impl Fence {
    /// The one kept in `dir`. One that is there and cannot be read lets no
    /// host in.
    #[must_use]
    pub fn read(dir: &Path) -> Self {
        let shut = || Self {
            allowed: Some(BTreeSet::new()),
            said: BTreeMap::new(),
        };
        match std::fs::read_to_string(dir.join(RECORD)) {
            Ok(text) => Self::parse(&text).unwrap_or_else(shut),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => shut(),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let allowed = parse_list(lines.next()?.strip_prefix("allowed")?).ok()?;
        let said = lines
            .filter_map(|line| {
                let mut words = line.split(' ');
                let device = words.next()?.parse().ok()?;
                let country = words.next()?.parse().ok();
                Some((device, (country, words.next()?.parse().ok()?)))
            })
            .collect();
        Some(Self {
            allowed: Some(allowed),
            said,
        })
    }

    /// Keep it in `dir`.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        let Some(allowed) = &self.allowed else {
            return match std::fs::remove_file(dir.join(RECORD)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        };
        let mut text = format!("allowed {}\n", written(allowed, " "));
        for (device, (country, asked)) in &self.said {
            let country = country.map_or_else(|| "-".to_owned(), |country| country.to_string());
            let _ = writeln!(text, "{} {country} {asked}", device.to_hex());
        }
        crate::whole::replace(dir, RECORD, text)
    }

    /// Whether `host`, no machine of this account, is in a country allowed.
    #[must_use]
    pub fn admits(&self, host: &DeviceId) -> bool {
        self.allowed.as_ref().is_none_or(|allowed| {
            let said = self.said.get(host).and_then(|(country, _)| *country);
            said.is_some_and(|country| allowed.contains(&country))
        })
    }

    /// Those of `hosts` whose answer is missing or old.
    #[must_use]
    pub fn to_ask(&self, hosts: impl IntoIterator<Item = DeviceId>, now: u64) -> Vec<DeviceId> {
        let old = |host: &DeviceId| {
            self.said.get(host).is_none_or(|(_, asked)| {
                // A clock that went back asks again.
                now.checked_sub(*asked)
                    .is_none_or(|since| since >= ASKED_AGAIN_AFTER)
            })
        };
        hosts.into_iter().filter(old).collect()
    }
}

impl Store {
    /// Whether the account's data may go to `device`: a machine of its own, or
    /// a host in a country it allows.
    ///
    /// # Errors
    ///
    /// When the index cannot be read.
    pub fn may_send_to(&self, device: &DeviceId) -> Result<bool> {
        Ok(Fence::read(self.root()).admits(device) || self.is_member(device)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> BTreeSet<Country> {
        parse_list(text).unwrap()
    }

    fn host(seed: u8) -> DeviceId {
        DeviceId::from_bytes([seed; 32])
    }

    #[test]
    fn red_team_two_choices_of_countries_allow_only_what_both_do() {
        let named = |words: &[&str]| {
            let listed: Vec<String> = words.iter().map(|word| format!("{PREFIX}{word}")).collect();
            among(&listed)
        };
        assert_eq!(among(&["photos/a.jpg".to_owned()]), None);
        assert_eq!(named(&[ANYWHERE]), None);
        assert_eq!(named(&["FR+PT"]), Some(list("FR PT")));
        assert_eq!(named(&["FR+PT", "PT+ES"]), Some(list("PT")));
        assert_eq!(named(&["FR", "ES"]), Some(BTreeSet::new()));
        assert_eq!(named(&["FR", ANYWHERE]), Some(list("FR")));
        assert_eq!(named(&["a later word"]), Some(BTreeSet::new()));
    }

    /// Sabotage: let a host nobody asked about in, or read a damaged record
    /// as no fence.
    #[test]
    fn red_team_the_fence_keeps_out_who_said_nothing_and_shuts_when_damaged() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Fence::read(dir.path()).admits(&host(1)), "no choice made");
        let fence = Fence {
            allowed: Some(list("PT")),
            said: [
                (host(1), (Some("PT".parse().unwrap()), 100)),
                (host(2), (Some("FR".parse().unwrap()), 100)),
                (host(3), (None, 100)),
            ]
            .into(),
        };
        fence.write(dir.path()).unwrap();
        let read = Fence::read(dir.path());
        assert_eq!(read, fence);
        let admitted: Vec<bool> = (1..5).map(|seed| read.admits(&host(seed))).collect();
        assert_eq!(admitted, [true, false, false, false]);
        assert_eq!(read.to_ask([host(1), host(4)], 101), [host(4)]);
        assert_eq!(read.to_ask([host(1)], 100 + ASKED_AGAIN_AFTER), [host(1)]);
        assert_eq!(read.to_ask([host(1)], 99), [host(1)]);

        std::fs::write(dir.path().join(RECORD), "allo").unwrap();
        assert!(
            !Fence::read(dir.path()).admits(&host(1)),
            "a damaged record"
        );
        Fence::default().write(dir.path()).unwrap();
        assert!(Fence::read(dir.path()).admits(&host(4)), "anywhere again");
    }
}
