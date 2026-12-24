//! Which side has the newer word on one path, of two accounts that share a
//! folder and no key, no log and no clock.
//!
//! Each says what is at the path now and what was there before. Whoever holds
//! what the other held before is behind, and takes. The rule is the same on
//! both sides and reads the same two histories, so when one takes the other
//! does not.

/// What a path holds: a content by its hash, or nothing once deleted.
pub type Content = Option<[u8; 32]>;

/// One side's word on one path.
#[derive(Clone, Copy, Debug)]
pub struct Word<'a> {
    pub now: Content,
    /// When it became so: the file's date, or when it was deleted. Read only
    /// when the histories do not say.
    pub at: u64,
    /// What was there before, the newest first, without what is there now.
    pub past: &'a [Content],
}

/// What this side does at the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing: the same, or the other side is behind and will take.
    Nothing,
    /// Take what the other side has: its file, or its delete.
    Take,
    /// Take the other's file, and keep the one here beside it: both edited.
    TakeBeside,
}

/// What to do about `theirs` when this side has `mine`; `None` is a path one
/// never had. `yields` when what the other has always keeps the name: a folder
/// given to be read only, whose giver takes nothing.
#[must_use]
pub fn verdict(mine: Option<Word<'_>>, theirs: Option<Word<'_>>, yields: bool) -> Verdict {
    let Some(theirs) = theirs else {
        return Verdict::Nothing;
    };
    let Some(mine) = mine else {
        return match theirs.now {
            Some(_) => Verdict::Take,
            None => Verdict::Nothing,
        };
    };
    if mine.now == theirs.now {
        return Verdict::Nothing;
    }
    let behind = theirs.past.contains(&mine.now);
    let ahead = mine.past.contains(&theirs.now);
    let later = (theirs.at, theirs.now) > (mine.at, mine.now);
    match (behind, ahead) {
        (true, false) => Verdict::Take,
        (false, true) => Verdict::Nothing,
        // Something was put back as it was: the longer history has seen the
        // other whole. The dates, when neither has.
        (true, true) => match (went_through(theirs, mine), went_through(mine, theirs)) {
            (true, false) => Verdict::Take,
            (false, true) => Verdict::Nothing,
            _ if later => Verdict::Take,
            _ => Verdict::Nothing,
        },
        // Apart. An edit stands before a delete that did not see it.
        (false, false) => match (mine.now, theirs.now) {
            (None, _) => Verdict::Take,
            (Some(_), Some(_)) if yields || later => Verdict::TakeBeside,
            (Some(_), _) => Verdict::Nothing,
        },
    }
}

