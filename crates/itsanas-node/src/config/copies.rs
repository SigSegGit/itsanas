//! How this account's copies are placed, and what this machine says of itself
//! for others to place theirs: the lines of the configuration that name it.

use std::fmt::Write as _;

use itsanas_placement::{BANDS, Band, CopiesWhere, band_of_offset};

use super::{Config, CountryChoice, PlacementMode, Tended};
use crate::error::{NodeError, Result};

/// The band of time zones this machine says it is in, for members who chose
/// where their copies go (`zone = auto`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZoneChoice {
    /// The one of the system's time zone.
    #[default]
    Auto,
    /// None: this machine says nothing.
    Off,
    /// This one, whatever the system's time zone.
    Set(Band),
}

impl ZoneChoice {
    /// The band to say, if any.
    #[must_use]
    pub fn band(self) -> Option<Band> {
        match self {
            Self::Auto => system_band(),
            Self::Off => None,
            Self::Set(band) => Some(band),
        }
    }

    fn parse(value: &str, line: usize) -> Result<Self> {
        match value.trim() {
            "auto" => Ok(Self::Auto),
            "off" => Ok(Self::Off),
            other => other
                .parse()
                .ok()
                .filter(|band| *band < BANDS)
                .map(Self::Set)
                .ok_or_else(|| {
                    NodeError::Config(format!(
                        "line {line}: zone must be auto, off or 0 to 5, found {value:?}"
                    ))
                }),
        }
    }
}

/// What this machine says of where it is, to the account's machines alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Locate {
    /// Nothing.
    #[default]
    Off,
    /// To about ten kilometres, rounded before it leaves the machine.
    Approximate,
    /// As its system knows it.
    Exact,
}

/// The choices, with their word in the configuration.
pub const LOCATE: [(Locate, &str); 3] = [
    (Locate::Off, "off"),
    (Locate::Approximate, "approximate"),
    (Locate::Exact, "exact"),
];

impl Locate {
    /// The word this choice is written as.
    #[must_use]
    pub fn name(self) -> &'static str {
        LOCATE
            .iter()
            .find(|(choice, _)| *choice == self)
            .map_or("off", |(_, word)| word)
    }

    /// The choice a word names, or `None`.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        LOCATE
            .iter()
            .find(|(_, name)| *name == word.trim())
            .map(|(choice, _)| *choice)
    }
}

/// The `locate` line, or why it is wrong.
fn parse_locate(value: &str, line: usize) -> Result<Locate> {
    Locate::parse(value).ok_or_else(|| {
        NodeError::Config(format!(
            "line {line}: locate must be off, approximate or exact, found {value:?}"
        ))
    })
}

/// The line of a switch, or why it is wrong.
fn parse_switch(key: &str, value: &str, line: usize) -> Result<bool> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(NodeError::Config(format!(
            "line {line}: {key} must be on or off, found {value:?}"
        ))),
    }
}

/// The band of the system's time zone.
fn system_band() -> Option<Band> {
    band_of(
        &jiff::tz::TimeZone::try_system().ok()?,
        jiff::Timestamp::now(),
    )
}

/// The band of `zone` by its standard offset, the smaller of two half a year
/// apart, so that a summer clock does not move a machine to the next band.
fn band_of(zone: &jiff::tz::TimeZone, now: jiff::Timestamp) -> Option<Band> {
    let later = now
        .checked_add(jiff::SignedDuration::from_hours(182 * 24))
        .ok()?;
    let offset = [now, later]
        .map(|at| zone.to_offset(at).seconds())
        .into_iter()
        .min()?;
    band_of_offset(offset.div_euclid(60))
}

/// The `placement` line, or why it is wrong.
fn parse_placement(value: &str, line: usize) -> Result<PlacementMode> {
    PlacementMode::parse(value).ok_or_else(|| {
        NodeError::Config(format!(
            "line {line}: placement must be everyone or measured, found {value:?}"
        ))
    })
}

/// The `host_availability` line, or why it is wrong.
fn parse_host_tier(value: &str, line: usize) -> Result<itsanas_placement::HostTier> {
    itsanas_placement::HostTier::parse(value).ok_or_else(|| {
        let words: Vec<&str> = itsanas_placement::TIERS
            .iter()
            .map(|(_, word)| *word)
            .collect();
        NodeError::Config(format!(
            "line {line}: host_availability must be one of {}, found {value:?}",
            words.join(", ")
        ))
    })
}

