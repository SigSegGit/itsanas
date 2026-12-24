//! What room given at a price would cost, in test credits: what a host kept
//! for each account over a period, and what of it the account owes.
//!
//! No money moves and nothing is refused for a debt: a price is a number a
//! giver writes, and this is the sum. Each side keeps its own count, hour by
//! hour. The host counts what it holds. The account counts what its own
//! ledger says the machine holds, for the part of the time that machine
//! answered, and owes no more than the host asks for.
//!
//! The counts of the last periods are kept: a month that ended is a statement
//! both sides can read again.

use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::{DeviceId, UserId};

/// How long a period lasts: thirty days, counted from 1970 so that both sides
/// mean the same one.
pub const PERIOD: u64 = 30 * 24 * 60 * 60;

/// How many periods that ended are kept.
pub const KEPT: u64 = 12;

/// How often the count is written: an idle machine writes it once an hour.
const STEP: u64 = 60 * 60;

/// The longest gap a host counts at once. A machine that was off kept the
/// bytes but served nobody.
const MOST: u64 = 2 * STEP;

/// One terabyte, in mebibytes.
const TB: u128 = 1_000_000_000_000 / (1 << 20);

/// The file in the home: a [`Count`] a line.
const METER: &str = "room-meter";

/// What was kept over one period, as this node counted it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    /// The other account: the one kept for, or the one whose machine keeps.
    pub account: UserId,
    /// That machine; `None` for what this one keeps for `account`.
    pub device: Option<DeviceId>,
    /// Which thirty days since 1970.
    pub period: u64,
    /// In mebibyte seconds.
    pub used: u64,
    /// The same, each at the price of its hour.
    due: u128,
    /// What the other side says it kept; `None` for this machine's own count.
    said: Option<u64>,
    held: u64,
    at: u64,
}

impl Count {
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let or_none = |word: &str| (word != "-").then(|| word.to_owned());
        Some(Self {
            account: words.next()?.parse().ok()?,
            device: match or_none(words.next()?) {
                Some(id) => Some(id.parse().ok()?),
                None => None,
            },
            period: words.next()?.parse().ok()?,
            used: words.next()?.parse().ok()?,
            due: words.next()?.parse().ok()?,
            said: match or_none(words.next()?) {
                Some(said) => Some(said.parse().ok()?),
                None => None,
            },
            held: words.next()?.parse().ok()?,
            at: words.next()?.parse().ok()?,
        })
    }

    /// What it comes to, in thousandths of a test credit.
    #[must_use]
    pub fn cost(&self) -> u64 {
        let cost = self.due / (TB * u128::from(PERIOD));
        let asked = match self.said {
            Some(said) if said < self.used => {
                cost * u128::from(said) / u128::from(self.used.max(1))
            }
            _ => cost,
        };
        u64::try_from(asked).unwrap_or(u64::MAX)
    }

    /// The bytes kept on average over a whole period.
    #[must_use]
    pub const fn average(&self) -> u64 {
        (self.used / PERIOD).saturating_mul(1 << 20)
    }
}

/// Every count kept in `home`, this period's and those of the last ones.
#[must_use]
pub fn counts(home: &Path) -> Vec<Count> {
    std::fs::read_to_string(home.join(METER))
        .map(|text| text.lines().filter_map(Count::parse).collect())
        .unwrap_or_default()
}

/// Count that `held` bytes are kept here for `account` at `now`, at `price`
/// thousandths of a test credit a terabyte a period; the mebibyte seconds of
/// this period so far.
#[must_use]
pub fn given(home: &Path, account: UserId, held: u64, price: u64, now: u64) -> u64 {
    add(home, (account, None), price, None, now, |_, since| {
        (held, (held >> 20).saturating_mul(since.min(MOST)))
    })
}

/// Count what `device`, a machine of `account`, keeps for this one at `now`.
/// It says `said` for the period; `proved` gives what the ledger proves it
/// holds and the part of the time it answered, in thousandths, and is asked
/// for once an hour at most.
pub fn taken(
    home: &Path,
    (account, device): (UserId, DeviceId),
    (price, said): (u64, u64),
    now: u64,
    proved: impl FnOnce() -> (u64, u16),
) {
    let who = (account, Some(device));
    // It counts at its rounds: what it says as a period begins is the last
    // one's whole figure.
    let said = (now % PERIOD >= MOST).then_some(said);
    let _ = add(home, who, price, said, now, |before, since| {
        let (held, answered) = proved();
        // Of two proofs the smaller: what came since the last one was not
        // there all along.
        let kept = u128::from(held.min(before) >> 20) * u128::from(since);
        let kept = kept * u128::from(answered.min(1000)) / 1000;
        (held, u64::try_from(kept).unwrap_or(u64::MAX))
    });
}

