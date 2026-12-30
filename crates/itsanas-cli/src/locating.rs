//! Where this account's machines are, for a person: `itsanas locate`, the
//! same on the Settings page, and what this computer's system knows of where
//! it is. What is kept, who reads it and why no trail is left:
//! [`itsanas_node::places`].

use itsanas_node::config::{Config, Locate};
use itsanas_node::places::Place;
use serde_json::{Value, json};

use crate::cli::LocateAction;
use crate::error::{CliError, Result};
use crate::node::Node;
use crate::status::describe_age;
use crate::terminal::{say, say_on};

pub(crate) mod ask;
pub(crate) mod route;

/// Whether this build asks its system where the machine is. A shell that
/// knows otherwise (Android's) tells the node itself.
pub const SYSTEM_KNOWS: bool = cfg!(any(windows, target_os = "android"));

/// How far ahead of this clock a date may be before it is called wrong.
const CLOCK_SLACK: u64 = 5 * 60;

/// `itsanas locate`; a choice goes into `config`, for the caller to keep.
pub(crate) fn on(node: &Node, config: &mut Config, action: Option<&LocateAction>) -> Result<()> {
    match action {
        None => {}
        Some(LocateAction::Off) => {
            choose(node, config, Locate::Off)?;
            say!("This machine says nothing of where it is any more.");
            say!("The others forget it as each is next reached.");
            return Ok(());
        }
        Some(LocateAction::Approximate) => choose(node, config, Locate::Approximate)?,
        Some(LocateAction::Exact) => choose(node, config, Locate::Exact)?,
        Some(LocateAction::At {
            latitude,
            longitude,
        }) => write(node, config.locate, *latitude, *longitude)?,
        Some(LocateAction::Auto) => {
            node.place_typed(None)?;
            read_for(node, config.locate)?;
        }
        Some(LocateAction::Answer { switch }) => ask::answer(config, switch == "on")?,
        Some(LocateAction::Ask { machine }) => {
            let asked = ask::ask(node, machine)?;
            say!(
                "Asked {} where it is. {}",
                node.machine_name(&asked),
                ask::ASKED
            );
        }
    }
    say_on!("{}", listing(node, config)?);
    Ok(())
}

/// Call the machine `typed` names (its id, the start of it, or the name it
/// has) `name`; an empty one takes the name back. A round carries it to the
/// others at once.
pub(crate) fn name(node: &Node, typed: &str, name: &str) -> Result<()> {
    let device = find(node, typed, true)?;
    if !node.name_machine(&device, name)? {
        return Err(CliError::Usage(format!(
            "a name is at most {} characters, all of them visible",
            itsanas_node::places::names::MAX_NAME
        )));
    }
    crate::daemon::note_round(node);
    Ok(())
}

/// The live machine of this account that `typed` names: by the name a person
/// gave it, else by its id or the start of it.
pub(crate) fn find(node: &Node, typed: &str, myself: bool) -> Result<itsanas_crypto::DeviceId> {
    let typed = typed.trim();
    let me = node.store.device_id();
    let mut devices = node.store.members()?;
    devices.retain(|device| *device != me);
    if myself {
        devices.push(me);
    }
    let names = node.machine_names()?;
    let called: Vec<_> = devices
        .iter()
        .filter(|device| {
            names
                .get(device)
                .is_some_and(|name| name.to_lowercase() == typed.to_lowercase())
        })
        .collect();
    match called[..] {
        [one] => return Ok(*one),
        [] => {}
        _ => {
            return Err(CliError::Usage(format!(
                "several machines are called {typed}: say which by its id"
            )));
        }
    }
    let listed: Vec<_> = devices
        .into_iter()
        .map(|device| (device, String::new()))
        .collect();
    crate::device_command::resolve_device(typed, &listed)
}

