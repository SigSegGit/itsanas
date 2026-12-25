//! The countries an account allows its copies in.
//!
//! One [`Rule`] for the whole account, an empty file whose path says it, as
//! that of [`crate::copies`] is. Two made apart allow only what both do.
//!
//! What it comes to on this machine is a [`Fence`]: a small text file beside
//! the store, read before any of the account's data goes to a host. It says
//! the rule and what is known of where each host is, so a host nobody has
//! asked about is out until it is known to be in. The account's own machines
//! are never fenced off, and what a host already keeps stays there: the fence
//! is about what is sent.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::DeviceId;
use itsanas_placement::{Country, country::all};

use crate::{Result, store::Store, vault::Vault};

/// Where the account's choice lives.
pub const PREFIX: &str = ".itsanas/countries/";

const ANYWHERE: &str = "anywhere";

/// The fence's file, beside the store.
const RECORD: &str = "countries";

/// How long a host's answer is good for before it is asked again.
pub const ASKED_AGAIN_AFTER: u64 = 6 * 3600;

/// How sure the country of a host must be. The least comes first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Proof {
    /// One that says nothing will do, unless its address is outside.
    Any,
    /// It says one, and its address is in none that is not allowed.
    #[default]
    Likely,
    /// It says one, and its address is there.
    Confirmed,
}

/// The degrees of [`Proof`], with their word.
pub const PROOFS: [(Proof, &str); 3] = [
    (Proof::Any, "any"),
    (Proof::Likely, "likely"),
    (Proof::Confirmed, "confirmed"),
];

impl Proof {
    /// The word this one is written as.
    #[must_use]
    pub fn name(self) -> &'static str {
        PROOFS
            .iter()
            .find(|(proof, _)| *proof == self)
            .map_or("likely", |(_, word)| word)
    }

    /// The one a word names, or `None`.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        PROOFS
            .iter()
            .find(|(_, name)| *name == word)
            .map(|(proof, _)| *proof)
    }
}

/// Where the copies kept by others may be.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    /// The countries allowed; `None` is all of them.
    pub allowed: Option<BTreeSet<Country>>,
    /// Never two copies in one country.
    pub apart: bool,
    pub proof: Proof,
}

impl Rule {
    /// Whether a copy may be anywhere, known or not.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.allowed.is_none() && !self.apart
    }

    /// The rule that allows only what both do.
    fn and(self, other: &Self) -> Self {
        let allowed = match (self.allowed, &other.allowed) {
            (Some(one), Some(two)) => Some(one.intersection(two).copied().collect()),
            (one, two) => one.or_else(|| two.clone()),
        };
        Self {
            allowed,
            apart: self.apart || other.apart,
            proof: self.proof.max(other.proof),
        }
    }

    /// No country at all.
    fn shut() -> Self {
        Self {
            allowed: Some(BTreeSet::new()),
            ..Self::default()
        }
    }

    /// Whether a host may keep a copy that says it is in `said` and whose
    /// address is in `seen`.
    #[must_use]
    pub fn admits(&self, said: Option<Country>, seen: Option<Country>) -> bool {
        if self.is_open() {
            return true;
        }
        let within = |country: Country| {
            self.allowed
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&country))
        };
        // Two copies are in two countries only if each is in one.
        let sure = match self.proof {
            Proof::Confirmed => said.is_some() && seen == said,
            Proof::Likely => {
                said.is_some()
                    && seen.is_none_or(|seen| within(seen) && (!self.apart || said == Some(seen)))
            }
            Proof::Any => !self.apart || said.is_some(),
        };
        sure && said.or(seen).is_none_or(within)
    }

    /// The rule as the end of a path. The shorter of the countries in and out,
    /// so that any choice fits in the name of a file.
    #[must_use]
    pub fn word(&self) -> String {
        if self.is_open() {
            return ANYWHERE.to_owned();
        }
        let (word, listed) = match &self.allowed {
            None => ("all", BTreeSet::new()),
            Some(allowed) if allowed.len() <= 124 => ("in", allowed.clone()),
            Some(allowed) => ("not", all().filter(|at| !allowed.contains(at)).collect()),
        };
        let mut word = word.to_owned();
        if self.apart {
            word.push_str(".apart");
        }
        if self.proof != Proof::default() {
            word.push('.');
            word.push_str(self.proof.name());
        }
        let listed = written(&listed, "");
        format!("{word}/{}", if listed.is_empty() { "-" } else { &listed })
    }

    fn parse(word: &str) -> Option<Self> {
        if word == ANYWHERE {
            return Some(Self::default());
        }
        let (how, listed) = word.split_once('/')?;
        let listed: BTreeSet<Country> = match listed {
            "-" => BTreeSet::new(),
            letters => letters
                .as_bytes()
                .chunks(2)
                .map(|two| std::str::from_utf8(two).ok()?.parse().ok())
                .collect::<Option<_>>()?,
        };
        let mut words = how.split('.');
        let allowed = match words.next()? {
            "all" => None,
            "in" => Some(listed),
            "not" => Some(all().filter(|at| !listed.contains(at)).collect()),
            _ => return None,
        };
        let mut rule = Self {
            allowed,
            ..Self::default()
        };
        for word in words {
            if word == "apart" {
                rule.apart = true;
            } else {
                rule.proof = Proof::parse(word)?;
            }
        }
        Some(rule)
    }
}

