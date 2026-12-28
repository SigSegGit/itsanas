//! The account's photos and films, as a person looks at them: newest first,
//! month by month, whatever machine brought them (PHONE-LIBRARY.md, part F).
//!
//! A shot's day is the date its file carries, unless its name was given by a
//! camera or a messaging application and says another day: a photo restored
//! from a backup or received again has today's date, and its name the day it
//! was taken.
//!
//! Times are the person's own: seconds since 1970 as their clock showed them,
//! from the distance to UTC the shell gives. A photo from the other side of a
//! clock change can be an hour off.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::catalogue::Known;

const DAY: i64 = 86_400;

/// Names that end a picture a phone may draw, beside [`crate::bursts`]'s stills.
const DRAWN: [&str; 4] = ["png", "webp", "gif", "bmp"];

/// What a file of the gallery is, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A still picture.
    Photo,
    /// A film.
    Film,
}

/// What `path` is, or `None` for a file that is neither.
#[must_use]
pub fn kind(path: &str) -> Option<Kind> {
    let (_, ending) = path.rsplit('/').next()?.rsplit_once('.')?;
    let ending = ending.to_ascii_lowercase();
    if crate::sending::FILMS.contains(&ending.as_str()) {
        Some(Kind::Film)
    } else if crate::bursts::STILLS.contains(&ending.as_str()) || DRAWN.contains(&ending.as_str()) {
        Some(Kind::Photo)
    } else {
        None
    }
}

/// One shot of the gallery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot<'a> {
    /// The file.
    pub file: &'a Known,
    /// Photo or film.
    pub kind: Kind,
    /// When it was taken, in seconds of the person's own clock since 1970.
    pub taken: i64,
}

/// The photos and films of `files`, newest first, for a person whose clock is
/// `utc_offset` seconds ahead of UTC.
#[must_use]
pub fn gallery(files: &[Known], utc_offset: i64) -> Vec<Shot<'_>> {
    let mut shots: Vec<Shot<'_>> = files
        .iter()
        .filter_map(|file| {
            Some(Shot {
                file,
                kind: kind(&file.path)?,
                taken: taken(&file.path, file.modified_unix, utc_offset),
            })
        })
        .collect();
    // Of one second, the camera's own numbers: the last one first.
    shots.sort_by_key(|shot| Reverse((shot.taken, shot.file.path.as_str())));
    shots
}

/// The largest film taken for the moving part of a photo: an iPhone's lasts
/// three seconds.
const MOVING_MOST: u64 = 30 * 1024 * 1024;

/// How many seconds apart a photo and its moving part may be dated.
const MOVING_WITHIN: i64 = 60;

/// The same for a film whose ending is not `.mov`: Google gives it the date of
/// the photo, where a camera that numbers photos and films alike dates a film
/// of its own by its end.
const GIVEN_WITHIN: i64 = 2;

/// What an iPhone's photo that moves is, beside such a film.
const MOVING_STILLS: [&str; 4] = ["heic", "heif", "jpg", "jpeg"];

