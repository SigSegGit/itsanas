//! What room given at a price would cost, in test credits: what a host kept
//! for each account over a period, and what of it the account owes.
//!
//! No money moves and nothing is refused for a debt: a price is a number a
//! giver writes, and this is the sum. The host counts what it keeps; the
//! account believes that only up to what its own ledger says the machine
//! holds, and pays for the hours the machine answered.

use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::UserId;

/// How long a period lasts: thirty days, counted from 1970 so that both sides
/// mean the same one.
pub const PERIOD: u64 = 30 * 24 * 60 * 60;

/// How often the count is written: an idle machine writes it once an hour.
const STEP: u64 = 60 * 60;

/// The longest gap counted at once. A machine that was off kept the bytes but
/// served nobody.
const MOST: u64 = 2 * STEP;

/// One terabyte, in mebibytes.
const TB: u128 = 1_000_000_000_000 / (1 << 20);

/// The file in the home: `account period mebibyte-seconds at`.
const METER: &str = "room-meter";

#[derive(Clone, Copy)]
struct Row {
    account: UserId,
    period: u64,
    used: u64,
    at: u64,
}

fn read(home: &Path) -> Vec<Row> {
    let parse = |line: &str| {
        let mut words = line.split_whitespace();
        Some(Row {
            account: words.next()?.parse().ok()?,
            period: words.next()?.parse().ok()?,
            used: words.next()?.parse().ok()?,
            at: words.next()?.parse().ok()?,
        })
    };
    std::fs::read_to_string(home.join(METER))
        .map(|text| text.lines().filter_map(parse).collect())
        .unwrap_or_default()
}

/// Count that `held` bytes are kept for `account` at `now`; the mebibyte
/// seconds of this period so far.
#[must_use]
pub fn count(home: &Path, account: UserId, held: u64, now: u64) -> u64 {
    let period = now / PERIOD;
    let mut rows = read(home);
    rows.retain(|row| row.period == period);
    let before = rows.iter().position(|row| row.account == account);
    let (used, since) = before.map_or((0, None), |at| {
        (rows[at].used, now.checked_sub(rows[at].at))
    });
    if before.is_some() && since.is_some_and(|since| since < STEP) {
        return used;
    }
    let used = used.saturating_add((held >> 20).saturating_mul(since.unwrap_or(0).min(MOST)));
    let row = Row {
        account,
        period,
        used,
        at: now,
    };
    match before {
        Some(at) => rows[at] = row,
        None => rows.push(row),
    }
    let mut text = String::new();
    for row in &rows {
        let _ = writeln!(
            text,
            "{} {} {} {}",
            row.account, row.period, row.used, row.at
        );
    }
    // Best effort: a count that is lost is a period that costs less.
    let _ = crate::files::replace_quick(&home.join(METER), text);
    used
}

/// What `used` mebibyte seconds cost at `price` thousandths of a test credit
/// a terabyte a period, in thousandths.
#[must_use]
pub fn cost(used: u64, price: u64) -> u64 {
    let cost = u128::from(used) * u128::from(price) / (TB * u128::from(PERIOD));
    u64::try_from(cost).unwrap_or(u64::MAX)
}

/// What an account owes for `used` as a host says it, at `now`: no more than
/// `proved` bytes held since the period began, for the part of the time the
/// machine answered (`per_mille`).
#[must_use]
pub fn owed(used: u64, price: u64, proved: u64, per_mille: u16, now: u64) -> u64 {
    let most = (proved.div_ceil(1 << 20)).saturating_mul(now % PERIOD);
    let cost = cost(used.min(most), price);
    u64::try_from(u128::from(cost) * u128::from(per_mille.min(1000)) / 1000).unwrap_or(cost)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    /// Sabotage: count a gap whole, or forget what was counted before.
    #[test]
    fn red_team_a_machine_that_was_off_is_not_paid_for_the_gap() {
        let dir = tempfile::tempdir().unwrap();
        let alice = UserId::from_bytes([1; 32]);
        let start = 700 * PERIOD;
        let held = 1000 << 20;
        assert_eq!(count(dir.path(), alice, held, start), 0);
        assert_eq!(count(dir.path(), alice, held, start + 60), 0, "too soon");
        assert_eq!(count(dir.path(), alice, held, start + STEP), 1000 * STEP);
        let after = count(dir.path(), alice, held, start + 100 * STEP);
        assert_eq!(after, 1000 * (STEP + MOST), "ninety-nine hours off");
        assert_eq!(
            count(dir.path(), alice, held, start + PERIOD),
            0,
            "a new period starts from nothing"
        );
    }

    /// Sabotage: believe the host's count, or ignore the hours it was off.
    #[test]
    fn red_team_a_host_is_owed_no_more_than_it_proves_and_answers_for() {
        let end = 701 * PERIOD - 1;
        let whole = |bytes: u64| (bytes >> 20) * (PERIOD - 1);
        // A terabyte the whole period at two credits.
        let used = whole(1000 * GB);
        assert_eq!(owed(used, 2000, 1000 * GB, 1000, end), 1999);
        assert_eq!(owed(used, 2000, 1000 * GB, 500, end), 999, "half the time");
        let padded = owed(used.saturating_mul(1000), 2000, 100 * GB, 1000, end);
        assert!(
            (199..=200).contains(&padded),
            "a host was owed for bytes it does not prove it holds: {padded}"
        );
        assert_eq!(owed(u64::MAX, u64::MAX, u64::MAX, 1000, end), u64::MAX);
    }
}