/// The `copies_where` line, or why it is wrong.
fn parse_where(value: &str, line: usize) -> Result<CopiesWhere> {
    CopiesWhere::parse(value).ok_or_else(|| {
        NodeError::Config(format!(
            "line {line}: copies_where must be anywhere, near, 2 or 3, found {value:?}"
        ))
    })
}

/// The `declared_availability` line, or why it is wrong.
fn parse_declared(value: &str, line: usize) -> Result<Option<itsanas_placement::PerMille>> {
    itsanas_placement::HostTier::parse_declared(value).ok_or_else(|| {
        NodeError::Config(format!(
            "line {line}: declared_availability must be off, 90, 95, 99 or 99.9, found {value:?}"
        ))
    })
}

/// One line of how this account's copies are placed, or `false` if it is
/// not one of them.
pub(super) fn line(config: &mut Config, key: &str, value: &str, number: usize) -> Result<bool> {
    match key {
        "placement" => config.placement = parse_placement(value, number + 1)?,
        "host_availability" => config.host_tier = parse_host_tier(value, number + 1)?,
        "declared_availability" => {
            config.declared_availability = parse_declared(value, number + 1)?;
        }
        "copies_where" => config.copies_where = parse_where(value, number + 1)?,
        "zone" => config.zone = ZoneChoice::parse(value, number + 1)?,
        "locate" => config.locate = parse_locate(value, number + 1)?,
        "country" => {
            config.country = CountryChoice::line(value, number + 1)?;
        }
        "answer_locate" => config.answer_locate = parse_switch("answer_locate", value, number + 1)?,
        "tended" => config.tended = parse_switch("tended", value, number + 1)?.into(),
        _ => return Ok(false),
    }
    Ok(true)
}