fn choose(node: &Node, config: &mut Config, choice: Locate) -> Result<()> {
    let before = std::mem::replace(&mut config.locate, choice);
    node.place_follows(before, choice)?;
    read_for(node, choice)
}

/// What the system says, now, or the sentence why it says nothing.
fn read_for(node: &Node, choice: Locate) -> Result<()> {
    if choice != Locate::Off
        && !has_typed(node)?
        && let Some(why) = take(node, choice, read_now())?
    {
        say!("{why}");
    }
    Ok(())
}

/// Whether the choice made here waits for the system's position.
pub(crate) fn wants_reading(node: &Node) -> Result<bool> {
    Ok(node.config.locate != Locate::Off && !has_typed(node)?)
}

/// What the system says, waiting for it: some seconds, and as long as a
/// question it puts to the person stays on the screen, so never with the node
/// held.
pub(crate) fn read_now() -> std::result::Result<Place, String> {
    // A test asks no computer where it really is.
    if SYSTEM_KNOWS && !cfg!(test) {
        system::read()
    } else {
        Err("This system tells ITSaNAS no position: write one yourself.".to_owned())
    }
}

/// Keep what [`read_now`] answered, or hand back why it answered nothing.
pub(crate) fn take(
    node: &Node,
    choice: Locate,
    read: std::result::Result<Place, String>,
) -> Result<Option<String>> {
    match read {
        Ok(place) => {
            node.place_read_under(choice, place, itsanas_discover::now_unix())?;
            Ok(None)
        }
        Err(why) => Ok(Some(why)),
    }
}

fn has_typed(node: &Node) -> Result<bool> {
    let me = node.store.device_id();
    Ok(node
        .places()?
        .iter()
        .any(|(device, place)| *device == me && place.typed))
}

/// A position a person wrote, as of now.
pub(crate) fn write(node: &Node, choice: Locate, latitude: f64, longitude: f64) -> Result<()> {
    if choice == Locate::Off {
        return Err(CliError::Usage(
            "this machine says nothing of where it is: choose approximate or exact first"
                .to_owned(),
        ));
    }
    let place =
        Place::at(latitude, longitude, 0.0, itsanas_discover::now_unix()).ok_or_else(|| {
            CliError::Usage(
            "a position is a latitude from -90 to 90 and a longitude from -180 to 180, in degrees"
                .to_owned(),
        )
        })?;
    node.place_typed_under(choice, Some(place))?;
    Ok(())
}

/// Have the position this machine gives read again when it is due, without
/// waiting: what the system answers is taken at the next round.
pub(crate) fn keep_current(node: &Node) {
    let now = itsanas_discover::now_unix();
    if !cfg!(windows) || !node.place_due(now) {
        return;
    }
    if let Some(place) = system::ask_aside(node.place_asked(now)) {
        let _ = node.place_read(place, itsanas_discover::now_unix());
    }
}

/// What a machine's row says of its position, as far as this one knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// A position, shown.
    Given,
    /// This machine: its choice is on and no position has come yet.
    Waiting,
    /// Its choice is off: this machine's, or another's last word.
    Off,
    /// Another machine this one has never had a word from.
    Unheard,
}

impl Said {
    const fn name(self) -> &'static str {
        match self {
            Self::Given => "given",
            Self::Waiting => "waiting",
            Self::Off => "off",
            Self::Unheard => "unheard",
        }
    }

    /// The phrase a terminal prints for a machine with no position, `seen`
    /// when this machine has heard from it at all (the page says the same).
    fn phrase(name: &str, seen: bool) -> &'static str {
        match name {
            "waiting" => "no position yet: waiting for the first one",
            "off" => "gives no position: its choice is off",
            _ if seen => "has said nothing of its position yet",
            _ => "never heard from by this machine",
        }
    }
}

/// The account's live machines: this one first, then those that give a
/// position, then the silent ones.
///
/// # Errors
///
/// If the positions or the roster cannot be read.
pub fn list(node: &Node) -> std::result::Result<Value, crate::failure::Failure> {
    list_as(node, &node.config)
}

