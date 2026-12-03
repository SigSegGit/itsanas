//! The way to one of the account's machines, and one route through all those
//! that gave a position in the last day, oldest first. Each is another
//! application's or another site's, which is then told those points: a person
//! opens it, and nothing does by itself.

use itsanas_node::places::Place;
use serde_json::{Value, json};

use super::CLOCK_SLACK;

/// The oldest position on the map: a day.
const AGE: u64 = 24 * 3600;
/// Machines closer than this are at one place: a route between them is none.
const TOGETHER_M: f64 = 200.0;

/// The system this runs on, as the addresses below know it.
pub(super) const HERE: &str = std::env::consts::OS;

/// A start, the stops Google Maps takes and an end: nine stops on a computer,
/// three in a phone's browser.
fn points(os: &str) -> usize {
    if matches!(os, "android" | "ios") {
        5
    } else {
        11
    }
}

/// The way to `place`, where the machine `name` is. Android offers every
/// application that gives directions; the others have one address each.
pub(super) fn there(place: &Place, name: &str, os: &str) -> String {
    let at = format!("{:.6},{:.6}", place.lat(), place.lon());
    match os {
        "android" => format!("geo:{at}?q={at}({name})"),
        "ios" => format!("https://maps.apple.com/?daddr={at}"),
        _ => format!("https://www.google.com/maps/dir/?api=1&destination={at}"),
    }
}

/// The address of the route and how many places are on it, or `null` when no
/// machine gave a position in the last day. `left` counts those that did not
/// fit: the oldest.
pub(super) fn of(places: impl IntoIterator<Item = Place>, now: u64, os: &str) -> Value {
    let mut recent: Vec<Place> = places
        .into_iter()
        .filter(|place| {
            place.fixed_unix.saturating_add(AGE) >= now
                && place.fixed_unix <= now.saturating_add(CLOCK_SLACK)
        })
        .collect();
    recent.sort_by_key(|place| std::cmp::Reverse(place.fixed_unix));
    let mut kept: Vec<Place> = Vec::new();
    for place in recent {
        if kept.iter().all(|had| metres(had, &place) > TOGETHER_M) {
            kept.push(place);
        }
    }
    let left = kept.len().saturating_sub(points(os));
    kept.truncate(points(os));
    kept.reverse();
    if kept.is_empty() {
        return Value::Null;
    }
    json!({ "url": address(&kept), "points": kept.len(), "left": left })
}

/// The map of `points`, first to last. Google documents both forms
/// (developers.google.com/maps/documentation/urls).
fn address(points: &[Place]) -> String {
    let at = |place: &Place| format!("{:.6}%2C{:.6}", place.lat(), place.lon());
    let maps = "https://www.google.com/maps";
    match points {
        [] => maps.to_owned(),
        [only] => format!("{maps}/search/?api=1&query={}", at(only)),
        [first, stops @ .., last] => {
            let mut url = format!("{maps}/dir/?api=1&origin={}", at(first));
            url.push_str("&destination=");
            url.push_str(&at(last));
            if !stops.is_empty() {
                url.push_str("&waypoints=");
                url.push_str(&stops.iter().map(at).collect::<Vec<_>>().join("%7C"));
            }
            url
        }
    }
}

/// How far apart, on a flat map of their surroundings: exact enough to say
/// whether two machines are at one place.
fn metres(one: &Place, other: &Place) -> f64 {
    const DEGREE_M: f64 = 111_320.0;
    let east = (one.lon() - other.lon()).abs();
    let east = east.min(360.0 - east) * one.lat().to_radians().cos();
    (one.lat() - other.lat()).hypot(east) * DEGREE_M
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn at(lat: f64, lon: f64, ago: u64) -> Place {
        Place::at(lat, lon, 10.0, NOW - ago).expect("a place")
    }

    /// Sabotage: keep positions of any age, or from a clock that is wrong.
    #[test]
    fn the_map_goes_through_the_last_days_positions_oldest_first() {
        let map = of(
            [
                at(48.85, 2.35, 60),
                at(45.764, 4.8357, 3600),
                at(43.3, -5.37, AGE),
                at(50.0, 8.0, AGE + 1),
                Place::at(51.0, 0.0, 1.0, NOW + 86_400).expect("a place"),
            ],
            NOW,
            "linux",
        );
        assert_eq!(
            map["url"],
            concat!(
                "https://www.google.com/maps/dir/?api=1",
                "&origin=43.300000%2C-5.370000",
                "&destination=48.850000%2C2.350000",
                "&waypoints=45.764000%2C4.835700"
            )
        );
        assert_eq!((&map["points"], &map["left"]), (&json!(3), &json!(0)));
        assert!(of([at(50.0, 8.0, AGE + 1)], NOW, "linux").is_null());
    }

    /// Three machines at home and nothing else: a route from home to home is
    /// an empty map. Sabotage: keep every machine.
    #[test]
    fn machines_at_one_place_are_one_point_and_one_point_is_no_route() {
        let home = [
            at(45.764, 4.8357, 60),
            at(45.7641, 4.8358, 120),
            at(45.765, 4.8357, 180),
        ];
        assert_eq!(
            of(home, NOW, "linux")["url"],
            "https://www.google.com/maps/search/?api=1&query=45.764000%2C4.835700"
        );
        // On each side of the line where the degrees start again.
        let line = [at(0.0, 179.9999, 60), at(0.0, -179.9999, 120)];
        assert_eq!(of(line, NOW, "linux")["points"], 1);
    }

    /// Past what an address takes, Google shows an error and no map.
    #[test]
    fn more_places_than_a_map_takes_leave_the_oldest_out_and_say_so() {
        let many = || (0..15_u32).map(|n| at(f64::from(n), 0.0, u64::from(n) * 60));
        let map = of(many(), NOW, "linux");
        assert_eq!((&map["points"], &map["left"]), (&json!(11), &json!(4)));
        let url = map["url"].as_str().expect("an address");
        assert_eq!(url.matches("%7C").count(), 8);
        assert!(url.contains("origin=10.000000%2C0.000000"), "{url}");
        let phone = of(many(), NOW, "android");
        assert_eq!((&phone["points"], &phone["left"]), (&json!(5), &json!(10)));
        assert_eq!(of(many(), NOW, "ios"), phone);
    }

    /// Sabotage: give every system the same address.
    #[test]
    fn the_way_there_is_any_application_on_android_and_one_address_elsewhere() {
        // Of any age: the date is beside it.
        let place = at(45.764, -4.8357, 400 * 86_400);
        let way = |os| there(&place, "pi", os);
        assert_eq!(
            way("android"),
            "geo:45.764000,-4.835700?q=45.764000,-4.835700(pi)"
        );
        assert_eq!(
            way("ios"),
            "https://maps.apple.com/?daddr=45.764000,-4.835700"
        );
        for computer in ["windows", "macos", "linux"] {
            assert_eq!(
                way(computer),
                "https://www.google.com/maps/dir/?api=1&destination=45.764000,-4.835700"
            );
        }
    }
}
