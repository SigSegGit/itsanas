//! How long the loop leaves alone what it just found unchanged.
//!
//! With nothing to do, the loop read the folder, the whole index and the
//! vault's log every two seconds, and the whole ledger again every half minute
//! for the snapshot. On a small account that is milliseconds. On one of 32 000
//! chunks the index is 175 MB, past its 32 MB of cache: one daemon read 855 GB
//! in five hours, three of them held a two-core machine at twenty times its
//! load, and each then backed off from a load that was its own (2026-12-17).
//! So what costs more is done less often, and a change is still met at once:
//! the watcher, a round, or whoever asked for it calls for the next look.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use itsanas_crypto::{DeviceId, ObjectId};

use super::pledge::local;
use crate::node::Node;

/// Work done for no news may take one part in this many of the loop's time.
const SHARE: u32 = 20;
/// And in this many while the folder is watched: the look then only finds
/// what the watcher missed. On Windows, on battery, one look at 2,300 files
/// took ten seconds, and the share above was 5 % of a core for ever.
const WATCHED_SHARE: u32 = 100;

/// How long to leave alone what cost `cost` to find unchanged: never longer
/// than `longest`, a round, which looks at everything in any case.
pub(super) fn rest(cost: Duration, longest: Duration) -> Duration {
    cost.saturating_mul(SHARE).min(longest)
}

/// What decides whether a turn of the loop looks at the folder and the vault.
#[derive(Debug, Default)]
pub(super) struct PassPace {
    /// When they were last found as they were, and what it cost to see it.
    idle: Option<(Instant, Duration)>,
    /// The folder's watcher saw something since.
    pub(super) touched: bool,
    watched: bool,
    /// The ends of this account's logs in the vault, at the last turn: one
    /// moves when another machine pushed something here.
    heads: Vec<(DeviceId, ObjectId, u64)>,
}

impl PassPace {
    /// The pace over a folder that has a watcher, or not.
    pub(super) fn over(watched: bool) -> Self {
        Self {
            watched,
            ..Self::default()
        }
    }

    /// Whether this turn looks: the watcher, another machine's push, the
    /// hourly look at every byte or someone outside the loop
    /// ([`super::note_asked`]) calls for it, or it is time.
    pub(super) fn called_for(&mut self, node: &Node, deep: bool, longest: Duration) -> bool {
        let asked = local(node).asked.swap(false, Ordering::SeqCst);
        // A row for each device whose log is here: tens, not thousands.
        let heads = node.vault.heads_for(node.store.owner()).unwrap_or_default();
        let pushed = heads != self.heads;
        self.heads = heads;
        self.touched || asked || pushed || deep || self.due(Instant::now(), longest)
    }

    /// Whether to look again now, with nothing calling for it.
    pub(super) fn due(&self, now: Instant, longest: Duration) -> bool {
        let share = if self.watched { WATCHED_SHARE } else { SHARE };
        self.idle.is_none_or(|(at, cost)| {
            now.saturating_duration_since(at) >= cost.saturating_mul(share).min(longest)
        })
    }

    /// A look from `began` to `ended`. One that found something to do is
    /// followed at once: what it cost says nothing of an idle one, and a file
    /// still being written is to be looked at again.
    pub(super) fn looked(&mut self, began: Instant, ended: Instant, worked: bool) {
        self.idle = (!worked).then(|| (ended, ended.saturating_duration_since(began)));
        self.touched = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUND: Duration = Duration::from_secs(300);

    /// The passes an idle day of two-second turns runs, at `cost` each.
    fn spent_in_a_day(cost: Duration, watched: bool) -> Duration {
        let turn = Duration::from_secs(2);
        let start = Instant::now();
        let (mut now, mut spent) = (start, Duration::ZERO);
        let mut pace = PassPace::over(watched);
        while now < start + Duration::from_secs(24 * 3600) {
            if pace.due(now, ROUND) {
                pace.looked(now, now + cost, false);
                spent += cost;
                now += cost;
            }
            now += turn;
        }
        spent
    }

    /// Sabotage: look at every turn, whatever it costs.
    #[test]
    fn red_team_a_large_account_with_nothing_to_do_leaves_the_machine_alone() {
        let day = Duration::from_secs(24 * 3600);
        for cost in [Duration::from_millis(300), Duration::from_secs(2)] {
            for (watched, share) in [(false, SHARE), (true, WATCHED_SHARE)] {
                let spent = spent_in_a_day(cost, watched);
                assert!(
                    spent <= day / share,
                    "{spent:?} a day of looking at a folder nobody touched, at {cost:?} a look"
                );
            }
        }
    }

    /// What the Settings page changes shows in the folder at the next turn,
    /// and what it only reads, every two seconds while it is open, makes the
    /// loop read nothing. Sabotage: the desk says nothing, or every look does.
    #[test]
    fn red_team_a_change_from_outside_is_looked_at_next_turn_and_an_open_page_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let (node, phrase) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
        let now = Instant::now();
        let mut pace = PassPace::default();
        pace.looked(now, now + Duration::from_secs(60), false);
        let called = |pace: &mut PassPace| pace.called_for(&node, false, ROUND);
        assert!(!called(&mut pace), "nothing happened");

        crate::desk::carry_out_for_tests(&node, "trash").unwrap();
        assert!(
            !called(&mut pace),
            "an open page makes the loop read it all"
        );
        // Refused, for want of a path: it may have done the first of two.
        let _ = crate::desk::carry_out_for_tests(&node, "files.change");
        assert!(
            called(&mut pace),
            "a file deleted in Settings waits in the folder"
        );
        assert!(!called(&mut pace), "asked once, looked at for ever");

        let other = Node::restore(
            &dir.path().join("other"),
            "a passphrase",
            "camille",
            &phrase.0,
        )
        .unwrap()
        .store;
        other.write_file("from-elsewhere.txt", b"pushed").unwrap();
        other.flush_segment().unwrap();
        for segment in other.segments().unwrap() {
            node.vault.put_segment(&segment).unwrap();
        }
        assert!(called(&mut pace), "a file another machine pushed waits");
        assert!(!called(&mut pace), "pushed once, looked at for ever");

        pace.touched = true;
        assert!(called(&mut pace), "a file dropped in the folder waits");
    }

    /// Sabotage: wait after a look that found something, or past a round.
    #[test]
    fn a_small_account_is_looked_at_every_turn_and_any_once_a_round_or_after_a_change() {
        let now = Instant::now();
        let mut pace = PassPace::default();
        assert!(pace.due(now, ROUND), "the first look waits");

        let quick = now + Duration::from_millis(20);
        pace.looked(now, quick, false);
        assert!(pace.due(quick + Duration::from_secs(2), ROUND));

        let slow = now + Duration::from_secs(60);
        pace.looked(now, slow, false);
        assert!(!pace.due(slow + ROUND / 2, ROUND));
        assert!(pace.due(slow + ROUND, ROUND), "past a round without a look");

        pace.looked(now, slow, true);
        assert!(
            pace.due(slow, ROUND),
            "a file still being written waits for a whole round"
        );
    }
}
