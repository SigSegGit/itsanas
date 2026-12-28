//! Room between accounts (`itsanas room`, Settings, `/api/rooms`): giving
//! some to an account by its name, taking some from another, and the machines
//! a round dials for it. What is given is enforced by the host
//! ([`itsanas_node::owners`]); what is taken only says how much this account
//! may keep ([`itsanas_node::rooms`]).

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use itsanas_crypto::{DeviceId, UserId};
use itsanas_discover::LocalNets;
use itsanas_node::config::{format_size, parse_size};
use itsanas_node::rooms::meter::{self, Count, PERIOD};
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
    let (name, code) = coordinator::named(name);
    let rooms = Rooms::read(&node.store, &node.vault)?;
    if bytes == 0 {
        let given = rooms
            .giving()
            .find(|given| given.name == name)
            .ok_or_else(|| usage(format!("no room is given to {name}")))?;
        let ended = Given {
            bytes: 0,
            ..given.clone()
        };
        rooms::give(&node.store, &node.vault, &ended)?;
        chosen(node)?;
        return Ok(format!(
            "{name} is given no more room. What your machines already hold for them stays."
        ));
    }
    let to = coordinator::find_member(node, &crate::sharing::typed(name, code))?.0;
    let earlier = rooms.given.iter().map(|given| (&*given.name, given.to));
    crate::sharing::same_account(name, to, code, earlier)?;
    let before = rooms.given.iter().find(|given| given.to == to);
    if !before.is_some_and(Given::stands) && rooms.giving().count() >= MAX_GIVEN {
        return Err(usage(format!(
            "room is given to {MAX_GIVEN} accounts at most: end one first"
        )));
    }
    let given = Given {
        to,
        name: name.to_owned(),
        bytes,
        until: days.map(|days| now.saturating_add(days.saturating_mul(DAY))),
        price,
        most: before.map_or(bytes, |before| before.most.max(bytes)),
    };
    rooms::give(&node.store, &node.vault, &given)?;
    chosen(node)?;
    Ok(format!(
        "{name} may keep {} on each of your machines that offers space. They say on theirs: room from {}",
        format_size(bytes),
        node.config.username
    ))
}

/// Hold to a choice just made, and carry it to the others.
pub(crate) fn chosen(node: &Node) -> Result<(), Failure> {
    crate::daemon::refresh_rooms(node, true).map_err(|error| usage(error.to_string()))?;
    crate::daemon::note_round(node);
    Ok(())
}

/// Take room from the account called `name`.
///
/// # Errors
///
/// If nobody has that name, or room is taken from too many accounts.
pub fn take_from(node: &Node, name: &str) -> Result<String, Failure> {
    let name = name.trim();
    let rooms = Rooms::read(&node.store, &node.vault)?;
    let account = coordinator::find_member(node, name)?.0;
    if rooms.taking().count() >= MAX_FROM && !rooms.taking().any(|from| from.account == account) {
        return Err(usage(format!(
            "room is taken from {MAX_FROM} accounts at most: leave one first"
        )));
    }
    let source = Source {
        account,
        name: name.to_owned(),
        left: false,
    };
    rooms::take_from(&node.store, &node.vault, &source)?;
    chosen(node)?;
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
    let rooms = Rooms::read(&node.store, &node.vault)?;
    let source = rooms
        .taking()
        .find(|from| from.name == name)
        .ok_or_else(|| usage(format!("no room is taken from {name}")))?;
    let source = Source {
        left: true,
        ..source.clone()
    };
    rooms::take_from(&node.store, &node.vault, &source)?;
    chosen(node)?;
    Ok(format!(
        "Nothing more is sent to {name}'s machines. A file they alone keep is still fetched from there."
    ))
}