/// The choice among the account's files `listed`.
#[must_use]
pub fn among(listed: &[String]) -> Rule {
    listed
        .iter()
        .filter_map(|path| path.strip_prefix(PREFIX))
        // A word this build cannot read allows no country it knows of.
        .map(|word| Rule::parse(word).unwrap_or_else(Rule::shut))
        // What is not a restriction takes nothing from one that is.
        .filter(|rule| !rule.is_open())
        .reduce(|one, other| one.and(&other))
        .unwrap_or_default()
}

/// The account's choice.
///
/// # Errors
///
/// When the store or the vault cannot be read.
pub fn account(store: &Store, vault: &Vault) -> Result<Rule> {
    Ok(among(&crate::catalogue::reserved_under(
        store, vault, PREFIX,
    )?))
}

/// Hold this machine to the choice it now has, which another may have just
/// sent it: what is known of the hosts stays, and none is asked about.
///
/// # Errors
///
/// When the choice cannot be read, or the fence written.
pub fn hold(store: &Store, vault: &Vault) -> Result<()> {
    let rule = account(store, vault)?;
    let mut fence = Fence::read(store.root());
    if fence.rule != rule {
        fence.rule = rule;
        fence.write(store.root())?;
    }
    Ok(())
}

/// Make `rule` the account's only choice.
///
/// # Errors
///
/// When the store cannot be written.
pub fn set(store: &Store, vault: &Vault, rule: &Rule) -> Result<()> {
    crate::catalogue::choose(store, vault, PREFIX, &rule.word())
}

/// `FR, PT`, with `between` in place of the comma.
#[must_use]
pub fn written(countries: &BTreeSet<Country>, between: &str) -> String {
    let words: Vec<String> = countries.iter().map(ToString::to_string).collect();
    words.join(between)
}

/// What is known of where a host is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Whereabouts {
    /// What it said itself.
    pub said: Option<Country>,
    /// Where the coordinator sees its address.
    pub seen: Option<Country>,
    /// When the coordinator was asked.
    pub asked: u64,
}

/// Which hosts may be sent the account's data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fence {
    pub rule: Rule,
    pub hosts: BTreeMap<DeviceId, Whereabouts>,
}

impl Fence {
    /// The one kept in `dir`. One that is there and cannot be read lets no
    /// host in.
    #[must_use]
    pub fn read(dir: &Path) -> Self {
        let shut = || Self {
            rule: Rule::shut(),
            hosts: BTreeMap::new(),
        };
        match std::fs::read_to_string(dir.join(RECORD)) {
            Ok(text) => Self::parse(&text).unwrap_or_else(shut),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => shut(),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let rule = Rule::parse(lines.next()?.strip_prefix("rule ")?)?;
        let hosts = lines
            .filter_map(|line| {
                let mut words = line.split(' ');
                let device = words.next()?.parse().ok()?;
                let whereabouts = Whereabouts {
                    said: words.next()?.parse().ok(),
                    seen: words.next()?.parse().ok(),
                    asked: words.next()?.parse().ok()?,
                };
                Some((device, whereabouts))
            })
            .collect();
        Some(Self { rule, hosts })
    }

    /// Keep it in `dir`.
    ///
    /// # Errors
    ///
    /// When it cannot be written.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        if self.rule.is_open() {
            return match std::fs::remove_file(dir.join(RECORD)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let mut text = format!("rule {}\n", self.rule.word());
        let word = |country: Option<Country>| {
            country.map_or_else(|| "-".to_owned(), |country| country.to_string())
        };
        for (device, at) in &self.hosts {
            let (said, seen) = (word(at.said), word(at.seen));
            let _ = writeln!(text, "{} {said} {seen} {}", device.to_hex(), at.asked);
        }
        crate::whole::replace(dir, RECORD, text)
    }

    /// Whether `host`, no machine of this account, may be sent a copy.
    #[must_use]
    pub fn admits(&self, host: &DeviceId) -> bool {
        let at = self.hosts.get(host).copied().unwrap_or_default();
        self.rule.admits(at.said, at.seen)
    }

    /// The country of each host known to be in one, when no two copies may be
    /// in the same.
    #[must_use]
    pub fn apart(&self) -> Option<BTreeMap<DeviceId, Country>> {
        let known = |(host, at): (&DeviceId, &Whereabouts)| Some((*host, at.said.or(at.seen)?));
        self.rule
            .apart
            .then(|| self.hosts.iter().filter_map(known).collect())
    }

    /// Those of `hosts` whose answer is missing or old.
    #[must_use]
    pub fn to_ask(&self, hosts: impl IntoIterator<Item = DeviceId>, now: u64) -> Vec<DeviceId> {
        let old = |host: &DeviceId| {
            self.hosts.get(host).is_none_or(|at| {
                // A clock that went back asks again.
                now.checked_sub(at.asked)
                    .is_none_or(|since| since >= ASKED_AGAIN_AFTER)
            })
        };
        hosts.into_iter().filter(old).collect()
    }
}

impl Store {
    /// Whether the account's data may go to `device`: a machine of its own, or
    /// a host its [`Rule`] lets in.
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
    use itsanas_placement::country::parse_list;

