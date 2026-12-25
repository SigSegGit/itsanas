//! One of several coordinators: which one this machine asks.
//!
//! The configured coordinator says, once a day, which others answer for it.
//! Every contact then goes to any of them, each machine to one of its own so
//! that all of them share the work, and to the next when one does not answer.
//!
//! The list is only ever taken from the coordinator that is configured *and*
//! pinned, on a line it proved to be at the end of: another one, taken over,
//! can then lie for a day to those that ask it, and never keep them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use itsanas_coord::protocol::{MANY_VERSION, Request, Response};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::{DeviceId, DeviceKeys};

use super::parse_device;
use crate::Result;
use crate::config::Config;

/// The file beside the configuration.
pub(crate) const LIST: &str = "coordinators";

/// How often the list is asked again.
const ASKED_EVERY: u64 = 24 * 3600;

/// Most coordinators a list holds.
const MOST: usize = 64;

/// One that did not answer is asked last for this long.
const RESTS_FOR: Duration = Duration::from_secs(300);

static SILENT: Mutex<BTreeMap<DeviceId, Instant>> = Mutex::new(BTreeMap::new());

/// Where to dial, and who must answer.
pub(super) type Place = (String, Option<DeviceId>);

/// What the configured coordinator said.
#[derive(Debug, PartialEq, Eq)]
struct Learned {
    from: (DeviceId, String),
    asked_unix: u64,
    all: Vec<(DeviceId, String)>,
}

impl Learned {
    fn read(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut lines = text.lines();
        let asked_unix = lines.next()?.parse().ok()?;
        let seat = |line: &str| {
            let (device, address) = line.split_once(' ')?;
            Some((device.parse().ok()?, address.to_owned()))
        };
        Some(Self {
            from: seat(lines.next()?)?,
            asked_unix,
            all: lines.map(seat).collect::<Option<_>>()?,
        })
    }

    fn written(&self) -> String {
        let mut text = format!("{}\n", self.asked_unix);
        for (device, address) in std::iter::once(&self.from).chain(&self.all) {
            let _ = writeln!(text, "{} {address}", device.to_hex());
        }
        text
    }
}

/// The configured coordinator, when it is pinned.
fn configured(config: &Config) -> Option<(DeviceId, String)> {
    let device = parse_device(config.coordinator_device.as_deref()?).ok()?;
    Some((device, config.coordinator.clone()?))
}

/// The coordinators to try, in order. Only the configured one while no list
/// was learned from it.
pub(super) fn to_try(config: &Config, me: DeviceId) -> Result<Vec<Place>> {
    let Some(address) = config.coordinator.clone() else {
        return Ok(Vec::new());
    };
    let expect = config
        .coordinator_device
        .as_deref()
        .map(parse_device)
        .transpose()?;
    let learned = config
        .coordinators
        .as_deref()
        .and_then(Learned::read)
        .filter(|learned| Some(&learned.from) == configured(config).as_ref())
        .filter(|learned| !learned.all.is_empty());
    let (Some(learned), Some(first)) = (learned, expect) else {
        return Ok(vec![(address, expect)]);
    };
    let silent = SILENT.lock().unwrap_or_else(PoisonError::into_inner);
    let rests = |device: DeviceId| {
        silent
            .get(&device)
            .is_some_and(|since| since.elapsed() < RESTS_FOR)
    };
    Ok(in_turn(&learned.all, (first, address), me, rests))
}

/// `all` from the one that is `me`'s turn, those that rest last, and `first`
/// among them whatever they say.
fn in_turn(
    all: &[(DeviceId, String)],
    first: (DeviceId, String),
    me: DeviceId,
    rests: impl Fn(DeviceId) -> bool,
) -> Vec<Place> {
    let mut seats: Vec<(DeviceId, String)> = all
        .iter()
        .map(|seat| if seat.0 == first.0 { &first } else { seat })
        .cloned()
        .collect();
    let turn = u64::from_le_bytes(std::array::from_fn(|i| me.as_bytes()[i]));
    let count = u64::try_from(seats.len()).unwrap_or(1).max(1);
    seats.rotate_left(usize::try_from(turn % count).unwrap_or(0));
    if !seats.contains(&first) {
        seats.push(first);
    }
    // Stable: the turn holds within each half.
    seats.sort_by_key(|(device, _)| rests(*device));
    seats
        .into_iter()
        .map(|(device, address)| (address, Some(device)))
        .collect()
}