/// Take the moving part of each Live Photo out of `shots`: the photo is one
/// shot, and its film is not one more. Gives which of the shots left has one,
/// and the film.
///
/// An iPhone gives both files one name, `IMG_0001.HEIC` and `IMG_0001.MOV`, in
/// one folder and of one moment. Out of Google Photos the film is often
/// `IMG_0001.MP4`.
#[must_use]
pub fn pair<'a>(shots: &mut Vec<Shot<'a>>) -> BTreeMap<usize, &'a Known> {
    fn stem(path: &str) -> &str {
        path.rsplit_once('.').map_or(path, |(stem, _)| stem)
    }
    fn ends(path: &str, among: &[&str]) -> bool {
        let ending = path.rsplit_once('.').map_or("", |(_, ending)| ending);
        among.iter().any(|one| ending.eq_ignore_ascii_case(one))
    }
    let of_an_iphone = |film: &Known| ends(&film.path, &["mov"]);
    let mut films: HashMap<&str, (&'a Known, i64)> = HashMap::new();
    for shot in shots.iter().filter(|shot| shot.kind == Kind::Film) {
        let name = stem(&shot.file.path);
        // With one of each ending, the iPhone's own is the photo's.
        if shot.file.size <= MOVING_MOST && (of_an_iphone(shot.file) || !films.contains_key(name)) {
            films.insert(name, (shot.file, shot.taken));
        }
    }
    let mut taken = HashSet::new();
    let mut of_photo = HashMap::new();
    for shot in shots.iter().filter(|shot| shot.kind == Kind::Photo) {
        let film = films.get(stem(&shot.file.path));
        let is_its_own = |(film, at): &(&Known, i64)| {
            if of_an_iphone(film) {
                (at - shot.taken).abs() <= MOVING_WITHIN
            } else {
                ends(&shot.file.path, &MOVING_STILLS) && (at - shot.taken).abs() <= GIVEN_WITHIN
            }
        };
        if film.is_some_and(is_its_own)
            && let Some((film, _)) = films.remove(stem(&shot.file.path))
        {
            taken.insert(film.path.as_str());
            of_photo.insert(shot.file.path.as_str(), film);
        }
    }
    shots.retain(|shot| !taken.contains(shot.file.path.as_str()));
    let film = |(at, shot): (usize, &Shot<'_>)| Some((at, *of_photo.get(&*shot.file.path)?));
    shots.iter().enumerate().filter_map(film).collect()
}

/// The months of `shots`, in their order, each with how many shots it has:
/// `202612` is December 2026.
#[must_use]
pub fn months(shots: &[Shot<'_>]) -> Vec<(i64, usize)> {
    let mut months: Vec<(i64, usize)> = Vec::new();
    for shot in shots {
        let (year, month, _) = civil(shot.taken.div_euclid(DAY));
        let month = year * 100 + month;
        match months.last_mut() {
            Some((last, shots)) if *last == month => *shots += 1,
            _ => months.push((month, 1)),
        }
    }
    months
}

/// How far from the very day a photo is still of "this day": a week in all.
const NEAR: f64 = 3.0;

/// The photos and films of these days, some years ago: how many, and which of
/// `shots`, the latest year first. `now` is on the person's own clock, as
/// [`Shot::taken`]. Screenshots are left out: nobody means to remember them.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "days, of which there are tens of thousands"
)]
pub fn memories(shots: &[Shot<'_>], now: i64) -> Vec<(i64, Vec<usize>)> {
    let today = now.div_euclid(DAY);
    let mut found: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (at, shot) in shots.iter().enumerate() {
        let ago = (today - shot.taken.div_euclid(DAY)) as f64;
        let years = (ago / 365.2425).round();
        if years >= 1.0
            && years.mul_add(-365.2425, ago).abs() < NEAR + 0.5
            && !shot.file.path.to_lowercase().contains("screenshot")
        {
            found.entry(years as i64).or_default().push(at);
        }
    }
    found.into_iter().collect()
}

/// When the file at `path` was taken ([`Shot::taken`]).
#[must_use]
pub fn taken(path: &str, modified_unix: u64, utc_offset: i64) -> i64 {
    let carried = i64::try_from(modified_unix)
        .unwrap_or(0)
        .saturating_add(utc_offset);
    match named(path.rsplit('/').next().unwrap_or(path), utc_offset) {
        Some(named) if named.div_euclid(DAY) != carried.div_euclid(DAY) => named,
        _ => carried,
    }
}

/// The moment a name gives: `IMG_20260102_153000.jpg`, `20260102_153000.jpg`,
/// `IMG-20260102-WA0003.jpg`, and `PXL_20260102_153000123.jpg`, whose time is
/// UTC. The first run of eight digits decides, if it is a day.
fn named(name: &str, utc_offset: i64) -> Option<i64> {
    let bytes = name.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let run = digits(&bytes[at..]);
        if run == 8 {
            let day = day_named(&bytes[at..at + 8])?;
            let after = &bytes[at + 8..];
            let clock = match after.first() {
                Some(b'_' | b'-') if digits(&after[1..]) >= 6 => second_named(&after[1..7]),
                _ => None,
            };
            let utc = clock.is_some() && name.starts_with("PXL_");
            return Some(day * DAY + clock.unwrap_or(0) + if utc { utc_offset } else { 0 });
        }
        at += run.max(1);
    }
    None
}

fn digits(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count()
}

fn number(bytes: &[u8]) -> i64 {
    bytes
        .iter()
        .fold(0, |number, byte| number * 10 + i64::from(byte - b'0'))
}

/// `20260102` as days since 1970; `None` when it is no day a camera saw.
fn day_named(run: &[u8]) -> Option<i64> {
    day_of(number(&run[..4]), number(&run[4..6]), number(&run[6..8]))
}

/// A date as days since 1970; `None` when there is no such day, or not between
/// 1990 and 2100.
#[must_use]
pub fn day_of(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1990..2100).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = days(year, month, day);
    // The 31st of a month of thirty days is the first of the next.
    (civil(days) == (year, month, day)).then_some(days)
}