/// [`list`], this machine's choice being the one `config` says.
pub(crate) fn list_as(
    node: &Node,
    config: &Config,
) -> std::result::Result<Value, crate::failure::Failure> {
    let now = itsanas_discover::now_unix();
    let me = node.store.device_id();
    let places: std::collections::BTreeMap<_, _> = node.places()?.into_iter().collect();
    let withheld = node.places_withheld()?;
    let asks: std::collections::BTreeMap<_, _> = node
        .place_asks(now)?
        .into_iter()
        .map(|pending| (pending.asked, pending.made_unix))
        .collect();
    let names = node.machine_names()?;
    let mut devices = node.store.members()?;
    devices.retain(|device| *device != me);
    devices.insert(0, me);
    devices.sort_by_key(|device| (*device != me, !places.contains_key(device)));
    let mut machines = Vec::new();
    for device in devices {
        let place = places.get(&device).map(|place| {
            json!({
                "lat": place.lat(),
                "lon": place.lon(),
                "accuracy": place.accuracy_m,
                "at": place.fixed_unix,
                "typed": place.typed,
                "way": route::there(place, &device.short(), route::HERE),
                // Its clock or this one is wrong: said, never believed.
                "ahead": place.fixed_unix > now.saturating_add(CLOCK_SLACK),
            })
        });
        let said = if place.is_some() {
            Said::Given
        } else if device == me {
            if config.locate == Locate::Off {
                Said::Off
            } else {
                Said::Waiting
            }
        } else if withheld.contains(&device) {
            Said::Off
        } else {
            Said::Unheard
        };
        machines.push(json!({
            "id": device.to_string(),
            "short": device.short(),
            "name": names.get(&device),
            "here": device == me,
            "seen": node.heard(&device, itsanas_discover::now_unix())?,
            "said": said.name(),
            "place": place,
            "asked": asks.get(&device),
        }));
    }
    Ok(json!({
        "choice": config.locate.name(),
        "answer": config.answer_locate,
        "automatic": SYSTEM_KNOWS,
        "machines": machines,
        "route": route::of(places.into_values(), now, route::HERE),
    }))
}

/// [`list`] for a terminal.
fn listing(node: &Node, config: &Config) -> Result<String> {
    use std::fmt::Write as _;
    let now = itsanas_discover::now_unix();
    let listed = list_as(node, config).map_err(|failure| CliError::Usage(failure.message()))?;
    let mut out = format!(
        "This machine gives its position: {}\nIt answers when another of your machines asks where it is: {}\n",
        config.locate.name(),
        if config.answer_locate { "on" } else { "off" }
    );
    for machine in listed["machines"].as_array().into_iter().flatten() {
        if let Some(name) = machine["name"].as_str() {
            let _ = write!(out, "  {name}");
        }
        let _ = write!(out, "  {}", machine["short"].as_str().unwrap_or_default());
        let place = &machine["place"];
        if place.is_null() {
            let _ = write!(
                out,
                "  {}",
                Said::phrase(
                    machine["said"].as_str().unwrap_or_default(),
                    !machine["seen"].is_null()
                )
            );
        } else {
            let at = place["at"].as_u64().unwrap_or(0);
            let age = if place["ahead"] == true {
                "dated in the future: a clock is wrong".to_owned()
            } else {
                describe_age(now.saturating_sub(at))
            };
            let _ = write!(
                out,
                "  {:.5}, {:.5}  {}  {age}",
                place["lat"].as_f64().unwrap_or(0.0),
                place["lon"].as_f64().unwrap_or(0.0),
                if place["typed"] == true {
                    "written by hand".to_owned()
                } else {
                    format!("within {} m", place["accuracy"])
                },
            );
        }
        if machine["here"] == true {
            out.push_str("  (this machine)");
        }
        if let Some(at) = machine["asked"].as_u64() {
            let _ = write!(
                out,
                "\n    asked where it is {}: it answers at its next round, if it allows it",
                describe_age(now.saturating_sub(at))
            );
        }
        out.push('\n');
    }
    Ok(out)
}