/// Add to the count of `who` what `more` makes of the bytes held last time
/// and the seconds since: the bytes held now, and the mebibyte seconds.
fn add(
    home: &Path,
    who: (UserId, Option<DeviceId>),
    price: u64,
    said: Option<u64>,
    now: u64,
    more: impl FnOnce(u64, u64) -> (u64, u64),
) -> u64 {
    let period = now / PERIOD;
    let mut rows = counts(home);
    let of = |row: &Count| (row.account, row.device) == who && row.period == period;
    let before = rows.iter().position(of);
    let had = before.map(|at| rows[at]);
    let since = had.and_then(|had| now.checked_sub(had.at));
    if let Some(had) = had
        && since.is_some_and(|since| since < STEP)
    {
        return had.used;
    }
    let (held, more) = more(had.map_or(0, |had| had.held), since.unwrap_or(0));
    let row = Count {
        account: who.0,
        device: who.1,
        period,
        used: had.map_or(0, |had| had.used).saturating_add(more),
        due: had
            .map_or(0, |had| had.due)
            .saturating_add(u128::from(more) * u128::from(price)),
        // A machine that lost its count, or gives no room any more, says less
        // than it did: what it kept until then is owed all the same.
        said: said.max(had.and_then(|had| had.said)),
        held,
        at: now,
    };
    if let Some(at) = before {
        rows[at] = row;
    } else {
        rows.retain(|row| row.period.saturating_add(KEPT) >= period);
        rows.push(row);
    }
    write(home, &rows);
    row.used
}

fn write(home: &Path, rows: &[Count]) {
    let mut text = String::new();
    for row in rows {
        let device = row.device.map_or("-".to_owned(), |id| id.to_string());
        let said = row.said.map_or("-".to_owned(), |said| said.to_string());
        let _ = writeln!(
            text,
            "{} {device} {} {} {} {said} {} {}",
            row.account, row.period, row.used, row.due, row.held, row.at
        );
    }
    // Best effort: a count that is lost is a period that costs less.
    let _ = crate::files::replace_quick(&home.join(METER), text);
}

