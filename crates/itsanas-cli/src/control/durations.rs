//! Durations and dates in words: what a person types for an interval or a
//! pause, and how the daemon says them back.

use super::{MAX_INTERVAL, MAX_PAUSE, MIN_INTERVAL, MIN_PAUSE, PLAIN_MIN};

/// A round pace a person chose: the slider's steps, `itsanas interval`, the
/// control file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Every {
    /// The daemon's own: `--interval`, else the sync policy.
    Auto,
    /// Every so many seconds.
    Seconds(u64),
    /// Application mode's fastest ([`super::APP_LIVE`]).
    Live,
}

/// The slider's steps, slowest first, on every platform: the web page and the
/// phone are served this table, never a copy of it. The last two need
/// application mode ([`Every::needs_app_mode`]).
pub const STEPS: [Every; 15] = [
    Every::Auto,
    Every::Seconds(86_400),
    Every::Seconds(43_200),
    Every::Seconds(21_600),
    Every::Seconds(7_200),
    Every::Seconds(3_600),
    Every::Seconds(1_800),
    Every::Seconds(900),
    Every::Seconds(600),
    Every::Seconds(300),
    Every::Seconds(180),
    Every::Seconds(120),
    Every::Seconds(60),
    Every::Seconds(30),
    Every::Live,
];

impl Every {
    /// Whether only a machine in application mode may choose it: under a
    /// minute, or live.
    #[must_use]
    pub const fn needs_app_mode(self) -> bool {
        match self {
            Self::Auto => false,
            Self::Live => true,
            Self::Seconds(seconds) => seconds < PLAIN_MIN.as_secs(),
        }
    }

    /// What [`parse_every`] reads back: `auto`, `live`, or seconds.
    #[must_use]
    pub fn word(self) -> String {
        match self {
            Self::Auto => "auto".to_owned(),
            Self::Live => "live".to_owned(),
            Self::Seconds(seconds) => seconds.to_string(),
        }
    }

    /// In words: `auto`, `live`, `10 min`, `1 day`; [`parse_every`] reads it
    /// back too.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::Auto => "auto".to_owned(),
            Self::Live => "live".to_owned(),
            Self::Seconds(seconds) => describe_every(seconds),
        }
    }
}

/// The last second of the year 9999. A pause ending later has no date worth
/// printing, and the date arithmetic below stays far from any overflow.
const LAST_DATED_SECOND: u64 = 253_402_300_799;

/// Read `10m`, `1h`, `90s`, `1d`, `1 day`, a bare number of seconds, `auto` or
/// `live`, for a machine in application mode (`app`) or not.
///
/// # Errors
///
/// Anything else, and anything outside its bounds: [`PLAIN_MIN`] (or
/// [`MIN_INTERVAL`] in application mode) to [`MAX_INTERVAL`]. Said at the
/// command line rather than clamped there, so the person learns the bound
/// instead of getting a number they did not type; what only application mode
/// allows says so.
pub fn parse_every(text: &str, app: bool) -> Result<Every, String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("auto") {
        return Ok(Every::Auto);
    }
    let every = if text.eq_ignore_ascii_case("live") {
        Every::Live
    } else {
        Every::Seconds(seconds_in(text).ok_or_else(|| {
            format!("`{text}` is not a duration: say 1m, 10m, 1h, 1d, auto, or live")
        })?)
    };
    let floor = if app { MIN_INTERVAL } else { PLAIN_MIN };
    match every {
        Every::Seconds(seconds)
            if seconds < floor.as_secs() || seconds > MAX_INTERVAL.as_secs() =>
        {
            if !app && seconds >= MIN_INTERVAL.as_secs() && seconds < floor.as_secs() {
                return Err(needs_app_mode(&describe_every(seconds)));
            }
            Err(format!(
                "{} is outside what a daemon can be asked for: between {} and {}",
                describe_every(seconds),
                describe_every(floor.as_secs()),
                describe_every(MAX_INTERVAL.as_secs()),
            ))
        }
        Every::Live if !app => Err(needs_app_mode("live")),
        every => Ok(every),
    }
}

