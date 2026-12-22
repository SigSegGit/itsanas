//! Room between accounts (`itsanas room`, Settings, `/api/rooms`): giving
//! some to an account by its name, taking some from another, and the machines
//! a round dials for it. What is given is enforced by the host
//! ([`itsanas_node::owners`]); what is taken only says how much this account
//! may keep ([`itsanas_node::rooms`]).

use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::DeviceId;
use itsanas_node::config::{format_size, parse_size};
use itsanas_node::{coordinator, rooms as heard};
use itsanas_store::rooms::{self, Given, MAX_FROM, MAX_GIVEN, Rooms, Source};
use serde_json::{Value, json};

use crate::cli::RoomAction;
use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

const DAY: u64 = 24 * 60 * 60;

fn usage(what: impl Into<String>) -> Failure {
    Failure::Usage(what.into())
}

/// Give the account called `name` `bytes` on each machine of this one that
/// hosts, for `days` or without end, at `price` thousandths of a test credit
/// a terabyte a month; 0 bytes gives nothing more.
///
/// # Errors
///
/// If nobody has that name, or too many accounts are given room already.
pub fn give(
    node: &Node,
    name: &str,
    bytes: u64,
    days: Option<u64>,
    price: u64,
    now: u64,
) -> Result<String, Failure> {
    let name = name.trim();
    let given = Rooms::read(&node.store, &node.vault)?.given;
    if bytes == 0 {
        let to = given
            .iter()
            .find(|given| given.name == name)
            .ok_or_else(|| usage(format!("no room is given to {name}")))?;
        rooms::end(&node.store, &node.vault, to.to)?;
        crate::locating::ask::round_now(node);
        return Ok(format!(
            "{name} is given no more room. What your machines already hold for them stays."
        ));
    }
    let to = coordinator::find_member(node, name)?.0;
    if given.len() >= MAX_GIVEN && !given.iter().any(|given| given.to == to) {
        return Err(usage(format!(
            "room is given to {MAX_GIVEN} accounts at most: end one first"
        )));
    }
    let until = days.map(|days| now.saturating_add(days.saturating_mul(DAY)));
    let given = Given {
        to,
        name: name.to_owned(),
        bytes,
        until,
        price,
    };
    rooms::give(&node.store, &node.vault, &given)?;
    crate::locating::ask::round_now(node);
    Ok(format!(
        "{name} may keep {} on each of your machines that offers space. They say on theirs: room from {}",
        format_size(bytes),
        node.config.username
    ))
}

/// Take room from the account called `name`.
///
/// # Errors
///
/// If nobody has that name, or room is taken from too many accounts.
pub fn take_from(node: &Node, name: &str) -> Result<String, Failure> {
    let name = name.trim();
    let from = Rooms::read(&node.store, &node.vault)?.from;
    let account = coordinator::find_member(node, name)?.0;
    if from.len() >= MAX_FROM && !from.iter().any(|from| from.account == account) {
        return Err(usage(format!(
            "room is taken from {MAX_FROM} accounts at most: leave one first"
        )));
    }
    let source = Source {
        account,
        name: name.to_owned(),
    };
    rooms::take_from(&node.store, &node.vault, &source)?;
    node.apply_rooms(None)?;
    crate::locating::ask::round_now(node);
    Ok(format!(
        "Your machines keep copies at {name}'s from the next round, in the room they give you."
    ))
}

/// Take no more room from the account called `name`.
///
/// # Errors
///
/// If none is taken from it.
pub fn leave(node: &Node, name: &str) -> Result<String, Failure> {
    let name = name.trim();
    let from = Rooms::read(&node.store, &node.vault)?.from;
    let source = from
        .iter()
        .find(|from| from.name == name)
        .ok_or_else(|| usage(format!("no room is taken from {name}")))?;
    rooms::leave(&node.store, &node.vault, source.account)?;
    node.apply_rooms(None)?;
    Ok(format!("No more room is taken from {name}."))
}

