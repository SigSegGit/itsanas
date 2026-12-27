//! Whether this machine ever reaches a machine it rents room on. One the
//! coordinators find there may still be one it cannot dial: a copy that is paid
//! for, and is nowhere.

use std::path::{Path, PathBuf};

use itsanas_crypto::DeviceId;

const DAY: u64 = 86_400;

/// Days in a row on which this machine was on the network and did not reach it
/// before it is left. A host that is away has been said to be by then, and what
/// it had at stake is spent: this one keeps it.
const LEFT_AFTER: u32 = 10;

fn path(home: &Path, host: DeviceId) -> PathBuf {
    home.join(format!("met-{}", host.to_hex()))
}

/// The days in a row without it, the last day counted, and the last it was met.
fn read(home: &Path, host: DeviceId) -> (u32, u64, u64) {
    let text = std::fs::read_to_string(path(home, host)).unwrap_or_default();
    let mut all = text.split_whitespace().map(|part| part.parse().ok());
    let mut next = || all.next().flatten().unwrap_or(0);
    let (missed, counted, met) = (next(), next(), next());
    (u32::try_from(missed).unwrap_or(0), counted, met)
}

fn write(home: &Path, host: DeviceId, (missed, counted, met): (u32, u64, u64)) {
    // Not written, the day is counted again: it is left later.
    let _ = std::fs::write(path(home, host), format!("{missed} {counted} {met}"));
}

/// A session with `host` began.
pub fn met(home: &Path, host: DeviceId, now: u64) {
    let (missed, counted, last) = read(home, host);
    if missed > 0 || last != now / DAY {
        write(home, host, (0, counted, now / DAY));
    }
}

/// This machine reaches a coordinator at `now`: whether it has reached `host`
/// since the day before it last did.
pub(crate) fn count(home: &Path, host: DeviceId, now: u64) {
    let (missed, counted, met) = read(home, host);
    let today = now / DAY;
    if today <= counted {
        return;
    }
    // The first day says nothing: it was rented a moment ago.
    let missed = if counted == 0 || met >= counted {
        0
    } else {
        missed + 1
    };
    write(home, host, (missed, today, met));
}

/// For how many days this machine was there and did not reach `host`.
#[must_use]
pub fn missed(home: &Path, host: DeviceId) -> u32 {
    read(home, host).0
}

/// Whether `host` is not to be waited for any longer.
pub(crate) fn never_met(home: &Path, host: DeviceId) -> bool {
    missed(home, host) >= LEFT_AFTER
}

/// It rents nothing on `host` any more.
pub(crate) fn forget(home: &Path, host: DeviceId) {
    let _ = std::fs::remove_file(path(home, host));
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 20_000 * DAY;

    /// Sabotages: count the days this machine was off; never count.
    #[test]
    fn red_team_only_days_this_machine_was_there_count() {
        let dir = tempfile::tempdir().unwrap();
        let (home, host) = (dir.path(), DeviceId::from_bytes([1; 32]));
        let at = |day: u64| {
            for hour in [1, 9] {
                count(home, host, NOW + day * DAY + hour * 3_600);
            }
        };
        at(0);
        // Off for a month, and on for a day.
        at(30);
        assert_eq!(missed(home, host), 1);
        assert!(!never_met(home, host));
        met(home, host, NOW + 30 * DAY);
        at(31);
        assert_eq!(missed(home, host), 0, "it was met the day before");
        (32..41).for_each(at);
        assert!(!never_met(home, host));
        at(41);
        assert!(never_met(home, host));
        met(home, host, NOW + 41 * DAY);
        assert!(!never_met(home, host), "back, and it is left");
    }
}