fn needs_app_mode(what: &str) -> String {
    format!(
        "{what} needs application mode (`itsanas app on`): a round dials every machine the \
         account knows, so outside it once a minute is the most a machine asks of the others"
    )
}

/// Read how long `itsanas pause --for` lasts: `30m`, `2h`, `1d`, in seconds.
///
/// # Errors
///
/// Anything else, and anything outside [`MIN_PAUSE`]..=[`MAX_PAUSE`], said
/// with the bounds and the way to pause with no end.
pub fn parse_pause(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let seconds =
        seconds_in(text).ok_or_else(|| format!("`{text}` is not a duration: say 30m, 2h or 1d"))?;
    if seconds < MIN_PAUSE.as_secs() || seconds > MAX_PAUSE.as_secs() {
        return Err(format!(
            "a pause lasts between {} and {}; `itsanas pause` with no --for lasts until \
             `itsanas resume`",
            describe_every(MIN_PAUSE.as_secs()),
            describe_every(MAX_PAUSE.as_secs()),
        ));
    }
    Ok(seconds)
}

/// `90s`, `10m`/`10min`, `2h`, `1d` or bare seconds; `None` for anything else or
/// a number too large to be seconds.
fn seconds_in(text: &str) -> Option<u64> {
    let (digits, unit) = text
        .find(|c: char| !c.is_ascii_digit())
        .map_or((text, ""), |at| text.split_at(at));
    let scale = match unit.trim() {
        "" | "s" => 1,
        "m" | "min" => 60,
        "h" => 3600,
        "d" | "day" | "days" => 86_400,
        _ => return None,
    };
    digits.parse::<u64>().ok()?.checked_mul(scale)
}

/// A wait in words, rounded up to the minute so "in 0 min" is never said of a
/// pause that still holds: `5 min`, `2 h 5 min`, `3 days`.
#[must_use]
pub fn describe_wait(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    match minutes {
        0..=119 => format!("{minutes} min"),
        120..=2879 if minutes.is_multiple_of(60) => format!("{} h", minutes / 60),
        120..=2879 => format!("{} h {} min", minutes / 60, minutes % 60),
        _ => format!("{} days", minutes / 1440),
    }
}

/// A Unix time as `2026-10-06 14:30 UTC`; `None` past the year 9999.
///
/// UTC, and said so: the daemon of a headless machine has no reliable local
/// zone, and a tray shows the person's own clock itself. Days to a civil date
/// by Howard Hinnant's algorithm, in whole numbers only (no date crate for
/// one line of output).
#[must_use]
pub fn describe_moment(unix: u64) -> Option<String> {
    if unix > LAST_DATED_SECOND {
        return None;
    }
    let (days, second) = (unix / 86_400, unix % 86_400);
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    Some(format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        second / 3600,
        second % 3600 / 60
    ))
}