/// Write to `out` what was chosen, and nothing that was not.
pub(super) fn render(config: &Config, out: &mut String) {
    // Same rule as `updates`: an older binary refuses the key, so a node
    // that never chose measured placement must not write it.
    if config.placement != PlacementMode::default() {
        let _ = writeln!(out, "placement = {}", config.placement.name());
    }
    // Written only when chosen, as above.
    if config.host_tier != itsanas_placement::HostTier::Cheapest {
        let _ = writeln!(out, "host_availability = {}", config.host_tier.name());
    }
    if let Some(level) = config.declared_availability {
        let word = itsanas_placement::HostTier::AtLeast(level).name();
        let _ = writeln!(out, "declared_availability = {word}");
    }
    if config.copies_where != CopiesWhere::Anywhere {
        let _ = writeln!(out, "copies_where = {}", config.copies_where.name());
    }
    match config.zone {
        ZoneChoice::Auto => {}
        ZoneChoice::Off => out.push_str("zone = off\n"),
        ZoneChoice::Set(band) => {
            let _ = writeln!(out, "zone = {band}");
        }
    }
    if config.locate != Locate::Off {
        let _ = writeln!(out, "locate = {}", config.locate.name());
    }
    if config.answer_locate {
        out.push_str("answer_locate = on\n");
    }
    if config.tended == Tended::Allowed {
        out.push_str("tended = on\n");
    }
    if config.country != CountryChoice::Auto {
        let _ = writeln!(out, "country = {}", config.country);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hosts_availability_is_cheapest_unless_chosen_and_survives_a_save() {
        let plain = Config::parse("").unwrap();
        assert_eq!(plain.host_tier, itsanas_placement::HostTier::Cheapest);
        assert!(
            !plain.render().contains("host_availability"),
            "a node that never chose a level writes a key an older binary refuses"
        );
        let chosen = Config::parse("host_availability = 99").unwrap();
        assert_eq!(chosen.host_tier, itsanas_placement::HostTier::AtLeast(990));
        assert_eq!(
            Config::parse(&chosen.render()).unwrap().host_tier,
            chosen.host_tier
        );
        let wrong = Config::parse("host_availability = 99.99")
            .unwrap_err()
            .to_string();
        assert!(
            wrong.contains("cheapest, 90, 95, 99, 99.9, best"),
            "{wrong}"
        );
    }

    #[test]
    fn a_country_is_written_only_when_chosen_and_a_save_keeps_it() {
        let plain = Config::parse("").unwrap();
        assert_eq!(plain.country, CountryChoice::Auto);
        assert!(!plain.render().contains("country"));
        let told = Config::parse("country = pt").unwrap();
        assert!(told.render().contains("country = PT\n"));
        assert_eq!(Config::parse(&told.render()).unwrap().country, told.country);
        let silent = Config::parse("country = off").unwrap();
        assert_eq!(silent.country, CountryChoice::Off);
        assert!(silent.render().contains("country = off\n"));
        for wrong in ["Portugal", "ZZ", ""] {
            assert!(Config::parse(&format!("country = {wrong}")).is_err());
        }
    }

    #[test]
    fn a_machine_declares_nothing_unless_it_says_so_and_a_save_keeps_it() {
        let plain = Config::parse("").unwrap();
        assert_eq!(plain.declared_availability, None);
        assert!(!plain.render().contains("declared_availability"));
        let declared = Config::parse("declared_availability = 99.9").unwrap();
        assert_eq!(declared.declared_availability, Some(999));
        assert_eq!(
            Config::parse(&declared.render())
                .unwrap()
                .declared_availability,
            Some(999)
        );
        assert_eq!(
            Config::parse("declared_availability = off")
                .unwrap()
                .declared_availability,
            None
        );
        for wrong in ["best", "cheapest", "99.99", "yes"] {
            assert!(
                Config::parse(&format!("declared_availability = {wrong}")).is_err(),
                "{wrong} was taken as a declaration"
            );
        }
    }

    #[test]
    fn where_this_machine_is_stays_unsaid_until_chosen() {
        let plain = Config::parse("").unwrap();
        assert_eq!(plain.locate, Locate::Off);
        assert!(!plain.render().contains("locate"));
        for (choice, word) in LOCATE {
            let chosen = Config::parse(&format!("locate = {word}")).unwrap();
            assert_eq!(chosen.locate, choice);
            assert_eq!(Config::parse(&chosen.render()).unwrap().locate, choice);
        }
        assert!(Config::parse("locate = on").is_err());
    }

    /// Off unless written here, and kept across a save. Sabotage: render
    /// nothing for it.
    #[test]
    fn answering_where_this_machine_is_is_off_until_chosen_and_kept() {
        let plain = Config::parse("").unwrap();
        assert!(!plain.answer_locate);
        assert!(!Config::default().answer_locate);
        assert!(!plain.render().contains("answer_locate"));
        let chosen = Config::parse("locate = exact\nanswer_locate = on").unwrap();
        assert!(chosen.answer_locate);
        assert!(Config::parse(&chosen.render()).unwrap().answer_locate);
        assert!(!Config::parse("answer_locate = off").unwrap().answer_locate);
        assert!(Config::parse("answer_locate = yes").is_err());
        assert!(plain.tended == Tended::Refused && !plain.render().contains("tended"));
        let tended = Config::parse("tended = on").unwrap();
        assert_eq!(tended.tended, Tended::Allowed);
        assert_eq!(
            Config::parse(&tended.render()).unwrap().tended,
            Tended::Allowed
        );
        assert!(Config::parse("tended = yes").is_err());
    }

    #[test]
    fn where_copies_go_and_the_zone_are_written_only_when_chosen() {
        let plain = Config::parse("").unwrap();
        assert_eq!(plain.copies_where, CopiesWhere::Anywhere);
        assert_eq!(plain.zone, ZoneChoice::Auto);
        assert!(!plain.render().contains("copies_where"));
        assert!(!plain.render().contains("zone"));
        let chosen = Config::parse("copies_where = 3\nzone = 5").unwrap();
        assert_eq!(chosen.copies_where, CopiesWhere::Bands(3));
        assert_eq!(chosen.zone.band(), Some(5));
        let again = Config::parse(&chosen.render()).unwrap();
        assert_eq!(again.copies_where, chosen.copies_where);
        assert_eq!(again.zone, chosen.zone);
        let silent = Config::parse("zone = off").unwrap();
        assert_eq!(silent.zone.band(), None);
        assert!(silent.render().contains("zone = off"));
        for wrong in ["copies_where = 4", "zone = 6", "zone = Paris"] {
            assert!(Config::parse(wrong).is_err(), "{wrong} was taken");
        }
    }

    /// Paris is in one band all year: its summer offset alone is the next
    /// band's, and every host of western Europe would have moved twice a year.
    /// Sabotage: take today's offset.
    #[test]
    fn a_summer_clock_moves_no_machine_to_another_band() {
        let paris = jiff::tz::TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        let south = jiff::tz::TimeZone::posix("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
        for day in ["2026-01-15T12:00:00Z", "2026-07-15T12:00:00Z"] {
            let day = day.parse().unwrap();
            assert_eq!(band_of(&paris, day), Some(2));
            assert_eq!(band_of(&south, day), Some(5));
        }
    }
}