/// Whether `one` went through everything `other` did, in that order.
fn went_through(one: Word<'_>, other: Word<'_>) -> bool {
    // From now backwards.
    let mut steps = std::iter::once(&one.now).chain(one.past);
    std::iter::once(&other.now)
        .chain(other.past)
        .all(|step| steps.any(|had| had == step))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A history, oldest first: a digit is a content, `0` a delete.
    fn word(history: &[u8], at: u64) -> (Vec<Content>, u64) {
        let mut past: Vec<Content> = history
            .iter()
            .map(|step| (*step > 0).then_some([*step; 32]))
            .collect();
        past.reverse();
        (past, at)
    }

    fn of(history: &(Vec<Content>, u64)) -> Option<Word<'_>> {
        let (now, past) = history.0.split_first()?;
        Some(Word {
            now: *now,
            at: history.1,
            past,
        })
    }

    /// Every history of up to `length` steps with no step twice in a row, and
    /// no delete of what never was.
    fn histories(length: usize) -> Vec<Vec<u8>> {
        let mut all = vec![Vec::new()];
        let mut last = all.clone();
        for _ in 0..length {
            last = last
                .iter()
                .flat_map(|history: &Vec<u8>| {
                    (0..=3u8)
                        .filter(|step| *step != history.last().copied().unwrap_or(0))
                        .map(|step| [history.as_slice(), &[step]].concat())
                        .collect::<Vec<_>>()
                })
                .collect();
            all.extend(last.iter().cloned());
        }
        all
    }

    /// The five cases, by name. Sabotage: a delete here stands before an edit
    /// made elsewhere without knowing of it.
    #[test]
    fn red_team_each_case_of_two_sides_apart_ends_as_it_should() {
        use Verdict::{Nothing, Take, TakeBeside};
        type Case = (
            &'static str,
            &'static [u8],
            &'static [u8],
            u64,
            u64,
            Verdict,
        );
        let cases: [Case; 14] = [
            ("never here", &[], &[1], 1, 1, Take),
            ("never here and gone there", &[], &[1, 0], 1, 1, Nothing),
            ("never there", &[1], &[], 1, 1, Nothing),
            ("the same", &[2, 1], &[3, 1], 1, 9, Nothing),
            ("they went on", &[1], &[1, 2], 9, 1, Take),
            ("they deleted it", &[1], &[1, 0], 9, 1, Take),
            ("they are behind", &[1, 2], &[1], 1, 9, Nothing),
            (
                "deleted here, they are behind",
                &[1, 0],
                &[1],
                1,
                9,
                Nothing,
            ),
            ("put back as it was", &[1, 2], &[1, 2, 1], 9, 1, Take),
            (
                "restored from the trash there",
                &[1, 0],
                &[1, 0, 1],
                9,
                1,
                Take,
            ),
            (
                "both edited, theirs later",
                &[1, 2],
                &[1, 3],
                1,
                2,
                TakeBeside,
            ),
            ("both edited, mine later", &[1, 2], &[1, 3], 2, 1, Nothing),
            ("deleted here, edited there", &[1, 0], &[1, 2], 9, 1, Take),
            (
                "edited here, deleted there",
                &[1, 2],
                &[1, 0],
                1,
                9,
                Nothing,
            ),
        ];
        for (what, mine, theirs, my_date, their_date, expected) in cases {
            let (mine, theirs) = (word(mine, my_date), word(theirs, their_date));
            assert_eq!(verdict(of(&mine), of(&theirs), false), expected, "{what}");
        }
        let (mine, theirs) = (word(&[1, 2], 9), word(&[1, 3], 1));
        assert_eq!(verdict(of(&mine), of(&theirs), true), TakeBeside);
    }

    /// Whatever the two went through, one side moves and one time is enough:
    /// both never take at once, and once one has, neither has anything to do.
    /// Sabotage: whoever holds something of the other's past takes.
    #[test]
    fn red_team_of_any_two_histories_one_side_takes_once_and_both_end_the_same() {
        let all = histories(4);
        let mut met = 0u32;
        for mine in &all {
            for theirs in &all {
                for dates in [(1, 1), (1, 2), (2, 1)] {
                    let (a, b) = (word(mine, dates.0), word(theirs, dates.1));
                    let here = verdict(of(&a), of(&b), false);
                    let there = verdict(of(&b), of(&a), false);
                    let shown = |history: &[u8]| history.last().copied().unwrap_or(0);
                    if shown(mine) == shown(theirs) {
                        assert_eq!((here, there), (Verdict::Nothing, Verdict::Nothing));
                        continue;
                    }
                    met += 1;
                    let moves = |one: Verdict| one != Verdict::Nothing;
                    assert!(
                        moves(here) != moves(there),
                        "{mine:?} {theirs:?} {dates:?}: {here:?} and {there:?}"
                    );
                    // Whoever took has the other's content after its own.
                    let (taker, giver, date) = if moves(here) {
                        (mine, theirs, dates.1)
                    } else {
                        (theirs, mine, dates.0)
                    };
                    let after = word(&[taker.as_slice(), &[shown(giver)]].concat(), date);
                    let source = word(giver, date);
                    assert_eq!(
                        verdict(of(&after), of(&source), false),
                        Verdict::Nothing,
                        "{taker:?} took from {giver:?} and takes again"
                    );
                    assert_eq!(
                        verdict(of(&source), of(&after), false),
                        Verdict::Nothing,
                        "{giver:?} was taken from by {taker:?} and takes back"
                    );
                }
            }
        }
        assert!(met > 5_000, "only {met} pairs differ");
    }
}
