//! What of this machine is on no other machine yet, and how long sending it
//! takes at the pace measured: a first backup runs for days, and nothing told
//! one that advances from one that does not. A phone measures its rounds; a
//! computer reads its pace from two snapshots, by how much less was left.

use std::path::Path;

use itsanas_store::Coverage;

use crate::{error::Result, node::Node};

/// Where a machine keeps the pace of its last sending.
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
    /// Bytes of the account kept on this machine.
    pub on_disk: u64,
    pub bytes: u64,
    /// At the last pace measured; `None` without a recent one.
    pub seconds: Option<u64>,
}

impl Left {
    /// The line of `status`; nothing when every chunk is elsewhere.
    #[must_use]
    pub fn line(&self) -> String {
        if self.bytes == 0 {
            return String::new();
        }
        let time = self
            .seconds
            .map(|seconds| format!(", {} at the present pace", about(seconds)))
            .unwrap_or_default();
        format!(
            "  still to send  {} on no other machine yet{time}\n",
            crate::config::format_size(self.bytes)
        )
    }

    /// The words of the snapshot's first line, with their leading space, and
    /// the pace kept for the next: what `old`, the line before, had left.
    #[must_use]
    pub fn header_words(&self, home: &Path, old: &str, now: u64) -> String {
        use crate::safety::number_after;
        let then = number_after(old, "snapshot");
        // Less is left also when files are deleted: then less is kept too.
        let kept = number_after(old, "kept").is_some_and(|kept| self.on_disk >= kept);
        if let (Some((before, _)), Some(then), true) = (in_header(old), then, kept)
            && before > self.bytes
            && now > then
        {
            let rate = (before - self.bytes) / (now - then);
            if rate > 0 {
                note_rate(home, rate, now);
            }
        }
        if self.bytes == 0 {
            return String::new();
        }
        let seconds = self.seconds.unwrap_or(0);
        format!(" left {} {seconds} kept {}", self.bytes, self.on_disk)
    }
}

/// What a snapshot's first line says is left: the bytes, and the seconds when
/// a pace was known.
#[must_use]
pub fn in_header(header: &str) -> Option<(u64, Option<u64>)> {
    let mut words = header.split_whitespace().skip_while(|word| *word != "left");
    words.next()?;
    let bytes = words.next()?.parse().ok()?;
    let seconds = words.next()?.parse().ok()?;
    Some((bytes, (seconds > 0).then_some(seconds)))
}

/// A wait in the largest unit that fits, never less than a minute.
fn about(seconds: u64) -> String {
    match seconds {
        0..=5_399 => format!("about {} min", seconds.div_ceil(60).max(1)),
        5_400..=172_799 => format!("about {} h", (seconds + 1_800) / 3_600),
        _ => format!("about {} days", (seconds + 43_200) / 86_400),
    }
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

/// `part` of `whole` chunks, as a share of `on_disk` bytes.
fn share(on_disk: u64, part: usize, whole: usize) -> u64 {
    let bytes = u128::from(on_disk) * part as u128 / (whole.max(1) as u128);
    u64::try_from(bytes).unwrap_or(u64::MAX).min(on_disk)
}

/// About how many of the `on_disk` bytes have fewer copies elsewhere than the
/// account wants, at least one when any has: a phone warned of the whole
/// account over five chunks of fifty thousand (2026-12-30).
///
/// # Errors
///
/// If the index cannot be read.
pub(crate) fn short_bytes(node: &Node, coverage: &Coverage, on_disk: u64, now: u64) -> Result<u64> {
    let short = node.store.most_at_risk(crate::SAFE_COPIES + 1, now)?.count;
    let short = short.max(coverage.only_here);
    Ok(share(on_disk, short, coverage.live_chunks).max(u64::from(short > 0)))
}

/// The chunks no other machine holds, as a share of the `on_disk` bytes this
/// one keeps: an estimate, since reading each one's size would cost a walk of
/// the disk at every look.
#[must_use]
pub fn left(home: &Path, coverage: &Coverage, on_disk: u64, now: u64) -> Left {
    let bytes = share(on_disk, coverage.only_here, coverage.live_chunks);
    let seconds = pace(home, now)
        .filter(|_| bytes > 0)
        .map(|rate| (bytes / rate).max(1));
    Left {
        on_disk,
        bytes,
        seconds,
    }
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

    /// A computer reads its pace from two snapshots, and Settings reads both
    /// figures back. Sabotage: count a pace when more is left than before.
    #[test]
    fn red_team_a_computer_reads_its_pace_from_what_the_last_snapshot_had_left() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path();
        let now = 1_000_000;
        let some = |only_here, now| left(home, &coverage(only_here, 100), 4_000_000, now);
        let first = some(50, now).header_words(home, "", now);
        assert_eq!(first, " left 2000000 0 kept 4000000");
        assert_eq!(in_header(&first), Some((2_000_000, None)));

        let old = format!("snapshot {now} every 300{first} unseen 9 =left 5 5");
        let grown = some(75, now + 100).header_words(home, &old, now + 100);
        assert_eq!(in_header(&grown), Some((3_000_000, None)), "no pace yet");
        assert_eq!(some(75, now + 100).seconds, None, "more is left: no pace");

        let deleted = left(home, &coverage(25, 75), 3_000_000, now + 100);
        let _ = deleted.header_words(home, &old, now + 100);
        assert_eq!(some(25, now + 100).seconds, None, "deleted, not sent");

        let _ = some(25, now + 100).header_words(home, &old, now + 100);
        let later = some(25, now + 101);
        assert_eq!(later.seconds, Some(100), "1 MB sent in 100 s");
        assert!(later.line().contains("about 2 min at the present pace"));
        assert_eq!(some(0, now + 102).header_words(home, &old, now + 102), "");
        assert_eq!(some(0, now + 102).line(), "");
        assert_eq!(in_header("snapshot 5 every 300 copies 2 of 2"), None);
        assert_eq!(about(3 * 3_600), "about 3 h");
        assert_eq!(about(3 * 86_400), "about 3 days");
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
                on_disk: 4_000_000,
                bytes: 1_000_000,
                seconds: None
            }
        );
        note_rate(home, 10_000, now);
        assert_eq!(said(now + 60).seconds, Some(100));
        assert_eq!(said(now + FRESH + 1).seconds, None, "yesterday's pace");
        assert_eq!(said(now - 1).seconds, None, "a clock set back");
        assert_eq!(left(home, &coverage(0, 100), 4_000_000, now).bytes, 0);
        assert_eq!(left(home, &coverage(0, 0), 0, now), Left::default());
        std::fs::write(home.join(PACE), "0 1000000").expect("write");
        assert_eq!(said(now).seconds, None, "a pace of nothing");
    }
}