fn second_named(run: &[u8]) -> Option<i64> {
    let (hour, minute, second) = (number(&run[..2]), number(&run[2..4]), number(&run[4..6]));
    (hour < 24 && minute < 60 && second < 60).then_some(hour * 3600 + minute * 60 + second)
}

/// Days since 1970 of a date. Howard Hinnant's algorithm, in whole numbers.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * shifted + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The date `days` days after 1970: year, month, day. The other way round.
#[must_use]
pub fn civil(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::Presence;

    /// 2026-06-15 12:00 UTC.
    const JUNE: u64 = 1_781_524_800;

    fn file(path: &str, modified_unix: u64) -> Known {
        Known {
            path: path.to_owned(),
            size: 9,
            modified_unix,
            presence: Presence::Local,
            content_hash: [0; 32],
        }
    }

    fn date(taken: i64) -> (i64, i64, i64) {
        civil(taken.div_euclid(DAY))
    }

    #[test]
    fn every_day_goes_to_a_date_and_back() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
        for day in -1_000..60_000 {
            let (year, month, of_month) = civil(day);
            assert_eq!(days(year, month, of_month), day);
        }
    }

    /// A photo restored from a backup carries today's date. Sabotage: the
    /// carried date alone; or the name alone, which loses the hour of the rest.
    #[test]
    fn a_name_that_says_another_day_wins_over_the_date_carried() {
        for (name, expected) in [
            ("IMG_20240229_235959.jpg", (2024, 2, 29)),
            ("VID_20240229_235959.mp4", (2024, 2, 29)),
            ("20240229_101500.jpg", (2024, 2, 29)),
            ("PXL_20240229_101500123.jpg", (2024, 2, 29)),
            ("IMG-20240229-WA0007.jpg", (2024, 2, 29)),
            ("Screenshot_20240229-101500.png", (2024, 2, 29)),
        ] {
            let path = format!("Phone/Camera/{name}");
            assert_eq!(date(taken(&path, JUNE, 0)), expected, "{name}");
        }
        assert_eq!(
            taken("IMG_20260615_080000.jpg", JUNE, 0),
            1_781_524_800,
            "the same day keeps the hour the file carries"
        );
    }

    /// Sabotage: no check of the day; or the folder read with the name.
    #[test]
    fn digits_that_are_no_day_change_nothing() {
        for path in [
            "IMG_20240230_101500.jpg",
            "IMG_20241301_101500.jpg",
            "99999999.jpg",
            "IMG_202402291.jpg",
            "DSC_0042.jpg",
            "20240229/holiday.jpg",
            "",
        ] {
            assert_eq!(date(taken(path, JUNE, 0)), (2026, 6, 15), "{path}");
        }
        assert_eq!(
            taken("a.jpg", u64::MAX, 3600),
            3600,
            "a date past any clock"
        );
    }

    /// Pixels name a photo in UTC, others in the person's hour. Sabotage: both alike.
    #[test]
    fn a_pixel_names_its_photos_in_utc() {
        let two_hours = 2 * 3600;
        assert_eq!(
            date(taken("PXL_20240229_230000123.jpg", JUNE, two_hours)),
            (2024, 3, 1)
        );
        assert_eq!(
            date(taken("IMG_20240229_230000.jpg", JUNE, two_hours)),
            (2024, 2, 29)
        );
    }

    /// Sabotage: no sort; months counted from UTC; a document let in.
    #[test]
    fn the_gallery_is_newest_first_and_counted_by_month() {
        let last_hour_of_may = 1_780_270_200; // 2026-05-31 23:30 UTC
        let files = [
            file("notes.txt", JUNE),
            file("Phone/Camera/IMG-20260504-WA0001.jpg", JUNE),
            file("Phone/Camera/IMG-20260504-WA0002.jpg", JUNE),
            file("laptop/film.MOV", JUNE),
            file("laptop/night.png", last_hour_of_may),
            file("jpg", JUNE),
        ];
        let shots = gallery(&files, 3600);
        let paths: Vec<&str> = shots.iter().map(|shot| shot.file.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "laptop/film.MOV",
                "laptop/night.png",
                "Phone/Camera/IMG-20260504-WA0002.jpg",
                "Phone/Camera/IMG-20260504-WA0001.jpg",
            ]
        );
        assert_eq!(shots[0].kind, Kind::Film);
        assert_eq!(months(&shots), [(202_606, 2), (202_605, 2)]);
        assert_eq!(
            months(&gallery(&files, 0)),
            [(202_606, 1), (202_605, 3)],
            "the month is the person's, not UTC's"
        );
    }

    /// Sabotage: pair by name alone; or leave the film in the list.
    #[test]
    fn red_team_only_the_moving_part_of_a_photo_leaves_the_list() {
        let film = |path: &str, at: u64, size: u64| Known {
            size,
            ..file(path, at)
        };
        let files = [
            file("a/IMG_1.HEIC", 1_000_000),
            film("a/IMG_1.MOV", 1_000_001, 3_000_000),
            // The same name, of another day, of another folder, and a real film.
            file("a/IMG_2.JPG", 1_000_000),
            film("a/IMG_2.MOV", 1_009_000, 3_000_000),
            film("b/IMG_1.MOV", 1_000_000, 3_000_000),
            file("a/IMG_3.JPG", 1_000_000),
            film("a/IMG_3.MOV", 1_000_000, 90_000_000),
        ];
        let mut shots = gallery(&files, 0);
        let moving = pair(&mut shots);
        assert_eq!(shots.len(), 6);
        let (at, film) = moving.first_key_value().expect("one");
        assert_eq!(moving.len(), 1);
        assert_eq!(shots[*at].file.path, "a/IMG_1.HEIC");
        assert_eq!(film.path, "a/IMG_1.MOV");
    }

    /// Google gives the film of an iPhone's photo as `.MP4`, dated as the photo.
    /// A camera that numbers photos and films alike makes two items of them: a
    /// drawing, or a film begun seconds later, is not the photo's. Sabotages:
    /// `.mov` alone; a minute for every ending.
    #[test]
    fn red_team_the_film_of_a_photo_is_its_own_whatever_its_ending() {
        let film = |path: &str, at: u64| Known {
            size: 3_000_000,
            ..file(path, at)
        };
        let files = [
            file("a/IMG_1.HEIC", 1_000_000),
            film("a/IMG_1.MP4", 1_000_000),
            file("a/IMG_2.jpg", 1_000_000),
            film("a/IMG_2.m4v", 1_000_001),
            // Both came, from the iPhone and from Google.
            file("a/IMG_3.HEIC", 1_000_000),
            film("a/IMG_3.MOV", 1_000_010),
            film("a/IMG_3.MP4", 1_000_000),
            file("a/DJI_4.JPG", 1_000_000),
            film("a/DJI_4.MP4", 1_000_020),
            file("a/IMG_5.png", 1_000_000),
            film("a/IMG_5.mp4", 1_000_000),
        ];
        let mut shots = gallery(&files, 0);
        let moving = pair(&mut shots);
        let mut paired: Vec<&str> = moving.values().map(|film| film.path.as_str()).collect();
        paired.sort_unstable();
        assert_eq!(paired, ["a/IMG_1.MP4", "a/IMG_2.m4v", "a/IMG_3.MOV"]);
        assert_eq!(shots.len(), files.len() - 3);
    }

    /// Sabotage: no limit to how near the day is; or the screenshots with the
    /// photos.
    #[test]
    fn the_memories_are_of_these_days_of_other_years() {
        let day = |year, month, day| days(year, month, day) * DAY + 43_200;
        let known = |path: &str| Known {
            path: path.to_owned(),
            size: 1,
            modified_unix: 1,
            presence: Presence::Local,
            content_hash: [0; 32],
        };
        let files = [
            known("a/IMG_20261224_120000.jpg"),
            known("a/IMG_20261002_120000.jpg"),
            known("a/IMG_20251228_120000.jpg"),
            known("a/IMG_20251227_120000.jpg"),
            known("Screenshots/Screenshot_20251224-120000.png"),
            known("a/IMG_20251221_120000.jpg"),
            known("a/IMG_20251220_120000.jpg"),
            known("a/IMG_20240101_120000.jpg"),
            known("a/VID_20231224_120000.mp4"),
        ];
        let shots = gallery(&files, 0);
        let names = |now| -> Vec<(i64, Vec<&str>)> {
            memories(&shots, now)
                .into_iter()
                .map(|(years, at)| {
                    let name = |at: usize| shots[at].file.path.split('/').nth(1).unwrap_or("");
                    (years, at.into_iter().map(name).collect())
                })
                .collect()
        };
        assert_eq!(
            names(day(2026, 12, 24)),
            [
                (
                    1,
                    vec!["IMG_20251227_120000.jpg", "IMG_20251221_120000.jpg"]
                ),
                (3, vec!["VID_20231224_120000.mp4"]),
            ]
        );
        // Over the new year, and on a 29th of February.
        assert_eq!(names(day(2026, 12, 30))[1].1, ["IMG_20240101_120000.jpg"]);
        assert_eq!(names(day(2028, 2, 29)), []);
    }
}