/// Both sides, for the page and `--json`.
///
/// # Errors
///
/// If the store or the vault cannot be read.
pub fn to_json(node: &Node, now: u64) -> Result<Value, Failure> {
    let rooms = Rooms::read(&node.store, &node.vault)?;
    let mut given = Vec::new();
    for room in &rooms.given {
        given.push(json!({
            "name": room.name,
            "bytes": room.bytes,
            "until": room.until,
            "ended": room.until.is_some_and(|until| until <= now),
            "held": node.vault.held_bytes_for(room.to)?,
            "price": room.price,
        }));
    }
    let said = heard::heard(&node.home);
    let uptimes = node.store.uptimes()?;
    let mut from = Vec::new();
    for source in &rooms.from {
        let (mut machines, mut bytes, mut owed) = (0u64, 0u64, 0u64);
        for heard in said
            .iter()
            .filter(|heard| heard.account == source.account && heard.at(now) > 0)
        {
            machines += 1;
            bytes = bytes.saturating_add(heard.at(now));
            if heard.room.price > 0 {
                owed = owed.saturating_add(owed_to(node, heard, &uptimes, now)?);
            }
        }
        from.push(json!({
            "name": source.name,
            "machines": machines,
            "bytes": bytes,
            "owed": owed,
        }));
    }
    Ok(json!({
        "hosting": node.config.offered_bytes() > 0,
        "given": given,
        "from": from,
        "earned": heard::earned(&node.home, now),
    }))
}

/// What this account would owe `heard`'s machine for the period so far, in
/// thousandths of a test credit ([`heard::meter`]).
fn owed_to(
    node: &Node,
    heard: &heard::Heard,
    uptimes: &[(DeviceId, itsanas_placement::Uptime)],
    now: u64,
) -> Result<u64, Failure> {
    // Too little seen of it to tell: every hour counts as answered.
    let answered = uptimes
        .iter()
        .find(|(device, _)| *device == heard.device)
        .and_then(|(_, uptime)| {
            let lost = itsanas_placement::lost_after(Some(uptime));
            uptime.availability(now / 3600, lost / 3600)
        })
        .unwrap_or(1000);
    let proved = node.store.bytes_held_by(&heard.device)?;
    let room = heard.room;
    Ok(heard::meter::owed(
        room.used, room.price, proved, answered, now,
    ))
}

/// Thousandths of a test credit, as written.
fn credits(thousandths: u64) -> String {
    format!("{}.{:03}", thousandths / 1000, thousandths % 1000)
}

/// `2.5` test credits as thousandths.
fn parse_credits(text: &str) -> Option<u64> {
    let (whole, part) = text.trim().split_once('.').unwrap_or((text.trim(), ""));
    if part.len() > 3 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part: u64 = format!("{part:0<3}").parse().ok()?;
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(part)
}

/// The machines of the accounts room is taken from, as `(device, address)`,
/// the reachable first: what every path that dials adds to the account's own.
/// An account the coordinator cannot answer for waits for the next round.
pub(crate) fn machines(node: &Node) -> Vec<(DeviceId, String)> {
    if node.config.coordinator.is_none() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for account in heard::sources(&node.home) {
        match coordinator::peers(node, account) {
            Ok(theirs) => found.extend(theirs),
            Err(error) => println!(
                "coordinator: could not say where the machines of {} are ({error})",
                account.short()
            ),
        }
    }
    found
}

