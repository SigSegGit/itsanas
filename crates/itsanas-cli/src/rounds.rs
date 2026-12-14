//! The machines to talk to, and one round against them.
//!
//! One list for every path that dials, whichever shell asks.

use std::collections::BTreeSet;

use itsanas_crypto::DeviceId;
use itsanas_node::Node;

/// The machines to talk to: any address typed in, the account's own from the
/// coordinator, pinned, then the address book's, a parked one through its
/// relay: what `itsanas sync` and `get` dial (`account_targets`).
///
/// One list for every path that dials. The phone read `peers` alone and said
/// "no machine is configured" while the owner's Windows node ran on the same
/// account (2026-10-31), first for a round and then for a fetch. Until
/// 2026-11-17 it also dropped every machine parked on a relay (§8 0v), so a
/// phone away from home reached none of them, and knew nobody when the
/// coordinator was down.
pub fn targets(node: &Node) -> Vec<(String, Option<DeviceId>)> {
    crate::account_targets(node, None)
}

/// How long a phone listens for its machines on the local network.
pub const NEARBY_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// The account's machines on this local network, asked: a beacon from an
/// ephemeral port, which their daemons answer at once
/// (`discovery::answer_if_asked`). A phone runs no daemon, so without asking
/// it would hear one only by listening through a 30 s beacon interval; with
/// no coordinator to read (none reachable, no internet at home) it reached
/// none of them (ROADMAP M12). Empty when the network allows no broadcast.
pub fn nearby(node: &Node) -> Vec<(String, Option<DeviceId>)> {
    // Not from the unit tests: every test binary that syncs would listen on
    // every interface, and a developer's Windows asks its firewall each time
    // (`heard_nearby`, on loopback, is what the tests run).
    if cfg!(test) {
        return Vec::new();
    }
    itsanas_discover::Lan::announcer(itsanas_discover::DEFAULT_PORT)
        .map(|lan| heard_nearby(node, &lan, NEARBY_WAIT))
        .unwrap_or_default()
}