/// Both sides, for the page and `--json`.
///
/// # Errors
///
/// If the store or the vault cannot be read.
pub fn to_json(node: &Node, now: u64) -> Result<Value, Failure> {
    let rooms = Rooms::read(&node.store, &node.vault)?;
    let counts = meter::counts(&node.home);
    // This period's, in thousandths of a test credit.
    let so_far = |taken: bool, account: UserId| {
        counts
            .iter()
            .filter(|count| count.period == now / PERIOD)
            .filter(|count| count.device.is_some() == taken && count.account == account)
            .fold(0u64, |sum, count| sum.saturating_add(count.cost()))
    };
    let mut given = Vec::new();
    for room in rooms.giving() {
        given.push(json!({
            "name": room.name,
            "bytes": room.bytes,
            "until": room.until,
            "ended": room.until.is_some_and(|until| until <= now),
            "held": node.vault.held_bytes_for(room.to)?,
            "price": room.price,
            "owed": so_far(false, room.to),
            "full": meter::whole(room.bytes, room.price),
        }));
    }
    let said = heard::heard(&node.home);
    let mut from = Vec::new();
    for source in rooms.taking() {
        let (mut machines, mut bytes, mut price) = (0u64, 0u64, 0u64);
        for heard in said
            .iter()
            .filter(|heard| heard.account == source.account && heard.at(now) > 0)
        {
            machines += 1;
            bytes = bytes.saturating_add(heard.at(now));
            price = price.max(heard.room.price);
        }
        from.push(json!({
            "name": source.name,
            "machines": machines,
            "bytes": bytes,
            "price": price,
            "owed": so_far(true, source.account),
        }));
    }
    Ok(json!({
        "hosting": node.config.offered_bytes() > 0,
        "given": given,
        "from": from,
        "earned": heard::earned(&node.home, now),
        "months": months(&rooms, &counts, now),
    }))
}

/// The counts of the periods that ended, the latest first: one line for each
/// account and side, its machines together.
fn months(rooms: &Rooms, counts: &[Count], now: u64) -> Vec<Value> {
    let mut sums: BTreeMap<(Reverse<u64>, bool, UserId), (u64, u64)> = BTreeMap::new();
    for count in counts.iter().filter(|count| count.period < now / PERIOD) {
        let key = (Reverse(count.period), count.device.is_some(), count.account);
        let sum = sums.entry(key).or_default();
        sum.0 = sum.0.saturating_add(count.cost());
        sum.1 = sum.1.saturating_add(count.average());
    }
    sums.into_iter()
        .filter(|(_, (credits, _))| *credits > 0)
        .map(|((Reverse(period), taken, account), (credits, average))| {
            json!({
                "from": period * PERIOD,
                "taken": taken,
                "name": name_of(rooms, account),
                "credits": credits,
                "average": average,
            })
        })
        .collect()
}

/// The name an account was given room, or room was taken, under.
fn name_of(rooms: &Rooms, account: UserId) -> String {
    let given = rooms.given.iter().find(|given| given.to == account);
    let from = rooms.from.iter().find(|from| from.account == account);
    given
        .map(|given| given.name.clone())
        .or_else(|| from.map(|from| from.name.clone()))
        .unwrap_or_else(|| account.short())
}

/// `2026-12-24`.
fn day(unix: u64) -> String {
    let days = i64::try_from(unix / DAY).unwrap_or(0);
    let (year, month, day) = itsanas_store::gallery::civil(days);
    format!("{year}-{month:02}-{day:02}")
}

/// Thousandths of a test credit, as written.
fn credits(thousandths: u64) -> String {
    format!("{}.{:03}", thousandths / 1000, thousandths % 1000)
}

/// `2.5` test credits as thousandths.
pub(crate) fn parse_credits(text: &str) -> Option<u64> {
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
    machines_of(node, &heard::sources(&node.home))
}

/// The machines of the accounts it takes no more from: asked for a file no
/// machine of the account has.
pub(crate) fn machines_left(node: &Node) -> Vec<(DeviceId, String)> {
    machines_of(node, &heard::left(&node.home))
}

pub(crate) fn machines_of(node: &Node, accounts: &[UserId]) -> Vec<(DeviceId, String)> {
    if accounts.is_empty() || node.config.coordinator.is_none() {
        return Vec::new();
    }
    let nets = LocalNets::of_this_machine();
    let mut found = Vec::new();
    for account in accounts {
        match coordinator::peers(node, *account) {
            Ok(theirs) => found.extend(
                theirs
                    .into_iter()
                    .take(MAX_MACHINES)
                    .filter_map(|(device, at)| Some((device, dialable(&at, &nets)?))),
            ),
            Err(error) => println!(
                "coordinator: could not say where the machines of {} are ({error})",
                account.short()
            ),
        }
    }
    found
}

/// Most machines of one account a round dials.
const MAX_MACHINES: usize = 8;