/// `device` answered, or did not.
pub(super) fn note(device: Option<DeviceId>, answered: bool) {
    let Some(device) = device else { return };
    let mut silent = SILENT.lock().unwrap_or_else(PoisonError::into_inner);
    if answered {
        silent.remove(&device);
    } else {
        silent.insert(device, Instant::now());
    }
}

/// Ask the configured coordinator which others answer for it, when it is time.
/// One that does not say leaves what was learned.
pub(super) fn learn(config: &Config, device: &DeviceKeys, now: u64) {
    let (Some(path), Some(from)) = (config.coordinators.as_deref(), configured(config)) else {
        return;
    };
    let known = Learned::read(path).filter(|learned| learned.from == from);
    if known.is_some_and(|known| {
        now.checked_sub(known.asked_unix)
            .is_some_and(|since| since < ASKED_EVERY)
    }) {
        return;
    }
    let Ok(mut client) = CoordClient::connect(from.1.as_str(), device, Some(from.0)) else {
        return;
    };
    let all = if client.version() < MANY_VERSION {
        Vec::new()
    } else {
        match client.ask(&Request::Seats) {
            Ok(Response::Seats(seats)) => seats
                .into_iter()
                .filter(|seat| {
                    (1..=255).contains(&seat.address.len())
                        && !seat.address.contains(char::is_whitespace)
                })
                .take(MOST)
                .map(|seat| (seat.device, seat.address))
                .collect(),
            _ => return,
        }
    };
    let learned = Learned {
        from,
        asked_unix: now,
        all,
    };
    // Without it the configured one is asked, as before there were others.
    let _ = crate::files::replace_quick(path, learned.written());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seat(seed: u8) -> (DeviceId, String) {
        (
            DeviceId::from_bytes([seed; 32]),
            format!("c{seed}.example.org:9898"),
        )
    }

    /// Sabotage: try a silent one first, or leave out the configured one.
    #[test]
    fn machines_share_the_coordinators_and_leave_a_silent_one_for_last() {
        let all = [seat(1), seat(2), seat(3)];
        let first_for = |me: u8, silent: u8| {
            let order = in_turn(&all, seat(1), DeviceId::from_bytes([me; 32]), |device| {
                device == seat(silent).0
            });
            assert_eq!(order.len(), 3);
            assert_eq!(order[2].1, Some(seat(silent).0), "a silent one is not last");
            order[0].0.clone()
        };
        let firsts: std::collections::BTreeSet<String> =
            (0..30).map(|me| first_for(me, 3)).collect();
        assert_eq!(firsts.len(), 2, "all ask the same one");

        let mut moved = seat(1);
        moved.1 = "home.example.org:9898".to_owned();
        let nobody = |_| false;
        let me = DeviceId::from_bytes([0; 32]);
        let order = in_turn(&all, moved.clone(), me, nobody);
        assert_eq!(order.len(), 3);
        assert!(order.contains(&(moved.1, Some(moved.0))), "{order:?}");
        let order = in_turn(&all[1..], seat(1), me, nobody);
        assert_eq!(order.last().unwrap().1, Some(seat(1).0));
    }

    /// Sabotage: take the list whoever it was learned from.
    #[test]
    fn red_team_a_list_is_used_only_with_the_coordinator_it_was_learned_from() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LIST);
        let learned = Learned {
            from: seat(1),
            asked_unix: 5,
            all: vec![seat(1), seat(2)],
        };
        std::fs::write(&path, learned.written()).unwrap();
        assert_eq!(Learned::read(&path), Some(learned));
        let me = DeviceId::from_bytes([0; 32]);
        let mut config = Config {
            coordinator: Some(seat(1).1),
            coordinator_device: Some(seat(1).0.to_hex()),
            coordinators: Some(path),
            ..Config::default()
        };
        assert_eq!(to_try(&config, me).unwrap().len(), 2);
        config.coordinator_device = Some(seat(4).0.to_hex());
        assert_eq!(
            to_try(&config, me).unwrap(),
            [(seat(1).1, Some(seat(4).0))],
            "another coordinator's list was used"
        );
        config.coordinator_device = None;
        assert_eq!(to_try(&config, me).unwrap(), [(seat(1).1, None)]);
        config.coordinator = None;
        assert_eq!(to_try(&config, me).unwrap(), []);
    }
}