/// What `bytes` kept a whole period cost at `price` thousandths of a test
/// credit a terabyte, in thousandths.
#[must_use]
pub fn whole(bytes: u64, price: u64) -> u64 {
    let cost = u128::from(bytes >> 20) * u128::from(price) / TB;
    u64::try_from(cost).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERA: u64 = 1_000_000_000_000;
    const START: u64 = 700 * PERIOD;

    fn alice() -> UserId {
        UserId::from_bytes([1; 32])
    }

    fn nas() -> DeviceId {
        DeviceId::from_bytes([2; 32])
    }

    /// The counts of the period `now` is in, `(mebibyte seconds, cost)`.
    fn at(home: &Path, now: u64) -> (u64, u64) {
        counts(home)
            .iter()
            .find(|row| row.period == now / PERIOD)
            .map_or((0, 0), |row| (row.used, row.cost()))
    }

    /// Sabotage: count a gap whole, or forget what was counted before.
    #[test]
    fn red_team_a_machine_that_was_off_is_not_paid_for_the_gap() {
        let dir = tempfile::tempdir().unwrap();
        let count = |now| given(dir.path(), alice(), 1000 << 20, 1, now);
        assert_eq!(count(START), 0);
        assert_eq!(count(START + 60), 0, "too soon");
        assert_eq!(count(START + STEP), 1000 * STEP);
        let after = count(START + 100 * STEP);
        assert_eq!(after, 1000 * (STEP + MOST), "ninety-nine hours off");
        assert_eq!(count(START + PERIOD), 0, "a new period starts from nothing");
    }

    /// The account's own count is what it owes on. Sabotage: believe the
    /// host's count, ignore the hours it was off, or count what just came as
    /// there all along.
    #[test]
    fn red_team_a_host_is_owed_no_more_than_it_proves_and_answers_for() {
        let owed = |said: u64, answered: u16, proofs: [u64; 2]| {
            let dir = tempfile::tempdir().unwrap();
            for (now, held) in [START, START + PERIOD - 1].into_iter().zip(proofs) {
                let who = (alice(), nas());
                taken(dir.path(), who, (2000, said), now, || (held, answered));
            }
            at(dir.path(), START).1
        };
        let true_count = (TERA >> 20) * PERIOD;
        assert_eq!(owed(true_count, 1000, [TERA, TERA]), 1999);
        assert_eq!(owed(true_count, 500, [TERA, TERA]), 999, "half the time");
        assert_eq!(
            owed(u64::MAX, 1000, [TERA / 10, TERA / 10]),
            199,
            "a host was owed for bytes it does not prove it holds"
        );
        assert_eq!(
            owed(u64::MAX, 1000, [TERA / 10, TERA]),
            199,
            "what came last is owed for the whole month"
        );
        let modest = owed(true_count / 4, 1000, [TERA, TERA]);
        assert!((499..=500).contains(&modest), "more than asked: {modest}");
    }

    /// The room is taken back, or the host reinstalled, in the last days.
    /// Sabotage: believe the last figure said alone.
    #[test]
    fn red_team_a_host_that_forgets_its_count_leaves_the_month_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let hour = |hour: u64, said| {
            let who = (alice(), nas());
            taken(
                dir.path(),
                who,
                (2_000_000, said),
                START + hour * STEP,
                || (TERA, 1000),
            );
            at(dir.path(), START).1
        };
        hour(0, 0);
        let owed = hour(10, u64::MAX);
        assert!(owed > 0);
        assert!(hour(11, 0) >= owed, "the month became free");
    }

    /// Sabotage: believe what is said in the first minutes of a period.
    #[test]
    fn red_team_last_months_figure_is_not_what_the_new_month_may_cost() {
        let dir = tempfile::tempdir().unwrap();
        let price = 2_000_000;
        let hour = (TERA >> 20) * STEP;
        for (now, said) in [(START + 5, 720 * hour), (START + 10 * STEP, hour)] {
            let who = (alice(), nas());
            taken(dir.path(), who, (price, said), now, || (TERA, 1000));
        }
        let owed = at(dir.path(), START).1;
        assert!(owed > 0 && owed <= whole(TERA, price) / 720 + 1, "{owed}");
    }

    /// Sabotage: price the whole period at the last price said.
    #[test]
    fn red_team_a_price_raised_later_is_not_paid_for_the_hours_before() {
        let dir = tempfile::tempdir().unwrap();
        for hour in 0..=300 {
            let price = if hour <= 299 { 2000 } else { 2_000_000 };
            let _ = given(dir.path(), alice(), TERA, price, START + hour * STEP);
        }
        let hour = whole(TERA, 1000 * 2000) / 720;
        let before = whole(TERA, 2000) * 299 / 720;
        let cost = at(dir.path(), START).1;
        assert!(cost.abs_diff(before + hour) <= 2, "{cost}");
    }

    /// A period that ended can be read again, for a year. Sabotage: keep the
    /// current one alone, or all of them for ever.
    #[test]
    fn a_month_that_ended_stays_as_a_statement_for_a_year() {
        let dir = tempfile::tempdir().unwrap();
        for month in 0..20 {
            let start = START + month * PERIOD;
            for hour in 0..3 {
                let _ = given(dir.path(), alice(), TERA, 1000, start + hour * STEP);
            }
        }
        let kept: Vec<u64> = counts(dir.path()).iter().map(|row| row.period).collect();
        assert_eq!(kept, (707..720).collect::<Vec<_>>());
        assert!(counts(dir.path()).iter().all(|row| row.cost() == 2));
        assert_eq!(counts(dir.path())[0].average() >> 30, (TERA / 360) >> 30);
        std::fs::write(dir.path().join(METER), "of another release\n").unwrap();
        assert_eq!(counts(dir.path()), []);
    }

    /// Sabotage: write the file at each round.
    #[test]
    fn the_ledger_is_asked_and_the_count_written_once_an_hour() {
        let dir = tempfile::tempdir().unwrap();
        let mut asked = 0;
        for second in [0, 10, 20, STEP, STEP + 10] {
            let who = (alice(), nas());
            taken(
                dir.path(),
                who,
                (1000, second),
                START + MOST + second,
                || {
                    asked += 1;
                    (TERA, 1000)
                },
            );
        }
        assert_eq!(asked, 2);
        assert_eq!(counts(dir.path())[0].said, Some(STEP));
        assert_eq!(whole(TERA, 2000), 2000);
    }
}
