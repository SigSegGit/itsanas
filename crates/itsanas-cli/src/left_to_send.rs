//! What of this phone is on no other machine yet, and how long sending it
//! takes at the pace measured: a first backup runs for days, and nothing told
//! one that advances from one that does not.

use std::path::Path;

use itsanas_store::Coverage;

/// Where a phone keeps the pace of its last sending.
const PACE: &str = "sending-pace";

/// A pace measured longer ago says nothing: the phone was on another network.
const FRESH: u64 = 2 * 3600;

/// Where a phone keeps when it last had its copies.
const SAFE_AT: &str = "safe-at";

/// How long a file just added has to reach the other machines before the
/// screen says the account is not safe: a round takes seconds, and the warning
/// came up at every file added.
const SETTLES_IN: u64 = 600;

/// Whether what is missing a copy only just came: the account had them all
/// less than [`SETTLES_IN`] ago. An account with nothing in it had none.
#[must_use]
pub fn settling(home: &Path, coverage: &Coverage, now: u64) -> bool {
    let last = std::fs::read_to_string(home.join(SAFE_AT))
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .filter(|at| *at <= now);
    if coverage.live_chunks == 0 || !coverage.meets(crate::SAFE_COPIES) {
        return last.is_some_and(|at| now - at < SETTLES_IN);
    }
    // Asked for at every look: not written at each.
    if last.is_none_or(|at| now - at >= 60) {
        let _ = crate::home_files::replace_quick(home, SAFE_AT, format!("{now}\n"));
    }
    false
}

/// What is left to send once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Left {
    pub bytes: u64,
    /// At the last pace measured; `None` without a recent one.
    pub seconds: Option<u64>,
}

/// Record that a round sent `rate` bytes a second to each machine. Best
/// effort, like the contact words beside it.
pub fn note_rate(home: &Path, rate: u64, now: u64) {
    let _ = crate::home_files::replace_quick(home, PACE, format!("{rate} {now}\n"));
}

fn pace(home: &Path, now: u64) -> Option<u64> {
    let words = std::fs::read_to_string(home.join(PACE)).ok()?;
    let (rate, at) = words.trim().split_once(' ')?;
    let at: u64 = at.parse().ok()?;
    (at <= now && now - at <= FRESH)
        .then(|| rate.parse().ok())
        .flatten()
        .filter(|rate| *rate > 0)
}

/// The chunks no other machine holds, as a share of the `on_disk` bytes this
/// one keeps: an estimate, since reading each one's size would cost a walk of
/// the disk at every look.
#[must_use]
pub fn left(home: &Path, coverage: &Coverage, on_disk: u64, now: u64) -> Left {
    let share = |part: usize, whole: usize| {
        let bytes = u128::from(on_disk) * part as u128 / (whole.max(1) as u128);
        u64::try_from(bytes).unwrap_or(u64::MAX).min(on_disk)
    };
    let bytes = share(coverage.only_here, coverage.live_chunks);
    let seconds = pace(home, now)
        .filter(|_| bytes > 0)
        .map(|rate| (bytes / rate).max(1));
    Left { bytes, seconds }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coverage(only_here: usize, live_chunks: usize) -> Coverage {
        Coverage {
            complete_elsewhere: 0,
            claimed_elsewhere: 0,
            stale_records: 0,
            live_chunks,
            only_here,
            largest_share: 0,
            distinct_holders: 0,
        }
    }

    /// A file just added is on its way, not a danger; the danger is said when it
    /// lasts, and at once on an account that never had its copies. Sabotage:
    /// take an empty account for one that had them.
    #[test]
    fn red_team_not_safe_is_said_when_it_lasts_and_never_hidden_on_a_new_account() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let now = 1_000_000;
        let copies = |live_chunks, copies| Coverage {
            complete_elsewhere: copies,
            ..coverage(0, live_chunks)
        };
        assert!(!settling(home, &copies(0, 0), now));
        assert!(
            !settling(home, &copies(5, 0), now + 1),
            "the first file of an account with no other machine reads as on its way"
        );
        assert!(!settling(home, &copies(5, crate::SAFE_COPIES), now + 2));
        assert!(
            settling(home, &copies(6, 0), now + 10),
            "a file added a moment ago reads as a danger"
        );
        assert!(
            !settling(home, &copies(6, 0), now + 2 + SETTLES_IN),
            "copies missing for ten minutes are not said"
        );
        assert!(!settling(home, &copies(6, 0), now), "a clock set back");
    }

    /// Sabotage: give a time from a pace measured yesterday.
    #[test]
    fn what_is_left_is_said_with_a_time_only_from_a_recent_pace() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let now = 1_000_000;
        let some = coverage(25, 100);
        let said = |now| left(home, &some, 4_000_000, now);
        assert_eq!(
            said(now),
            Left {
                bytes: 1_000_000,
                seconds: None
            }
        );
        note_rate(home, 10_000, now);
        assert_eq!(said(now + 60).seconds, Some(100));
        assert_eq!(said(now + FRESH + 1).seconds, None, "yesterday's pace");
        assert_eq!(said(now - 1).seconds, None, "a clock set back");
        assert_eq!(
            left(home, &coverage(0, 100), 4_000_000, now),
            Left::default()
        );
        assert_eq!(left(home, &coverage(0, 0), 0, now), Left::default());
        std::fs::write(home.join(PACE), "0 1000000").expect("write");
        assert_eq!(said(now).seconds, None, "a pace of nothing");
    }
}