    use super::*;

    fn list(text: &str) -> BTreeSet<Country> {
        parse_list(text).unwrap()
    }

    fn only(text: &str) -> Rule {
        Rule {
            allowed: Some(list(text)),
            ..Rule::default()
        }
    }

    fn host(seed: u8) -> DeviceId {
        DeviceId::from_bytes([seed; 32])
    }

    fn at(code: &str) -> Option<Country> {
        code.parse().ok()
    }

    #[test]
    fn red_team_two_choices_of_countries_allow_only_what_both_do() {
        let named = |rules: &[&Rule]| {
            let listed: Vec<String> = rules
                .iter()
                .map(|rule| format!("{PREFIX}{}", rule.word()))
                .collect();
            among(&listed)
        };
        let open = Rule::default();
        assert_eq!(among(&["photos/a.jpg".to_owned()]), open);
        assert_eq!(named(&[&open]), open);
        assert_eq!(named(&[&only("FR PT"), &only("PT ES")]), only("PT"));
        assert_eq!(named(&[&only("FR"), &only("ES")]), Rule::shut());
        assert_eq!(named(&[&only("FR"), &open]), only("FR"));
        let apart = Rule {
            apart: true,
            proof: Proof::Confirmed,
            ..Rule::default()
        };
        let both = named(&[&only("FR PT"), &apart]);
        assert_eq!(both.allowed, Some(list("FR PT")));
        assert!(both.apart && both.proof == Proof::Confirmed, "{both:?}");
        for later in ["a later word", "in/FRP", "in.near/FR", "in/ZZ"] {
            let read = among(&[format!("{PREFIX}{later}")]);
            assert_eq!(read, Rule::shut(), "{later}");
        }
    }

    /// Whatever is chosen is the name of a file: a word too long for one would
    /// be refused with the largest choices. Sabotage: always list those in.
    #[test]
    fn any_choice_of_countries_is_a_path_and_reads_back() {
        let every: Vec<Country> = all().collect();
        for count in [0, 1, 27, 124, 125, 200, 248, 249] {
            let rule = Rule {
                allowed: Some(every[..count].iter().copied().collect()),
                apart: true,
                proof: Proof::Confirmed,
            };
            let path = format!("{PREFIX}{}", rule.word());
            crate::path::validate(&path).unwrap_or_else(|error| panic!("{count}: {error}"));
            assert_eq!(among(&[path]), rule, "{count}");
        }
    }

    /// Sabotages: believe a host whose address is elsewhere; let in one that
    /// says nothing of where it is.
    #[test]
    fn red_team_the_country_of_a_host_is_believed_as_far_as_the_account_says() {
        let rule = |proof| Rule {
            proof,
            ..only("FR PT")
        };
        let (likely, sure, any) = (Proof::Likely, Proof::Confirmed, Proof::Any);
        // What it says, where its address is, and who lets it in.
        for (said, seen, lets) in [
            ("FR", "FR", [true, true, true]),
            ("FR", "-", [true, false, true]),
            // Behind a VPN in the Netherlands, or lying.
            ("FR", "NL", [false, false, true]),
            ("FR", "PT", [true, false, true]),
            ("-", "FR", [false, false, true]),
            ("-", "-", [false, false, true]),
            ("-", "RU", [false, false, false]),
            ("RU", "FR", [false, false, false]),
        ] {
            let let_in = [likely, sure, any].map(|proof| rule(proof).admits(at(said), at(seen)));
            assert_eq!(let_in, lets, "says {said}, seen in {seen}");
        }
        let apart = Rule {
            apart: true,
            proof: Proof::Any,
            allowed: None,
        };
        assert!(apart.admits(at("RU"), None));
        assert!(!apart.admits(None, None), "two copies might be in one");
        assert!(Rule::default().admits(None, None));
    }

    /// Sabotage: let a host nobody asked about in, or read a damaged record
    /// as no fence.
    #[test]
    fn red_team_the_fence_keeps_out_who_said_nothing_and_shuts_when_damaged() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Fence::read(dir.path()).admits(&host(1)), "no choice made");
        let heard = |said, seen| Whereabouts {
            said: at(said),
            seen: at(seen),
            asked: 100,
        };
        let fence = Fence {
            rule: only("PT"),
            hosts: [
                (host(1), heard("PT", "-")),
                (host(2), heard("FR", "FR")),
                (host(3), heard("-", "PT")),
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