/// [`nearby`] on `lan`, for `wait`.
pub fn heard_nearby(
    node: &Node,
    lan: &itsanas_discover::Lan,
    wait: std::time::Duration,
) -> Vec<(String, Option<DeviceId>)> {
    let household = itsanas_discover::HouseholdKey::of(&node.user);
    // The beacon names a port; a phone that hosts listens there, and one that
    // does not is dialled there for nothing and backed off.
    let port = node
        .config
        .listen
        .rsplit(':')
        .next()
        .and_then(|port| port.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .unwrap_or(9797);
    if lan.announce(&node.device, &household, port).is_err() {
        return Vec::new();
    }
    let mine = node.store.device_id();
    let until = std::time::Instant::now() + wait;
    let mut heard = std::collections::BTreeMap::new();
    while let Some(left) = until
        .checked_duration_since(std::time::Instant::now())
        .filter(|left| !left.is_zero())
    {
        match lan.receive_from(left) {
            Ok(Some((announcement, from)))
                if announcement.is_mine(&household) && announcement.device != mine =>
            {
                heard.insert(
                    announcement.device,
                    std::net::SocketAddr::new(from.ip(), announcement.port).to_string(),
                );
            }
            Ok(None) => break,
            _ => {}
        }
    }
    heard
        .into_iter()
        .map(|(device, at)| (at, Some(device)))
        .collect()
}

/// Dial `target`, through its relay when it is parked (`connect_peer`).
///
/// # Errors
///
/// Whatever the dial or the handshake fails on.
pub fn connect(
    node: &Node,
    target: &str,
    pinned: Option<DeviceId>,
) -> itsanas_net::Result<itsanas_net::PeerClient> {
    crate::connect_peer(target, &node.device, node.store.owner(), pinned)
}

/// What a phone says when there is nobody to talk to.
pub const NO_MACHINE_YET: &str = "no other machine of this account is known yet: is ITSaNAS \
                              running on another of your machines?";

/// What one round against a list of machines did.
#[derive(Debug, Default)]
pub struct RoundTotals {
    pub reached: usize,
    pub adopted: usize,
    pub sent: u64,
    pub released: usize,
    pub freed: u64,
    pub unreachable: Vec<String>,
    /// The time given ran out with machines still to meet.
    pub cut: bool,
}

/// Run one round against each machine of `targets`; one that fails is
/// counted, not fatal.
///
/// One round per machine: the coordinator lists one at each of its addresses
/// (the LAN one and the public one, both up at home), and a phone ran a whole
/// round at each, pushing and pulling twice for one machine.
pub fn run_round(
    node: &Node,
    targets: &[(String, Option<DeviceId>)],
    scope: itsanas_net::session::Scope,
) -> RoundTotals {
    run_round_within(node, targets, scope, None)
}

/// [`run_round`] that begins with no other machine once `limit` has gone by: a
/// phone's system ends a background job at ten minutes, in the middle of
/// whatever it does. A session begun has its own bound
/// ([`itsanas_net::transport::PEER_SESSION_BUDGET`]).
pub fn run_round_within(
    node: &Node,
    targets: &[(String, Option<DeviceId>)],
    scope: itsanas_net::session::Scope,
    limit: Option<std::time::Duration>,
) -> RoundTotals {
    let began = std::time::Instant::now();
    let mut totals = RoundTotals::default();
    let mut met = BTreeSet::new();
    for (target, pinned) in targets {
        if limit.is_some_and(|limit| began.elapsed() >= limit) {
            totals.cut = true;
            break;
        }
        if pinned.is_some_and(|device| met.contains(&device)) {
            continue;
        }
        let Ok(mut client) = connect(node, target, *pinned) else {
            totals.unreachable.push(target.clone());
            continue;
        };
        met.insert(client.peer_device());
        let _ = node.introduce(&mut client, itsanas_discover::now_unix());
        // A position not exchanged waits for the next round; the files do not.
        let _ = node.exchange_places(&mut client);

        match itsanas_node::round(
            &node.store,
            &node.vault,
            &node.config.keeping(),
            &mut client,
            scope,
        ) {
            Ok((report, keeping)) => {
                totals.reached += 1;
                totals.adopted += report.pull.adopted;
                totals.sent = totals.sent.saturating_add(report.push.bytes_sent);
                totals.released += keeping.released;
                totals.freed = totals.freed.saturating_add(keeping.freed);
            }
            Err(_) => totals.unreachable.push(target.clone()),
        }
    }
    totals
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine the coordinator lists at two addresses got a round at each.
    /// Sabotage: dial every address of a machine already met.
    #[test]
    fn red_team_a_machine_listed_at_two_addresses_gets_one_round() {
        crate::testing::with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (pi, phrase) =
                crate::testing::phone(&dir.path().join("pi"), coordinator, "camille", None);
            let (phone, _) = crate::testing::phone(
                &dir.path().join("phone"),
                coordinator,
                "camille",
                Some(&phrase),
            );
            let pi_device = pi.store.device_id();
            let totals = crate::testing::serving(&pi, |at| {
                let twice = [
                    (at.to_string(), Some(pi_device)),
                    (format!("localhost:{}", at.port()), Some(pi_device)),
                ];
                let all = itsanas_net::session::Scope::Everything;
                let out_of_time =
                    run_round_within(&phone, &twice, all, Some(std::time::Duration::ZERO));
                assert!(out_of_time.cut, "a round out of time went on dialling");
                assert_eq!(out_of_time.reached, 0);
                run_round(&phone, &twice, all)
            });
            assert!(!totals.cut);
            assert_eq!(
                totals.reached, 1,
                "a machine listed at two addresses got a round at each: a phone's sync pushes and pulls twice for one machine ({totals:?})"
            );
        });
    }

    /// A phone tells the machine it syncs with where it is, and a machine
    /// that does not know positions yet is synced with all the same.
    /// Sabotage: exchange no position in a round.
    #[test]
    fn red_team_a_round_tells_the_accounts_machine_where_the_phone_is() {
        crate::testing::with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let home = |name: &str| dir.path().join(name);
            let (pi, phrase) = crate::testing::phone(&home("pi"), coordinator, "camille", None);
            let (mut phone, _) =
                crate::testing::phone(&home("phone"), coordinator, "camille", Some(&phrase));
            phone
                .choose_locate(itsanas_node::config::Locate::Exact)
                .expect("choose");
            let place = itsanas_node::places::Place::at(45.764, 4.8357, 20.0, crate::testing::NOW)
                .expect("a place");
            phone.place_read(place, crate::testing::NOW).expect("read");
            let round = |version| {
                crate::testing::serving_version(&pi, version, |at| {
                    run_round(
                        &phone,
                        &[(at.to_string(), Some(pi.store.device_id()))],
                        itsanas_net::session::Scope::Everything,
                    )
                })
            };
            let before = itsanas_net::protocol::PROTOCOL_WITH_PLACES - 1;
            assert_eq!(
                round(before).reached,
                1,
                "an older machine is not synced with"
            );
            assert!(
                pi.places().expect("places").is_empty(),
                "asked of one that cannot know"
            );
            assert_eq!(round(itsanas_net::PROTOCOL_VERSION).reached, 1);
            assert_eq!(
                pi.places().expect("places"),
                [(phone.store.device_id(), place)],
                "the machine it synced with does not know where the phone is"
            );
        });
    }

    /// ROADMAP M12: a phone with no coordinator to read reached none of its
    /// machines on the same Wi-Fi, since it runs no daemon to hear beacons.
    /// It asks now, and a machine of the account answers it at once; a
    /// machine of another account does not. Sabotage: the daemon answers
    /// nobody.
    #[test]
    fn red_team_a_phone_hears_its_accounts_machine_on_the_local_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nowhere: std::net::SocketAddr = "127.0.0.1:9".parse().expect("address");
        let (nas, phrase) =
            crate::testing::phone(&dir.path().join("nas"), nowhere, "camille", None);
        let (phone, _) =
            crate::testing::phone(&dir.path().join("phone"), nowhere, "camille", Some(&phrase));
        let (stranger, _) =
            crate::testing::phone(&dir.path().join("stranger"), nowhere, "bob", None);
        let loopback: std::net::SocketAddr = "127.0.0.1:0".parse().expect("address");
        let daemon = itsanas_discover::Lan::bind_to(loopback, Vec::new()).expect("bind");
        let at = daemon.local_addr().expect("address");
        let answering = |node: &itsanas_node::Node| {
            let household = itsanas_discover::HouseholdKey::of(&node.user);
            let mut last = None;
            if let Ok(Some((announcement, from))) =
                daemon.receive_from(std::time::Duration::from_secs(5))
            {
                crate::discovery::answer_if_asked(
                    &daemon,
                    &node.device,
                    &household,
                    9811,
                    at.port(),
                    (&announcement, from),
                    &mut last,
                );
            }
        };
        let asking = |node: &itsanas_node::Node| {
            let lan = itsanas_discover::Lan::bind_to(loopback, vec![at]).expect("bind");
            heard_nearby(node, &lan, std::time::Duration::from_secs(2))
        };
        let heard = std::thread::scope(|scope| {
            scope.spawn(|| answering(&nas));
            asking(&phone)
        });
        assert_eq!(
            heard,
            vec![("127.0.0.1:9811".to_owned(), Some(nas.store.device_id()))],
            "a phone asking on the local network did not hear its account's machine"
        );
        let heard = std::thread::scope(|scope| {
            scope.spawn(|| answering(&nas));
            asking(&stranger)
        });
        assert!(
            heard.is_empty(),
            "a machine answered a phone of another account: {heard:?}"
        );
    }

    /// A machine parked on a relay (§8 0v) is a phone's target, pinned and in
    /// the form the relayed dial takes; the phone's list dropped it, so away
    /// from home a phone reached no parked machine. Sabotage: drop `relay:`
    /// addresses from the phone's targets.
    #[test]
    fn red_team_a_phone_dials_a_parked_machine_through_its_relay() {
        crate::testing::with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (mut laptop, phrase) =
                crate::testing::phone(&dir.path().join("laptop"), coordinator, "camille", None);
            let (phone, _) = crate::testing::phone(
                &dir.path().join("phone"),
                coordinator,
                "camille",
                Some(&phrase),
            );
            let now = itsanas_discover::now_unix();
            itsanas_node::coordinator::register_with(&laptop, None, now).expect("register");
            let relay = DeviceId::from_bytes([7; 32]);
            let parked = format!(
                "{}{}@203.0.113.5:9797",
                itsanas_node::contact::RELAY_PREFIX,
                relay.to_hex()
            );
            laptop.config.announce = Some(parked.clone());
            itsanas_node::coordinator::announce(&laptop, &parked, now).expect("announce");

            let found = targets(&phone);
            assert!(
                found.contains(&(parked.clone(), Some(laptop.store.device_id()))),
                "a machine parked on a relay is not among a phone's targets, pinned: away from home a phone reaches none of them ({found:?})"
            );
        });
    }
}
