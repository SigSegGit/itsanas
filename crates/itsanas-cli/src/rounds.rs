//! The machines to talk to, and one round against them.
//!
//! One list for every path that dials, whichever shell asks.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use itsanas_crypto::DeviceId;
use itsanas_node::{Node, contact::Contact, filling::After};

use crate::rented;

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
    let until = Instant::now() + wait;
    let mut heard = std::collections::BTreeMap::new();
    while let Some(left) = until
        .checked_duration_since(Instant::now())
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

/// Read the account's logs from the machines that answer, before one of them
/// is withdrawn: its log ends for good where this machine has read it. The
/// machine withdrawn is asked too, and the time taken is bounded: somebody
/// waits, and what is with a machine that is off is said by it later
/// ([`itsanas_store::Store::withdraw`]).
pub(crate) fn read_logs(node: &Node) {
    let until = Instant::now() + Duration::from_secs(20);
    for (target, pinned) in targets(node) {
        if Instant::now() >= until {
            break;
        }
        if let Ok(mut client) = connect(node, &target, pinned) {
            let _ = node.introduce(&mut client, itsanas_discover::now_unix());
            let _ = itsanas_net::session::refresh_tolerant(&node.store, &node.vault, &mut client);
        }
    }
}

/// What a phone says when there is nobody to talk to.
pub const NO_MACHINE_YET: &str = "no other machine of this account is known yet: is ITSaNAS \
                              running on another of your machines? If you have none, somebody \
                              can give you room on theirs: Settings, Room between accounts";

/// What one round against a list of machines did.
#[derive(Debug, Default)]
pub struct RoundTotals {
    pub reached: usize,
    /// Of those, the ones that did what only a real host does
    /// ([`itsanas_net::session::RoundReport::peer_earned_trust`]).
    pub earned: usize,
    pub adopted: usize,
    pub sent: u64,
    pub released: usize,
    pub freed: u64,
    pub unreachable: Vec<String>,
    /// The time given ran out with machines still to meet, or with files still
    /// to send and some of them gone in this round.
    pub cut: bool,
    /// Bytes a second each machine was sent, over [`Self::sent`].
    pub rate: Option<u64>,
}

/// How long one machine is sent files before the next is met, in a round with
/// a limit: every machine is heard and told what is new before a long
/// backlog takes what is left.
const FIRST_SENDING: Duration = Duration::from_secs(20);

/// Less than this left begins no session for the backlog.
const WORTH_DIALLING: Duration = Duration::from_secs(5);

/// How many machines a backlog goes to at once. Two copies elsewhere is the
/// goal ([`crate::SAFE_COPIES`]), and a machine that is slow (a Pi writing to
/// a USB disk, a relay) no longer holds the other copy back; more would share
/// one uplink between copies nobody waits for.
const AT_ONCE: usize = crate::SAFE_COPIES;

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
    run_round_within(node, targets, scope, Limits::default())
}

/// How long a round may take; without either, as long as it takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// No other machine is met once this has gone by: a phone's system ends a
    /// background job at ten minutes, in the middle of whatever it does.
    pub meeting: Option<Duration>,
    /// Files stop being sent about then, and `cut` says some are left. Every
    /// machine is met all the same: one that does not answer must not hide the
    /// next from a round somebody waits for.
    pub sending: Option<Duration>,
}

impl Limits {
    /// The whole round within `limit`, as a background job needs.
    #[must_use]
    pub const fn all(limit: Duration) -> Self {
        Self {
            meeting: Some(limit),
            sending: Some(limit),
        }
    }

    /// What is left of them once `spent` has gone by.
    #[must_use]
    pub fn after(self, spent: Duration) -> Self {
        Self {
            meeting: self.meeting.map(|limit| limit.saturating_sub(spent)),
            sending: self.sending.map(|limit| limit.saturating_sub(spent)),
        }
    }
}

