//! A machine and several coordinators: it goes on with another when the one it
//! was given stops, and it holds its copies to the countries its account chose
//! by what hosts signed there.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{Scope, ScopedJoinHandle};

use itsanas_coord::Directory;
use itsanas_coord::directory::Founding;
use itsanas_coord::protocol::Request;
use itsanas_coord::server::CoordServer;
use itsanas_crypto::{DeviceKeys, SecretBytes};
use itsanas_ledger::{Seat, Seats, Terms, Trust, book::EURO};
use itsanas_node::contact::Due;
use itsanas_node::{coordinator, node::Node};
use itsanas_placement::country::parse_list;
use itsanas_store::countries::Fence;

const PASSPHRASE: &str = "a passphrase for a test and nowhere else";

/// One of the two coordinators, stopped on its own or when the test ends.
struct Seated {
    keys: DeviceKeys,
    address: SocketAddr,
    stop: AtomicBool,
}

impl Seated {
    fn new(seed: u8) -> Self {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        Self {
            address: probe.local_addr().expect("address"),
            keys: DeviceKeys::from_seed(&SecretBytes::new([seed; 32])),
            stop: AtomicBool::new(false),
        }
    }

    fn seat(&self) -> Seat {
        Seat {
            device: self.keys.device_id(),
            address: self.address.to_string(),
        }
    }

    /// Answer until stopped; then nothing listens there any more.
    fn serve<'s>(
        &'s self,
        scope: &'s Scope<'s, '_>,
        directory: &'s Directory,
    ) -> ScopedJoinHandle<'s, ()> {
        self.stop.store(false, Ordering::Relaxed);
        let server = CoordServer::bind(self.address).expect("bind");
        scope.spawn(move || {
            let _ = server.serve_until(directory, &self.keys, &self.stop, |_| {});
        })
    }
}

/// Stops them even when the test fails: the harness would wait for ever.
struct StopAll<'a>(&'a [Seated]);

impl Drop for StopAll<'_> {
    fn drop(&mut self) {
        for seat in self.0 {
            seat.stop.store(true, Ordering::Relaxed);
        }
    }
}

/// What `enrol` makes while the first coordinator is alone, handed to `body`
/// once there are two, with a way to stop the first. Both answer from one
/// directory: that two directories say the same is proved in `itsanas-coord`.
fn with_two<T>(enrol: impl FnOnce(&Seated) -> T, body: impl FnOnce(&T, &dyn Fn())) {
    let dir = tempfile::tempdir().expect("temp dir");
    let directory = Directory::open(dir.path().join("directory.redb")).expect("directory");
    let seats = [Seated::new(0xC0), Seated::new(0xC1)];
    let enrolled = std::thread::scope(|scope| {
        let _stop = StopAll(&seats);
        let _ = seats[0].serve(scope, &directory);
        enrol(&seats[0])
    });
    let me = seats[0].keys.device_id();
    let founding = Founding {
        seats: Seats::new(seats.iter().map(Seated::seat).collect(), Trust::OneOperator)
            .expect("seats"),
        terms: Terms {
            cashier: me,
            commission_per_mille: 100,
            least_payout: 25 * EURO,
            rehearsal: true,
        },
        at_unix: itsanas_store::now_unix(),
        salt: [7; 16],
    };
    directory.found(founding, false, me).expect("found");
    std::thread::scope(|scope| {
        let _stop = StopAll(&seats);
        let first = Cell::new(Some(seats[0].serve(scope, &directory)));
        let _ = seats[1].serve(scope, &directory);
        body(&enrolled, &|| {
            seats[0].stop.store(true, Ordering::Relaxed);
            if let Some(first) = first.take() {
                first.join().expect("the first coordinator stops");
            }
        });
    });
}

fn machine(home: &std::path::Path, name: &str, seat: &Seated) -> Node {
    let (mut node, _) = Node::create(home, PASSPHRASE, name).expect("create");
    node.config.coordinator = Some(seat.address.to_string());
    node.config.coordinator_device = Some(seat.keys.device_id().to_hex());
    node.save_config().expect("save config");
    coordinator::register_with(&node, None, itsanas_store::now_unix()).expect("enrolled");
    node
}

fn publish(node: &Node) -> itsanas_node::Result<coordinator::Contacted> {
    let due = Due {
        publish: true,
        read: true,
        accept_unsigned: false,
    };
    let listen = node.config.listen.clone();
    coordinator::contact(node, &listen, itsanas_store::now_unix(), &due)
}

/// Sabotages: do not learn who else answers; stop at the first that is silent.
#[test]
fn red_team_a_machine_goes_on_with_another_coordinator_when_its_own_stops() {
    let dir = tempfile::tempdir().expect("temp dir");
    let machines =
        |seat: &Seated| ["alice", "bob"].map(|name| machine(&dir.path().join(name), name, seat));
    with_two(machines, |[nas, late], stop_the_first| {
        publish(nas).expect("published while the first answers");

        stop_the_first();
        // Which one a machine asks first goes by its key: of sixteen, some
        // begin with the one that stopped.
        for seed in 1..17 {
            let keys = DeviceKeys::from_seed(&SecretBytes::new([seed; 32]));
            coordinator::dial_as(&nas.config, &keys).expect("the second answers");
        }
        let said = publish(nas).expect("published to the second");
        assert!(said.published.is_some() && said.read_failed.is_none());
        let mut client = coordinator::dial(nas).expect("dial");
        client.ask(&Request::Seats).expect("asked");
        assert!(
            publish(late).is_err(),
            "one that never heard of the second went to it"
        );
    });
}

/// Sabotages: let a host in before it said where it is; believe a coordinator
/// that does not answer.
#[test]
fn red_team_copies_are_held_to_the_countries_that_hosts_signed_for() {
    let dir = tempfile::tempdir().expect("temp dir");
    let machines = |seat: &Seated| {
        let hosts = [
            ("porto", Some("PT")),
            ("paris", Some("FR")),
            ("nowhere", None),
        ];
        let hosts = hosts.map(|(name, country)| {
            let mut node = machine(&dir.path().join(name), name, seat);
            node.config.pledge_bytes = 4_000_000_000;
            node.config.country = country.map(|code| code.parse().expect("a country"));
            let mut client = coordinator::dial(&node).expect("dial");
            let now = itsanas_store::now_unix();
            coordinator::say_country(&mut client, &node.config, &node.device, now).expect("said");
            node
        });
        (hosts, machine(&dir.path().join("me"), "alice", seat))
    };
    with_two(machines, |(hosts, me), stop_the_first| {
        let now = itsanas_store::now_unix();
        for host in hosts {
            me.store
                .note_seen_at(&host.device.device_id(), now)
                .expect("seen");
        }
        let let_in = || {
            let fence = Fence::read(me.store.root());
            hosts
                .each_ref()
                .map(|host| fence.admits(&host.device.device_id()))
        };
        let only = |list: &str| -> Option<BTreeSet<_>> { Some(parse_list(list).expect("a list")) };

        coordinator::hold_to_countries(me, only("PT"), now).expect("held");
        assert_eq!(let_in(), [true, false, false]);
        coordinator::hold_to_countries(me, None, now).expect("anywhere");
        assert_eq!(let_in(), [true; 3]);

        stop_the_first();
        let silent = coordinator::hold_to_countries(me, only("PT, FR"), now);
        assert!(silent.is_err(), "nobody answered");
        assert_eq!(let_in(), [false; 3], "let in without being asked about");
    });
}