/// What Windows says. Its own consent: a person who turned location off there
/// gives none here.
#[cfg(all(windows, not(test)))]
mod system {
    use std::sync::{Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use itsanas_node::places::Place;
    use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator};

    /// A position the system already had, at most this old, is enough.
    const FRESH: Duration = Duration::from_secs(15 * 60);
    const PATIENCE: Duration = Duration::from_secs(15);
    /// Between two questions of a daemon, answered or not.
    const BETWEEN: Duration = Duration::from_secs(30 * 60);
    /// From 1601, where Windows counts from, to 1970, in seconds.
    const TO_UNIX: i64 = 11_644_473_600;

    /// Between two questions of a daemon that was asked where it is.
    const PRESSED: Duration = Duration::from_secs(60);

    static ASKED: Mutex<(Option<Instant>, Option<Place>)> = Mutex::new((None, None));

    pub(super) fn read() -> Result<Place, String> {
        let denied = concat!(
            "Windows gives no position: turn on location for desktop apps in Settings, ",
            "Privacy & security, Location."
        );
        let asked = || -> windows::core::Result<Option<Place>> {
            if Geolocator::RequestAccessAsync()?.get()? != GeolocationAccessStatus::Allowed {
                return Ok(None);
            }
            let fix = Geolocator::new()?
                .GetGeopositionAsyncWithAgeAndTimeout(FRESH.into(), PATIENCE.into())?
                .get()?
                .Coordinate()?;
            let at = fix.Point()?.Position()?;
            let seconds = fix.Timestamp()?.UniversalTime / 10_000_000 - TO_UNIX;
            Ok(Place::at(
                at.Latitude,
                at.Longitude,
                fix.Accuracy()?,
                u64::try_from(seconds).unwrap_or(0),
            ))
        };
        match asked() {
            Ok(Some(place)) => Ok(place),
            Ok(None) => Err(denied.to_owned()),
            Err(why) => Err(format!("Windows gives no position now: {}", why.message())),
        }
    }

    /// What the last question was answered, and the next one asked on a
    /// thread of its own: a round never waits for a position. `pressed`, an
    /// ask of another machine waits: a minute between two questions rather
    /// than half an hour, and what was answered before is not the answer.
    pub(super) fn ask_aside(pressed: bool) -> Option<Place> {
        let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
        let between = if pressed { PRESSED } else { BETWEEN };
        if asked.0.is_none_or(|at| at.elapsed() >= between) {
            asked.0 = Some(Instant::now());
            if pressed {
                asked.1 = None;
            }
            std::thread::spawn(|| {
                if let Ok(place) = read() {
                    ASKED.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(place);
                }
            });
        }
        asked.1.take()
    }
}

#[cfg(not(all(windows, not(test))))]
mod system {
    use itsanas_node::places::Place;

    pub(super) fn read() -> Result<Place, String> {
        Err("this system was not asked".to_owned())
    }