/// `600` -> `10 min`, for messages and the tray.
#[must_use]
pub fn describe_every(seconds: u64) -> String {
    match seconds {
        86_400 => "1 day".to_owned(),
        s if s % 86_400 == 0 && s > 0 => format!("{} days", s / 86_400),
        s if s % 3600 == 0 && s > 0 => format!("{} h", s / 3600),
        s if s % 60 == 0 && s > 0 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::Control;

    /// A wall clock for the tests: 2025-10-06, give or take.
    const NOW: u64 = 1_759_750_000;

    #[test]
    fn a_person_types_durations_and_learns_the_bounds() {
        assert_eq!(parse_every("10m", false), Ok(Every::Seconds(600)));
        assert_eq!(parse_every("1h", false), Ok(Every::Seconds(3600)));
        assert_eq!(parse_every("90", false), Ok(Every::Seconds(90)));
        assert_eq!(parse_every("1d", false), Ok(Every::Seconds(86_400)));
        assert_eq!(parse_every("AUTO", false), Ok(Every::Auto));
        let short = parse_every("5s", false).expect_err("below the floor");
        assert!(short.contains("1 min"), "{short}");
        let short = parse_every("5s", true).expect_err("below the floor");
        assert!(short.contains("30 s"), "{short}");
        assert!(parse_every("2d", false).is_err());
        assert!(parse_every("ten minutes", false).is_err());
        assert_eq!(describe_every(600), "10 min");
        assert_eq!(describe_every(90), "90 s");
        assert_eq!(describe_every(86_400), "1 day");
    }

    #[test]
    fn a_pause_is_asked_for_in_words_and_said_back_in_dates() {
        assert_eq!(parse_pause("1h"), Ok(3600));
        assert_eq!(parse_pause("8h"), Ok(8 * 3600));
        assert_eq!(parse_pause("1m"), Ok(60));
        assert_eq!(parse_pause("30d"), Ok(30 * 86_400));
        let short = parse_pause("30s").expect_err("below a minute");
        assert!(
            short.contains("1 min") && short.contains("30 days"),
            "{short}"
        );
        assert!(parse_pause("31d").is_err());
        assert!(parse_pause("99999999999999999999d").is_err());
        assert!(parse_pause("soon").is_err());
        assert_eq!(describe_moment(0).as_deref(), Some("1970-01-01 00:00 UTC"));
        assert_eq!(
            describe_moment(951_825_600).as_deref(),
            Some("2000-02-29 12:00 UTC")
        );
        assert_eq!(
            describe_moment(1_759_750_000).as_deref(),
            Some("2025-10-06 11:26 UTC")
        );
        assert_eq!(
            describe_moment(LAST_DATED_SECOND).as_deref(),
            Some("9999-12-31 23:59 UTC")
        );
        assert_eq!(describe_moment(u64::MAX), None);
        assert_eq!(describe_wait(1), "1 min");
        assert_eq!(describe_wait(3600), "60 min");
        assert_eq!(describe_wait(7200), "2 h");
        assert_eq!(describe_wait(7500), "2 h 5 min");
        assert_eq!(
            describe_wait(u64::MAX),
            format!("{} days", u64::MAX.div_ceil(60) / 1440)
        );
        let hour = Control {
            paused_since: Some(NOW),
            until: Some(NOW + 3600),
            ..Control::default()
        };
        assert_eq!(hour.lasts(NOW), "until 2025-10-06 12:26 UTC (in 60 min)");
        assert_eq!(Control::default().lasts(NOW), "until you resume");
    }

    /// 30 s and live are application mode's, refused outside it with the
    /// reason, and taken in it.
    #[test]
    fn thirty_seconds_and_live_need_application_mode() {
        for asked in ["30s", "45", "live"] {
            let refused = parse_every(asked, false).expect_err(asked);
            assert!(refused.contains("application mode"), "{asked}: {refused}");
            assert!(
                parse_every(asked, true).is_ok(),
                "{asked} refused in app mode"
            );
        }
        assert_eq!(parse_every("live", true), Ok(Every::Live));
        assert_eq!(parse_every("1m", false), Ok(Every::Seconds(60)));
        let steps: Vec<bool> = STEPS.iter().map(|step| step.needs_app_mode()).collect();
        assert_eq!(steps.iter().filter(|needs| **needs).count(), 2);
        assert!(steps[13] && steps[14], "the last two steps are the app's");
    }

    /// Every step of the slider reads back from what is posted and from its
    /// words, so the page, the phone and the terminal agree.
    #[test]
    fn every_slider_step_parses_and_describes_back() {
        for step in STEPS {
            for text in [step.word(), step.describe()] {
                assert_eq!(parse_every(&text, true), Ok(step), "`{text}`");
            }
        }
        let words: Vec<String> = STEPS.iter().map(|step| step.describe()).collect();
        assert_eq!(
            words,
            [
                "auto", "1 day", "12 h", "6 h", "2 h", "1 h", "30 min", "15 min", "10 min",
                "5 min", "3 min", "2 min", "1 min", "30 s", "live"
            ]
        );
    }
}