/// `itsanas room`, by the daemon while one holds the store.
pub(crate) fn command(home: &Path, action: Option<&RoomAction>) -> crate::error::Result<()> {
    let refused = |failure: Failure| crate::error::CliError::Usage(failure.message());
    let ask = match action {
        None => Ask::new("rooms", &[]),
        Some(RoomAction::Give {
            name,
            size,
            days,
            price,
        }) => {
            let price = price.as_deref().unwrap_or("0");
            let price = parse_credits(price)
                .ok_or_else(|| {
                    crate::error::CliError::Usage(format!(
                        "{price:?} is not a price: a number, with three decimals at most"
                    ))
                })?
                .to_string();
            let bytes = parse_size(size)?.to_string();
            let days = days.map(|days| days.to_string()).unwrap_or_default();
            Ask::new(
                "rooms.save",
                &[
                    ("action", "give"),
                    ("name", name),
                    ("bytes", &bytes),
                    ("days", &days),
                    ("price", &price),
                ],
            )
        }
        Some(RoomAction::From { name }) => {
            Ask::new("rooms.save", &[("action", "from"), ("name", name)])
        }
        Some(RoomAction::Leave { name }) => {
            Ask::new("rooms.save", &[("action", "leave"), ("name", name)])
        }
    };
    let answered = match crate::desk::ask(home, &ask) {
        Some(answer) => answer,
        None => ask.on(&mut crate::opening::open(home)?),
    };
    let shown: Value = serde_json::from_str(&answered.map_err(refused)?)
        .map_err(|error| crate::error::CliError::Usage(error.to_string()))?;
    print!("{}", render(&shown));
    Ok(())
}