    pub(super) const fn ask_aside(_pressed: bool) -> Option<Place> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) = Node::create(
            &dir.path().join("node"),
            crate::testing::PASSPHRASE,
            "camille",
        )
        .expect("create");
        (dir, node)
    }

    #[test]
    fn a_position_is_written_only_once_the_choice_is_made_and_is_shown_with_its_age() {
        let (_dir, mut node) = machine();
        assert!(
            write(&node, node.config.locate, 45.764, 4.8357).is_err(),
            "off, and taken"
        );
        assert!(
            listing(&node, &node.config)
                .expect("list")
                .contains("gives no position: its choice is off")
        );
        node.choose_locate(Locate::Exact).expect("choose");
        assert!(
            write(&node, node.config.locate, 91.0, 0.0).is_err(),
            "a point off the Earth"
        );
        write(&node, node.config.locate, 45.764, -4.8357).expect("write");
        let said = listing(&node, &node.config).expect("list");
        assert!(
            said.contains("45.76400, -4.83570  written by hand  just now  (this machine)"),
            "{said}"
        );
    }

    /// "Gives no position" covered four cases: a machine whose choice is on
    /// and waits for its first position, one whose choice is off, another
    /// that said it gives none, and one this machine never heard from.
    #[test]
    fn a_machine_without_a_position_says_whether_it_waits_is_off_or_was_never_heard() {
        let (dir, mut laptop) = machine();
        let now = itsanas_discover::now_unix();
        let phrase = laptop.user.master().to_recovery_phrase().expect("phrase");
        let sibling = |name: &str| {
            let node = Node::restore(
                &dir.path().join(name),
                crate::testing::PASSPHRASE,
                "camille",
                &phrase,
            )
            .expect("restore");
            laptop
                .admit_roster(&[node.claim_bytes(now)])
                .expect("admit");
            node.admit_roster(&[laptop.claim_bytes(now)])
                .expect("admit");
            node
        };
        let (mut phone, mut pi, tablet) = (sibling("phone"), sibling("pi"), sibling("tablet"));
        phone.choose_locate(Locate::Exact).expect("choose");
        phone
            .place_read(Place::at(45.7, 4.8, 10.0, now).expect("a place"), now)
            .expect("read");
        pi.choose_locate(Locate::Exact).expect("choose");
        pi.place_read(Place::at(48.8, 2.3, 10.0, now).expect("a place"), now)
            .expect("read");
        pi.choose_locate(Locate::Off).expect("choose");
        for other in [&phone, &pi] {
            laptop
                .take_places(&other.place_rows().expect("rows"))
                .expect("take");
        }
        let said = |laptop: &Node| -> Vec<(String, String)> {
            list(laptop).expect("list")["machines"]
                .as_array()
                .expect("machines")
                .iter()
                .map(|m| {
                    (
                        m["id"].as_str().unwrap_or_default().to_owned(),
                        m["said"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect()
        };
        let of = |node: &Node, all: &[(String, String)]| {
            let id = node.store.device_id().to_string();
            all.iter().find(|(seen, _)| *seen == id).map_or_else(
                || panic!("{id} not listed: {all:?}"),
                |(_, said)| said.clone(),
            )
        };
        let all = said(&laptop);
        assert_eq!(of(&laptop, &all), "off", "this machine's choice is off");
        assert_eq!(of(&phone, &all), "given");
        assert_eq!(of(&pi, &all), "off", "its row says it gives none");
        assert_eq!(of(&tablet, &all), "unheard", "never heard from");
        laptop.choose_locate(Locate::Exact).expect("choose");
        let all = said(&laptop);
        assert_eq!(of(&laptop, &all), "waiting", "on, and no position yet");
        let text = listing(&laptop, &laptop.config).expect("list");
        for phrase in [
            "no position yet: waiting for the first one",
            "gives no position: its choice is off",
            "never heard from by this machine",
        ] {
            assert!(text.contains(phrase), "no {phrase:?} in:\n{text}");
        }
    }

    /// A date in the future would read "just now" for as long as it is ahead.
    /// Sabotage: take the age of any date.
    #[test]
    fn a_position_dated_in_the_future_is_called_wrong() {
        let (_dir, mut node) = machine();
        node.choose_locate(Locate::Exact).expect("choose");
        let tomorrow = itsanas_discover::now_unix() + 86_400;
        node.place_read(
            Place::at(1.0, 2.0, 30.2, tomorrow).expect("a place"),
            tomorrow,
        )
        .expect("read");
        let said = listing(&node, &node.config).expect("list");
        assert!(said.contains("within 31 m  dated in the future"), "{said}");
    }
}