/// [`run_round`] within `limits`. A machine is sent files for
/// twenty seconds, then the next is met; what time is left goes to the
/// backlog, two machines at a time.
pub fn run_round_within(
    node: &Node,
    targets: &[(String, Option<DeviceId>)],
    scope: itsanas_net::session::Scope,
    limits: Limits,
) -> RoundTotals {
    let began = Instant::now();
    let mut totals = RoundTotals::default();
    let mut met = BTreeSet::new();
    // Machines still to be sent files, and how many took some.
    let mut owed = Vec::new();
    let mut took = BTreeSet::new();
    for (target, pinned) in targets {
        if limits.meeting.is_some_and(|limit| began.elapsed() >= limit) {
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
        let device = client.peer_device();
        met.insert(device);
        if limits.sending.is_some() {
            client.send_for(FIRST_SENDING);
        }
        let _ = node.introduce(&mut client, itsanas_discover::now_unix());
        // A position not exchanged waits for the next round; the files do not.
        let _ = node.exchange_places(&mut client);
        let wire = rented::begin(node, target, &mut client, scope);

        match itsanas_node::round(
            &node.store,
            &node.vault,
            &node.config.keeping(),
            &mut client,
            wire,
        ) {
            Ok((report, keeping)) => {
                totals.reached += 1;
                totals.earned += usize::from(report.peer_earned_trust());
                totals.adopted += report.pull.adopted;
                totals.sent = totals.sent.saturating_add(report.push.bytes_sent);
                totals.released += keeping.released;
                totals.freed = totals.freed.saturating_add(keeping.freed);
                if report.push.chunks_accepted > 0 {
                    took.insert(device);
                }
                let made_room = wire.moves_content()
                    && rented::go_on(node, target, &mut client, &report.push, &|| false)
                        == After::MadeRoom;
                if report.push.more || made_room {
                    owed.push((target.clone(), device));
                }
            }
            Err(_) => totals.unreachable.push(target.clone()),
        }
        crate::agreement::compare(node, &mut client, itsanas_discover::now_unix());
        if scope.moves_content() {
            crate::sharing::exchange(node, target, &mut client);
        }
    }
    if let Some(limit) = limits.sending
        && !owed.is_empty()
    {
        let rest = send_the_rest(node, &owed, began + limit);
        totals.sent = totals.sent.saturating_add(rest.sent);
        took.extend(rest.took);
        // Cut short with nothing taken is a machine that takes nothing: going
        // on at once would ask it for ever.
        totals.cut |= rest.more && totals.sent > 0;
    } else {
        totals.cut |= !owed.is_empty() && totals.sent > 0;
    }
    totals.rate = rate(totals.sent, took.len(), began.elapsed());
    totals
}

/// The hosts of other accounts a phone's round goes on to, as a computer's
/// does ([`crate::daemon::introduced`]): those that hold some of this account
/// first. Not one of `own`, met already.
pub(crate) fn hosts(
    node: &Node,
    own: &[(String, Option<DeviceId>)],
) -> Vec<(String, Option<DeviceId>)> {
    let now = itsanas_discover::now_unix();
    let holding = node.store.held_by_each(now).unwrap_or_default();
    let named = crate::daemon::introduced(node);
    let mut hosts = crate::daemon::hosts_met(node).due(named);
    hosts.retain(|(device, _)| !own.iter().any(|(_, met)| *met == Some(*device)));
    hosts.sort_by_key(|(device, _)| !holding.iter().any(|held| held.device == *device));
    hosts
        .into_iter()
        .map(|(device, address)| (address, Some(device)))
        .collect()
}

/// How long hosts are met for in a round without a shorter limit: one that is
/// off costs a connect timeout, and the coordinator names it for a week.
const MEETING_HOSTS: Duration = Duration::from_secs(45);

/// A host that holds some of the account proves it this often, copies missing
/// or not: its word alone is no proof, and [`itsanas_store::holders::LIVE_FOR`]
/// lets a proof lapse.
const PROVED_EVERY: Duration = Duration::from_secs(24 * 3600);

/// What this machine remembers of the hosts its rounds met, while it runs.
#[derive(Debug, Default)]
pub(crate) struct HostsMet {
    /// Those that were off, or took nothing, and wait ([`Contact::host_missed`]).
    missed: Contact,
    proved: BTreeMap<DeviceId, Instant>,
}

/// Go on from `totals`, the round against the account's own machines, to
/// `hosts`, until the account has its copies: beside one computer a phone had
/// one copy of its photos for ever, and alone it had none. With nothing
/// missing, only a host whose proof is a day old is met, or one when no other
/// machine answered. `limits` is what the round has left. How many hold some
/// of the account now.
pub(crate) fn meet_hosts(
    node: &Node,
    hosts: &[(String, Option<DeviceId>)],
    limits: Limits,
    totals: &mut RoundTotals,
) -> usize {
    let began = Instant::now();
    let until = limits.meeting.unwrap_or(MEETING_HOSTS).min(MEETING_HOSTS);
    let now = itsanas_discover::now_unix;
    let mut heard = totals.reached > 0;
    let mut keeping = 0;
    for host in hosts {
        let Some(device) = host.1 else { continue };
        let holds = || {
            node.store
                .held_by_each(now())
                .is_ok_and(|held| held.iter().any(|held| held.device == device))
        };
        let coverage = node.store.coverage(now());
        let short = !coverage.is_ok_and(|coverage| crate::account_is_safe(&coverage));
        if !short && heard && !(holds() && crate::daemon::hosts_met(node).owes_proof(device)) {
            continue;
        }
        let sending = limits
            .sending
            .map(|limit| limit.saturating_sub(began.elapsed()));
        if began.elapsed() >= until || sending.is_some_and(|left| left < WORTH_DIALLING) {
            totals.cut |= short;
            break;
        }
        let left = Limits {
            meeting: None,
            sending,
        };
        let everything = itsanas_net::session::Scope::Everything;
        let one = run_round_within(node, std::slice::from_ref(host), everything, left);
        heard |= one.reached > 0;
        let holds = one.reached > 0 && holds();
        if holds {
            keeping += 1;
            prove(node, host, device);
        }
        crate::daemon::hosts_met(node).answered((device, &host.0), holds || one.earned > 0);
        if one.reached == 0 {
            crate::daemon::ask_where_they_are(node);
        }
        totals.adopted += one.adopted;
        totals.sent = totals.sent.saturating_add(one.sent);
        totals.released += one.released;
        totals.freed = totals.freed.saturating_add(one.freed);
        totals.cut |= one.cut;
        totals.rate = totals.rate.or(one.rate);
    }
    keeping
}

/// Have a host prove what it holds, as a computer does at each round: one that
/// took a file and threw it away counted as a copy for two weeks.
fn prove(node: &Node, host: &(String, Option<DeviceId>), device: DeviceId) {
    if let Ok(mut client) = connect(node, &host.0, host.1) {
        let _ = node.introduce(&mut client, itsanas_discover::now_unix());
        crate::daemon::hold_to_account(node, &host.0, &mut client);
        crate::daemon::hosts_met(node)
            .proved
            .insert(device, Instant::now());
    }
}

impl HostsMet {
    /// Those of `hosts` whose wait is over: the first few, off, took the time
    /// of a round every time, before one that answers.
    fn due(&self, hosts: Vec<(DeviceId, String)>) -> Vec<(DeviceId, String)> {
        self.missed.introduced_due(hosts, Instant::now())
    }

    fn answered(&mut self, (device, address): (DeviceId, &str), useful: bool) {
        if useful {
            self.missed
                .round_reached(&BTreeSet::from([device]), Instant::now());
        } else {
            self.missed.host_missed(device, address, Instant::now());
        }
    }

    fn owes_proof(&self, device: DeviceId) -> bool {
        self.proved
            .get(&device)
            .is_none_or(|at| at.elapsed() >= PROVED_EVERY)
    }
}

/// Bytes a second each of `machines` was sent; `None` for too little to tell,
/// since a round with nothing to send is all questions.
fn rate(sent: u64, machines: usize, took: Duration) -> Option<u64> {
    const ENOUGH: u64 = 1 << 20;
    let each = sent / u64::try_from(machines.max(1)).unwrap_or(1);
    let millis = u64::try_from(took.as_millis()).unwrap_or(u64::MAX).max(1);
    (each >= ENOUGH).then(|| each.saturating_mul(1000) / millis)
}

/// What [`send_the_rest`] did.
#[derive(Debug, Default)]
struct Rest {
    sent: u64,
    took: BTreeSet<DeviceId>,
    /// Some machine still has files to be sent.
    more: bool,
}

/// Send the backlog to the machines of `owed` until `until`, [`AT_ONCE`] of
/// them at a time, each over sessions of its own. A machine that fails waits
/// for the next round.
fn send_the_rest(node: &Node, owed: &[(String, DeviceId)], until: Instant) -> Rest {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let rest = std::sync::Mutex::new(Rest::default());
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(owed.len()) {
            scope.spawn(|| {
                loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((target, device)) = owed.get(at) else {
                        return;
                    };
                    let (sent, more) = send_to(node, target, *device, until);
                    let mut rest = rest
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    rest.sent = rest.sent.saturating_add(sent);
                    rest.more |= more;
                    if sent > 0 {
                        rest.took.insert(*device);
                    }
                }
            });
        }
    });
    rest.into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Send one machine what it lacks until `until`, over as many sessions as