fn render(shown: &Value) -> String {
    let size = |value: &Value| format_size(value.as_u64().unwrap_or(0));
    let name = |value: &Value| value["name"].as_str().unwrap_or_default().to_owned();
    let mut out = String::new();
    if let Some(said) = shown["said"].as_str().filter(|said| !said.is_empty()) {
        let _ = writeln!(out, "{said}\n");
    }
    let rows = |key: &str| shown[key].as_array().cloned().unwrap_or_default();
    let _ = writeln!(out, "room given, on each machine that offers space");
    for row in rows("given") {
        let end = match row["until"].as_u64() {
            Some(_) if row["ended"] == true => ", ended".to_owned(),
            Some(until) => format!(
                ", for {} more day(s)",
                until
                    .saturating_sub(itsanas_discover::now_unix())
                    .div_ceil(DAY)
            ),
            None => String::new(),
        };
        let price = match row["price"].as_u64() {
            Some(price) if price > 0 => {
                format!(", at {} test credits a TB a month", credits(price))
            }
            _ => String::new(),
        };
        let _ = writeln!(
            out,
            "  {}  {}{end}, {} used here{price}",
            name(&row),
            size(&row["bytes"]),
            size(&row["held"])
        );
    }
    if rows("given").is_empty() {
        let _ = writeln!(out, "  none");
    } else if shown["hosting"] == false {
        let _ = writeln!(
            out,
            "  this machine offers no space, so it holds none of it"
        );
    }
    let _ = writeln!(out, "room taken from others");
    for row in rows("from") {
        let machines = row["machines"].as_u64().unwrap_or(0);
        let owed = match row["owed"].as_u64() {
            Some(owed) if owed > 0 => {
                format!(", {} test credits this month (no money)", credits(owed))
            }
            _ => String::new(),
        };
        let _ = if machines == 0 {
            writeln!(out, "  {}  nothing said yet", name(&row))
        } else {
            writeln!(
                out,
                "  {}  {} on {machines} machine(s){owed}",
                name(&row),
                size(&row["bytes"])
            )
        };
    }
    if rows("from").is_empty() {
        let _ = writeln!(out, "  none");
    } else {
        let _ = writeln!(
            out,
            "  this account may keep {} more: each file takes its place on two machines",
            size(&shown["earned"])
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use itsanas_net::PeerServer;

    use super::*;
    use crate::testing::{coordinator_keys, hosting, noise, phone, with_directory};

    const GB: u64 = 1_000_000_000;

    /// A machine of `username`, enrolled, that pins its coordinator and says
    /// it is at `at` when it hosts.
    fn member(
        home: &Path,
        coordinator: std::net::SocketAddr,
        username: &str,
        phrase: Option<&str>,
        at: Option<&PeerServer>,
    ) -> (Node, String) {
        let (mut node, phrase) = phone(home, coordinator, username, phrase);
        node.config.coordinator_device = Some(coordinator_keys().device_id().to_hex());
        let now = itsanas_discover::now_unix();
        coordinator::ensure_enrolled(&node, now).expect("enrol");
        if let Some(server) = at {
            let at = server.local_addr().expect("address").to_string();
            coordinator::announce(&node, &at, now).expect("announce");
        }
        (node, phrase)
    }

    fn round(node: &Node) -> Value {
        let now = itsanas_discover::now_unix();
        let said = crate::phone::sync_node(node, false, now)
            .unwrap_or_else(|failure| panic!("a round: {}", failure.message()));
        serde_json::from_str(&said).expect("JSON")
    }

    /// A phone that is its account's only machine and offers nothing had no
    /// copy anywhere. Given room, its files are kept at the giver's, count in
    /// what it may keep, and come back on a new phone from the words and the
    /// giver's name; without it the same host takes nothing. Sabotages:
    /// admit nothing beyond the pledge; leave the givers out of a phone's
    /// round; do not ask what room is given.
    #[test]
    fn red_team_a_phone_alone_keeps_its_files_in_the_room_it_is_given() {
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let home = |name: &str| dir.path().join(name);
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let (nas, _) = member(&home("nas"), coordinator, "alice", None, Some(&door));
            let (bob, words) = member(&home("bob"), coordinator, "bob", None, None);
            let photo = noise(300_000);
            bob.store.write_file("photo.jpg", &photo).expect("write");
            bob.store.flush_segment().expect("flush");
            let held = || {
                nas.vault
                    .held_bytes_for(bob.store.owner())
                    .expect("held bytes")
            };

            take_from(&bob, "alice").expect("take");
            let refused = hosting(&door, &nas, |_| round(&bob));
            assert_eq!(refused["reached"], 1, "{refused}");
            assert_eq!(held(), 0, "an account given nothing was let store");

            let now = itsanas_discover::now_unix();
            let before = Node::account_allowed(&bob.home, &bob.config);
            give(&nas, "bob", GB, None, 0, now).expect("give");
            let sent = hosting(&door, &nas, |_| round(&bob));
            assert!(held() >= 300_000, "the room given took nothing: {sent}");
            assert_eq!(
                Node::account_allowed(&bob.home, &bob.config),
                before + GB / 2,
                "the room given is not counted in what the account may keep"
            );

            let new = member(&home("new"), coordinator, "bob", Some(&words), None).0;
            take_from(&new, "alice").expect("take");
            hosting(&door, &nas, |_| {
                round(&new);
                round(&new)
            });
            assert_eq!(
                new.store.read_file("photo.jpg").expect("read"),
                Some(photo),
                "a lost phone's files did not come back from the room it was given"
            );
        });
    }

    /// Room that ends takes nothing new and deletes nothing. Sabotage: keep
    /// admitting past the end.
    #[test]
    fn red_team_room_given_no_more_takes_nothing_new_and_deletes_nothing() {
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
            let write = |name: &str, bytes| {
                bob.store.write_file(name, &noise(bytes)).expect("write");
                bob.store.flush_segment().expect("flush");
            };
            let held = || nas.vault.held_bytes_for(bob.store.owner()).expect("held");
            let now = itsanas_discover::now_unix();
            take_from(&bob, "alice").expect("take");
            give(&nas, "bob", GB, Some(1), 0, now).expect("give");
            write("first", 100_000);
            hosting(&door, &nas, |_| round(&bob));
            let first = held();
            assert!(first >= 100_000, "{first}");

            give(&nas, "bob", 0, None, 0, now).expect("end");
            write("second", 200_000);
            hosting(&door, &nas, |_| round(&bob));
            assert_eq!(held(), first, "room given no more took or lost something");
            let shown = to_json(&bob, now).expect("json");
            assert_eq!(shown["earned"], 0, "{shown}");
            for (text, thousandths) in [("2.5", Some(2500)), ("0", Some(0)), ("1.2345", None)] {
                assert_eq!(parse_credits(text), thousandths, "{text}");
            }
            assert!(give(&nas, "nobody-here", GB, None, 0, now).is_err());
        });
    }
}
