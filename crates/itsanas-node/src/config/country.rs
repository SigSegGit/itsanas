//! The country this machine says it is in: chosen, or worked out.
//!
//! Worked out, it is that of the clock, unless the coordinator sees the
//! machine's address in another: then nobody knows, and nothing is said. An
//! address alone is no evidence, since a VPN gives any.

use std::path::Path;

use itsanas_placement::Country;

use crate::error::{NodeError, Result};

/// Where the last answer of the coordinator is kept, for the page.
const SEEN: &str = "seen-in";

/// The country this machine says it is in (`country = auto`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CountryChoice {
    /// The one its clock and its address agree on.
    #[default]
    Auto,
    /// None: this machine says nothing.
    Off,
    /// This one, wherever it seems to be.
    Set(Country),
}

impl CountryChoice {
    /// The one a word names: `auto`, `off` or two letters.
    ///
    /// # Errors
    ///
    /// When there is no such country.
    pub fn parse(word: &str) -> std::result::Result<Self, &'static str> {
        Ok(match word.trim() {
            "auto" => Self::Auto,
            "off" => Self::Off,
            letters => Self::Set(letters.parse()?),
        })
    }

    pub(super) fn line(value: &str, line: usize) -> Result<Self> {
        Self::parse(value).map_err(|why| NodeError::Config(format!("line {line}: {why}")))
    }

    /// The country to say, when the coordinator sees this machine in `seen`.
    #[must_use]
    pub fn said(self, seen: Option<Country>) -> Option<Country> {
        self.with_clock(seen, clock_country)
    }

    fn with_clock(
        self,
        seen: Option<Country>,
        clock: impl FnOnce() -> Option<Country>,
    ) -> Option<Country> {
        match self {
            Self::Auto => clock().filter(|clock| seen.is_none_or(|seen| seen == *clock)),
            Self::Off => None,
            Self::Set(country) => Some(country),
        }
    }
}

impl std::fmt::Display for CountryChoice {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Auto => out.write_str("auto"),
            Self::Off => out.write_str("off"),
            Self::Set(country) => country.fmt(out),
        }
    }
}

/// Where the coordinator last saw this machine.
#[must_use]
pub fn seen_in(home: &Path) -> Option<Country> {
    std::fs::read_to_string(home.join(SEEN))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Keep where the coordinator sees this machine. Lost, it is asked again.
pub(crate) fn note_seen_in(home: &Path, seen: Option<Country>) {
    if seen_in(home) != seen {
        let word = seen.map_or_else(String::new, |country| country.to_string());
        let _ = itsanas_store::whole::replace_quick(home, SEEN, word);
    }
}

/// The country of the system's clock, when its time zone is in one alone.
#[must_use]
pub fn clock_country() -> Option<Country> {
    let zone = jiff::tz::TimeZone::try_system().ok()?;
    #[cfg(windows)]
    return region().filter(|country| keeps_time(*country, &zone, jiff::Timestamp::now()));
    #[cfg(not(windows))]
    zone.iana_name()
        .and_then(itsanas_placement::country::of_zone)
}

/// The region a person chose for Windows, whose time zones each cover several
/// countries. It is believed only if the clock is one of that country.
#[cfg(windows)]
fn region() -> Option<Country> {
    use std::os::windows::process::CommandExt as _;
    use std::sync::OnceLock;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    static REGION: OnceLock<Option<Country>> = OnceLock::new();
    *REGION.get_or_init(|| {
        let reg = Path::new(&std::env::var_os("SystemRoot")?).join("System32/reg.exe");
        let key = r"HKCU\Control Panel\International\Geo";
        let answer = std::process::Command::new(reg)
            .args(["query", key, "/v", "Name"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&answer.stdout).into_owned();
        text.split_whitespace().last()?.parse().ok()
    })
}

/// Whether some part of `country` keeps the time of `zone`, summer and winter.
#[cfg(any(windows, test))]
fn keeps_time(country: Country, zone: &jiff::tz::TimeZone, now: jiff::Timestamp) -> bool {
    let offsets = |zone: &jiff::tz::TimeZone| {
        let later = now.checked_add(jiff::SignedDuration::from_hours(182 * 24));
        [Ok(now), later].map(|at| at.map(|at| zone.to_offset(at)).ok())
    };
    let here = offsets(zone);
    itsanas_placement::country::zones()
        .filter(|(_, of)| *of == country)
        .filter_map(|(name, _)| jiff::tz::TimeZone::get(name).ok())
        .any(|zone| offsets(&zone) == here)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(code: &str) -> Option<Country> {
        code.parse().ok()
    }

    /// Sabotage: say what the clock says whatever the address.
    #[test]
    fn red_team_a_clock_and_an_address_that_disagree_say_no_country() {
        let auto = |clock, seen| CountryChoice::Auto.with_clock(at(seen), || at(clock));
        assert_eq!(auto("FR", "FR"), at("FR"));
        assert_eq!(auto("FR", "-"), at("FR"), "the coordinator cannot tell");
        assert_eq!(auto("FR", "NL"), None, "a VPN, or a clock not set");
        assert_eq!(auto("-", "NL"), None, "an address alone is no evidence");
        // What a person chose stands, on a VPN or not.
        let anchored = CountryChoice::Set(at("FR").unwrap());
        assert_eq!(anchored.with_clock(at("NL"), || at("ES")), at("FR"));
        assert_eq!(CountryChoice::Off.with_clock(at("FR"), || at("FR")), None);
    }

    #[test]
    fn a_region_is_believed_where_its_clock_is() {
        let now = "2026-01-15T00:00:00Z".parse().unwrap();
        let zone = |name| jiff::tz::TimeZone::get(name).unwrap();
        let keeps = |country, name| keeps_time(at(country).unwrap(), &zone(name), now);
        assert!(keeps("ES", "Europe/Paris"));
        assert!(keeps("PT", "Atlantic/Azores"));
        assert!(!keeps("US", "Europe/Paris"));
        assert!(
            !keeps("ZA", "Europe/Helsinki"),
            "the same time in winter only"
        );
    }

    #[test]
    fn where_a_machine_was_seen_is_kept_until_it_changes() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(seen_in(home.path()), None);
        note_seen_in(home.path(), at("FR"));
        assert_eq!(seen_in(home.path()), at("FR"));
        note_seen_in(home.path(), None);
        assert_eq!(seen_in(home.path()), None);
    }
}