/// that takes; the bytes it took, and whether it still lacks some.
fn send_to(node: &Node, target: &str, device: DeviceId, until: Instant) -> (u64, bool) {
    let mut sent = 0_u64;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left < WORTH_DIALLING {
            return (sent, true);
        }
        let Ok(mut client) = connect(node, target, Some(device)) else {
            return (sent, true);
        };
        client.send_for(left.min(itsanas_net::SENDING_BUDGET));
        let _ = node.introduce(&mut client, itsanas_discover::now_unix());
        let all = itsanas_net::session::Scope::Everything;
        match itsanas_net::session::push_scoped(&node.store, &mut client, all) {
            Ok(report) => {
                sent = sent.saturating_add(report.bytes_sent);
                let made_room =
                    rented::go_on(node, target, &mut client, &report, &|| false) == After::MadeRoom;
                if !made_room && (!report.more || report.chunks_accepted == 0) {
                    return (sent, report.more);
                }
            }
            Err(_) => return (sent, true),
        }
    }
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
                    run_round_within(&phone, &twice, all, Limits::all(Duration::ZERO));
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

    /// A backlog goes to two machines in the same round, and nothing more is
    /// left when it fits. Sabotage: send the rest to one machine only.
    #[test]
    fn red_team_a_backlog_reaches_both_machines_in_one_round() {
        crate::testing::with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let home = |name: &str| dir.path().join(name);
            let (pi, phrase) = crate::testing::phone(&home("pi"), coordinator, "camille", None);
            let other =
                |name| crate::testing::phone(&home(name), coordinator, "camille", Some(&phrase)).0;
            let (nas, phone) = (other("nas"), other("phone"));
            let film = crate::testing::noise(3 * 1024 * 1024);
            phone.store.write_file("film.mp4", &film).expect("write");
            phone.store.flush_segment().expect("flush");
            let owed =
                |at: std::net::SocketAddr, node: &Node| (at.to_string(), node.store.device_id());
            let (rest, late) = crate::testing::serving(&pi, |pi_at| {
                crate::testing::serving(&nas, |nas_at| {
                    let owed = [owed(pi_at, &pi), owed(nas_at, &nas)];
                    let late = send_the_rest(&phone, &owed, Instant::now());
                    let soon = Instant::now() + Duration::from_secs(60);
                    (send_the_rest(&phone, &owed, soon), late)
                })
            });
            assert!(late.more && late.sent == 0, "a round out of time dialled");
            assert_eq!(rest.took.len(), 2, "one machine was left out: {rest:?}");
            assert!(
                !rest.more,
                "all of it went, and the round says some is left"
            );
            let chunks = phone
                .store
                .stat("film.mp4")
                .expect("read")
                .expect("there")
                .chunks;
            for node in [&pi, &nas] {
                let has = |chunk| node.vault.has_chunk(phone.store.owner(), chunk);
                assert!(chunks.iter().all(|chunk| has(chunk).expect("read")));
            }
        });
    }

    /// A phone beside one computer had one copy of its photos for ever, and
    /// could free none: only computers met the hosts the coordinator names.
    /// Sabotage: meet no host, or go on once the copies are there.
    #[test]
    fn red_team_a_phone_beside_one_computer_gets_its_second_copy_from_a_host() {
        use crate::testing::{hosting, member, with_directory};
        with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let home = |name: &str| dir.path().join(name);
            let door = || itsanas_net::PeerServer::bind("127.0.0.1:0").expect("bind");
            let (first, second) = (door(), door());
            let (alice, _) = member(&home("alice"), coordinator, "alice", None, Some(&first));
            let (carol, _) = member(&home("carol"), coordinator, "carol", None, Some(&second));
            let (mut phone, words) = member(&home("phone"), coordinator, "bob", None, None);
            let (desk, _) = member(&home("desk"), coordinator, "bob", Some(&words), None);
            phone.config.pledge_bytes = 1 << 30;
            phone.save_config().expect("save");
            let now = itsanas_discover::now_unix();
            itsanas_node::coordinator::register_with(&phone, None, now).expect("pledge");
            let photo = crate::testing::noise(300_000);
            phone.store.write_file("photo.jpg", &photo).expect("write");
            phone.store.flush_segment().expect("flush");
            let copies = || {
                let coverage = phone.store.coverage(now).expect("coverage");
                (1..=4).take_while(|copies| coverage.meets(*copies)).count()
            };
            let at = |door: &itsanas_net::PeerServer, node: &Node| {
                let at = door.local_addr().expect("address").to_string();
                (at, Some(node.store.device_id()))
            };
            let hosts = [at(&first, &alice), at(&second, &carol)];

            let everything = itsanas_net::session::Scope::Everything;
            let (mut totals, one) = crate::testing::serving(&desk, |own| {
                let own = [(own.to_string(), Some(desk.store.device_id()))];
                (run_round(&phone, &own, everything), copies())
            });
            assert_eq!(one, 1, "the computer took no copy");
            // The computer took all the time there was: nobody else is begun.
            let spent = Limits::all(Duration::from_secs(60)).after(Duration::from_secs(61));
            let (meeting, sending) = (spent.meeting, spent.sending);
            for (meeting, sending) in [(meeting, None), (None, sending)] {
                totals.cut = false;
                let spent = Limits { meeting, sending };
                assert_eq!(meet_hosts(&phone, &hosts, spent, &mut totals), 0);
                assert!(totals.cut && copies() == 1, "{spent:?}: {totals:?}");
            }
            let kept = hosting(&first, &alice, |_| {
                hosting(&second, &carol, |_| {
                    meet_hosts(&phone, &hosts, Limits::default(), &mut totals)
                })
            });
            assert_eq!((copies(), kept), (2, 1), "{totals:?}");
            let record = phone.store.reliability(&alice.store.device_id());
            assert!(
                record.expect("record").vouches(),
                "a host counted as a copy and never proved it"
            );
            let held = |host: &Node| {
                host.vault
                    .held_bytes_for(phone.store.owner())
                    .expect("held")
            };
            assert!(held(&alice) >= 300_000, "the host named took nothing");
            assert_eq!(held(&carol), 0, "a third copy nobody asked for");
            assert_eq!(totals.reached, 1, "a stranger is not one of the machines");
        });
    }

    /// THE ACCIDENT: the coordinator names a host for a week after it went
    /// off, in the same order. The first few took the time of every round,
    /// and one that answers, further down, was never met.
    /// Sabotage: note no miss.
    #[test]
    fn red_team_a_host_that_is_off_waits_and_leaves_its_turn() {
        crate::testing::with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (phone, _) =
                crate::testing::member(&dir.path().join("phone"), coordinator, "bob", None, None);
            let photo = crate::testing::noise(300_000);
            phone.store.write_file("photo.jpg", &photo).expect("write");
            phone.store.flush_segment().expect("flush");
            let (off, other) = (DeviceId::from_bytes([7; 32]), DeviceId::from_bytes([8; 32]));
            let gone = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            let at = gone.local_addr().expect("address").to_string();
            drop(gone);
            let mut totals = RoundTotals::default();
            let host = [(at.clone(), Some(off))];
            meet_hosts(&phone, &host, Limits::default(), &mut totals);
            let named = vec![(off, at.clone()), (other, at.clone())];
            assert_eq!(
                crate::daemon::hosts_met(&phone).due(named),
                [(other, at)],
                "a host that is off is dialled again at once"
            );
        });
    }

    /// Sabotage: divide nothing by the number of machines, or time a round
    /// that sent next to nothing.
    #[test]
    fn a_rate_is_what_one_machine_was_sent_and_only_from_a_real_sending() {
        let ten = Duration::from_secs(10);
        assert_eq!(rate(80 << 20, 2, ten), Some(4 << 20));
        assert_eq!(rate(80 << 20, 1, ten), Some(8 << 20));
        assert_eq!(rate(200_000, 1, ten), None);
        assert_eq!(rate(0, 0, Duration::ZERO), None);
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