/// What of `address`, another account's word, may be dialled: a public one, or
/// one on a network this machine is on (a family's NAS). Never this machine
/// itself, nor a private network it is not on.
fn dialable(address: &str, nets: &LocalNets) -> Option<String> {
    let (relay, list) = match address.strip_prefix(itsanas_node::contact::RELAY_PREFIX) {
        Some(rest) => {
            let (id, at) = rest.split_once('@')?;
            (Some(id), at)
        }
        None => (None, address),
    };
    let kept: Vec<&str> = list
        .split(',')
        .map(str::trim)
        .filter(|entry| match entry.parse::<std::net::SocketAddr>() {
            // The tests' machines are all this one.
            Ok(at) if at.ip().is_loopback() => cfg!(test),
            Ok(at) => {
                !nets.holds(at.ip())
                    && (nets.on_link(at.ip()) || !coordinator::is_private_address(entry))
            }
            // A name: resolved when dialled, as for a host the coordinator names.
            Err(_) => !entry.is_empty(),
        })
        .collect();
    if kept.is_empty() {
        return None;
    }
    let kept = kept.join(",");
    Some(match relay {
        Some(id) => format!("{}{id}@{kept}", itsanas_node::contact::RELAY_PREFIX),
        None => kept,
    })
}

/// `itsanas room`, by the daemon while one holds the store.
pub(crate) fn command(home: &Path, action: Option<&RoomAction>) -> crate::error::Result<()> {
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
    print!("{}", render(&crate::desk::shown(home, &ask)?));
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
                let so_far = row["owed"].as_u64().unwrap_or(0);
                format!(
                    ", at {} test credits a TB a month ({} so far here, no money)",
                    credits(price),
                    credits(so_far)
                )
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
    for (at, row) in rows("months").iter().enumerate() {
        if at == 0 {
            let _ = writeln!(out, "months that ended, in test credits (no money)");
        }
        let whose = if row["taken"] == true {
            "owed to"
        } else {
            "earned from"
        };
        let _ = writeln!(
            out,
            "  {}  {} {whose} {}, {} kept on average",
            day(row["from"].as_u64().unwrap_or(0)),
            credits(row["credits"].as_u64().unwrap_or(0)),
            name(row),
            size(&row["average"])
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use itsanas_net::PeerServer;

    use super::*;
    use crate::testing::{hosting, member, noise, with_directory};

    const GB: u64 = 1_000_000_000;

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

    fn an_hour_passes(home: &Path) {
        let path = home.join("room-meter");
        let mut later = String::new();
        for line in std::fs::read_to_string(&path).expect("counted").lines() {
            let (rest, at) = line.rsplit_once(' ').expect("words");
            let at = at.parse::<u64>().expect("time") - 3600;
            let _ = writeln!(later, "{rest} {at}");
        }
        std::fs::write(&path, later).expect("write");
    }

    /// Two accounts, a price, three hours, and a month: each side reads the same
    /// sum, from its own count, and still reads it once the month has ended.
    /// Sabotage: count nothing on the side that takes.
    #[test]
    fn both_sides_count_the_same_month_and_can_read_it_afterwards() {
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
            bob.store.write_file("a", &noise(7 << 19)).expect("write");
            bob.store.flush_segment().expect("flush");
            let now = itsanas_discover::now_unix();
            // A price nobody asks, for a sum to read out of three megabytes.
            let price = 40_000_000_000;
            take_from(&bob, "alice").expect("take");
            give(&nas, "bob", GB, None, price, now).expect("give");
            hosting(&door, &nas, |_| {
                round(&bob);
                round(&bob)
            });
            // Hour after hour on both: their counts are put an hour back. The
            // first one, when the files came, is not owed.
            for _ in 0..3 {
                an_hour_passes(&nas.home);
                an_hour_passes(&bob.home);
                crate::daemon::refresh_rooms(&nas, true).expect("rooms");
                hosting(&door, &nas, |_| round(&bob));
            }
            let shown = |node: &Node, now| to_json(node, now).expect("json");
            let earned = shown(&nas, now)["given"][0]["owed"].as_u64().expect("sum");
            let owed = shown(&bob, now)["from"][0]["owed"].as_u64().expect("sum");
            assert!(owed > 0 && owed <= earned, "{owed} owed, {earned} earned");
            assert!(owed >= earned / 5 * 3, "{owed} owed, {earned} earned");
            assert_eq!(shown(&bob, now)["from"][0]["price"], price);

            let later = now + PERIOD;
            let ended = shown(&bob, later);
            assert_eq!(ended["from"][0]["owed"], 0, "{ended}");
            assert_eq!(ended["months"][0]["credits"], owed, "{ended}");
            assert_eq!(ended["months"][0]["name"], "alice", "{ended}");
            let said = render(&shown(&nas, later));
            assert!(said.contains("earned from bob"), "{said}");
        });
    }

    /// A file only the giver keeps is still asked of it once no more room is
    /// taken, and nothing else is: a round does not dial it. Sabotage: forget
    /// an account when it is left.
    #[test]
    fn red_team_leaving_a_giver_does_not_strand_the_files_it_alone_keeps() {
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
            take_from(&bob, "alice").expect("take");
            let device = nas.store.device_id();
            let dials = |found: Vec<(DeviceId, String)>| found.iter().any(|(at, _)| *at == device);
            assert!(dials(machines(&bob)) && !dials(machines_left(&bob)));
            leave(&bob, "alice").expect("leave");
            assert!(!dials(machines(&bob)), "a giver left is still sent files");
            assert!(
                crate::files::host_targets(&bob)
                    .iter()
                    .any(|(_, at)| *at == Some(device)),
                "a file only the giver keeps can no longer be fetched"
            );
            assert!(
                crate::phone::provers(&bob).all(|(_, at)| at != Some(device)),
                "a photo would leave the phone on the word of a machine nobody checks any more"
            );
        });
    }

    /// A choice made on a machine whose daemon already looked is acted on in
    /// its next round, not an hour later. Sabotage: keep the list of hosts the
    /// coordinator named.
    #[test]
    fn red_team_a_giver_just_added_is_looked_for_at_once() {
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
            crate::daemon::refresh_rooms(&bob, false).expect("rooms");
            assert_eq!(crate::daemon::introduced(&bob), []);
            take_from(&bob, "alice").expect("take");
            crate::daemon::refresh_rooms(&bob, false).expect("rooms");
            assert_eq!(
                crate::daemon::introduced(&bob)
                    .first()
                    .map(|(device, _)| *device),
                Some(nas.store.device_id()),
                "the giver waits for the hourly question to the coordinator"
            );
        });
    }

    /// A host restarts elsewhere: once it did not answer, the coordinator is
    /// asked where it is again, and the list stays meanwhile. Sabotage: wait
    /// for the hour to be over.
    #[test]
    fn red_team_a_host_that_moved_is_asked_for_again() {
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            let (bob, _) = member(&dir.path().join("bob"), coordinator, "bob", None, None);
            take_from(&bob, "alice").expect("take");
            crate::daemon::refresh_rooms(&bob, false).expect("rooms");
            let before = crate::daemon::introduced(&bob);
            assert_eq!(before.len(), 1);
            let elsewhere = PeerServer::bind("127.0.0.1:0").expect("bind");
            let at = elsewhere.local_addr().expect("bound").to_string();
            itsanas_node::coordinator::announce(&nas, &at, itsanas_discover::now_unix())
                .expect("announce");
            crate::daemon::ask_where_they_are(&bob);
            assert_eq!(
                crate::daemon::introduced(&bob),
                before,
                "asked every minute"
            );
            crate::daemon::age_the_list(&bob);
            assert_eq!(crate::daemon::introduced(&bob), before, "asked for nothing");
            crate::daemon::ask_where_they_are(&bob);
            assert_ne!(crate::daemon::introduced(&bob), before);
        });
    }

    /// Another account's word sends this machine to no private network it is
    /// not on, nor to itself. Sabotage: dial what the presence says.
    #[test]
    fn red_team_a_giver_cannot_send_a_machine_to_a_private_network() {
        let ip = |text: &str| text.parse().expect("ip");
        let home = ("eth0".to_owned(), ip("192.168.1.7"), ip("255.255.255.0"));
        let nets = LocalNets::from_interfaces([home]);
        let relay = itsanas_node::contact::RELAY_PREFIX;
        for (said, kept) in [
            ("93.184.216.34:9797", Some("93.184.216.34:9797")),
            ("192.168.1.20:9797", Some("192.168.1.20:9797")),
            ("192.168.1.7:80", None),
            ("10.0.0.1:80", None),
            ("10.0.0.1:80,93.184.216.34:9797", Some("93.184.216.34:9797")),
        ] {
            assert_eq!(dialable(said, &nets).as_deref(), kept, "{said}");
            let behind = format!("{relay}ab@{said}");
            let kept = kept.map(|kept| format!("{relay}ab@{kept}"));
            assert_eq!(dialable(&behind, &nets), kept, "{behind}");
        }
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
