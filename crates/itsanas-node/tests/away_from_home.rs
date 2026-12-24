//! What a member away from their own network is told, and in what order.
//!
//! A real coordinator on a real socket, three real nodes of one account. The
//! only thing simulated is which machine each node runs on, which is exactly
//! the thing this is about: the addresses in play are the ones a laptop at a
//! friend's house is handed, and the question is whether any of them can be
//! dialled from where it now stands.
//!
//! The unit tests in `coordinator/lookup.rs` prove the ordering function orders. This
//! proves the lookup *applies* it — deleting the call leaves every one of those
//! green, which is the shape of a defence that is tested and not wired.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};

use itsanas_coord::Directory;
use itsanas_coord::server::CoordServer;
use itsanas_crypto::{DeviceKeys, SecretBytes};
use itsanas_node::{contact::Due, coordinator, node::Node};

const PASSPHRASE: &str = "a passphrase for a test and nowhere else";
const NOW: u64 = 1_700_000_000;

/// Stops the server even when the body panics: otherwise a failed assertion
/// leaves the accept loop running and the harness reports a hang.
struct StopOnDrop<'a>(&'a AtomicBool, SocketAddr);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.1);
    }
}

fn with_coordinator<T>(body: impl FnOnce(SocketAddr) -> T) -> T {
    with_directory(|address, _| body(address))
}

/// The same, with the coordinator's directory in hand, so a test can make it
/// lie.
fn with_directory<T>(body: impl FnOnce(SocketAddr, &Directory) -> T) -> T {
    let dir = tempfile::tempdir().expect("temp dir");
    let directory = Directory::open(dir.path().join("directory.redb")).expect("directory");
    let server = CoordServer::bind("127.0.0.1:0").expect("bind");
    let address = server.local_addr().expect("address");
    let shutdown = AtomicBool::new(false);
    let coordinator_device = DeviceKeys::from_seed(&SecretBytes::new([0xC0; 32]));

    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(&directory, &coordinator_device, &shutdown, |_| {});
        });
        let _stop = StopOnDrop(&shutdown, address);
        body(address, &directory)
    })
}

/// A node of `phrase`'s account, registered with `coordinator`, publishing
/// `announce` if it has one.
fn member(
    home: &std::path::Path,
    coordinator_address: SocketAddr,
    announce: Option<&str>,
    phrase: Option<&str>,
) -> (Node, Option<String>) {
    let (mut node, phrase_out) = match phrase {
        None => {
            let (node, phrase) = Node::create(home, PASSPHRASE, "nicolas").expect("create");
            (node, Some(phrase.0.to_string()))
        }
        Some(phrase) => (
            Node::restore(home, PASSPHRASE, "nicolas", phrase).expect("restore"),
            None,
        ),
    };

    node.config.coordinator = Some(coordinator_address.to_string());
    node.config.announce = announce.map(str::to_owned);
    node.save_config().expect("save config");

    coordinator::register_with(&node, None, NOW).expect("register");
    (node, phrase_out)
}

/// THE SCENARIO: the laptop is at a friend's house. The coordinator hands it
/// the account's other machines. One of them published a name that resolves
/// from anywhere; the other published the address it has on the LAN at home,
/// which from here is either nothing or a stranger's machine at the same
/// number. Dialling in the order the coordinator happened to return spends the
/// round on the addresses that cannot answer.
#[test]
fn a_member_elsewhere_is_given_the_address_that_can_answer_first() {
    with_coordinator(|address| {
        let homes = tempfile::tempdir().expect("temp dir");

        // The machine at home with a port forwarded to it: a name, and the
        // outside port of the forward, which is not its listening port.
        let (forwarded, phrase) = member(
            &homes.path().join("pi"),
            address,
            Some("nas.example.org:9801"),
            None,
        );
        let phrase = phrase.expect("the first node returns the account phrase");

        // A second machine at home with no forward: it publishes where it is,
        // which is only meaningful on the LAN it is on. Named, because left
        // to find it, a test machine with a global IPv6 address publishes
        // that instead.
        let (at_home, _) = member(
            &homes.path().join("vm"),
            address,
            Some("192.168.1.20:9797"),
            Some(&phrase),
        );

        // The laptop, elsewhere. It asks for its own account's machines.
        let (laptop, _) = member(&homes.path().join("laptop"), address, None, Some(&phrase));

        for node in [&forwarded, &at_home, &laptop] {
            let listen = node.config.listen.clone();
            coordinator::announce(node, &listen, NOW).expect("announce");
        }

        let found = coordinator::peers(&laptop, laptop.store.owner()).expect("peers");
        let addresses: Vec<&str> = found.iter().map(|(_, a)| a.as_str()).collect();

        assert_eq!(
            addresses.len(),
            2,
            "the account has three machines and a node does not dial itself; \
             got {addresses:?}"
        );
        assert_eq!(
            addresses[0], "nas.example.org:9801",
            "the machine reachable from another network must be offered first, \
             and with the port of its forward rather than the port it listens \
             on; got {addresses:?}"
        );
        assert!(
            coordinator::is_private_address(addresses[1]),
            "the second address is the one only its own LAN can dial; \
             got {addresses:?}"
        );
    });
}

/// The laptop writes wherever it is, and what it may write is set by what the
/// whole account lends -- here, the Pi at home. The coordinator is how the
/// laptop learns that figure, so the lookup has to sum the *other* machines:
/// counting itself twice would let it write more than the account earns, and
/// leaving the Pi out would hold it to the joining allowance.
#[test]
fn red_team_the_account_s_pledge_is_the_other_machines_as_the_coordinator_lists_them() {
    const GB: u64 = 1_000_000_000;

    with_coordinator(|address| {
        let dir = tempfile::tempdir().expect("temp dir");

        let (mut laptop, phrase) = member(&dir.path().join("laptop"), address, None, None);
        laptop.config.pledge_bytes = 50 * GB;
        laptop.save_config().expect("save config");
        coordinator::register_with(&laptop, None, NOW + 1).expect("claim the laptop's pledge");

        let (mut pi, _) = member(&dir.path().join("pi"), address, None, phrase.as_deref());
        pi.config.pledge_bytes = 700 * GB;
        pi.save_config().expect("save config");
        coordinator::register_with(&pi, None, NOW + 1).expect("claim the Pi's pledge");

        // A later claim replaces an earlier one, hence `NOW + 1` above.
        let others = coordinator::refresh_others_pledged(&laptop)
            .expect("the coordinator answers")
            .expect("this coordinator lists devices");
        assert_eq!(
            others,
            700 * GB,
            "the laptop must learn the Pi's pledge and not count its own a second time"
        );
        assert_eq!(
            Node::account_pledge(&laptop.home, &laptop.config),
            750 * GB,
            "the account lends what both machines lend"
        );
    });
}

/// THE SCENARIO: a machine enrols offering nothing, and its owner gives it
/// room afterwards, or takes the room back. The coordinator learnt a pledge at
/// enrolment only: the hosts of the live network were listed at zero, and a
/// phone alone was introduced to none of them. Sabotage: drop
/// `restate_pledge` from `contact`; from `other_pledges`.
#[test]
fn red_team_room_given_or_taken_back_after_enrolling_reaches_the_coordinator() {
    with_coordinator(|address| {
        let dir = tempfile::tempdir().expect("temp dir");
        let at = Some("nas.example.org:9801");
        let (mut nas, _) = member(&dir.path().join("nas"), address, at, None);
        let (mut phone, _) =
            Node::create(&dir.path().join("phone"), PASSPHRASE, "visitor").expect("create");
        phone.config.coordinator = Some(address.to_string());
        coordinator::register_with(&phone, None, NOW).expect("register");
        let named = || {
            coordinator::hosts(&phone)
                .expect("the coordinator answers")
                .len()
        };

        nas.config.pledge_bytes = 0;
        coordinator::register_with(&nas, None, NOW + 1).expect("register");
        coordinator::announce(&nas, "0.0.0.0:9797", NOW + 1).expect("announce");
        assert_eq!(named(), 0, "a machine offering nothing is no host");

        nas.config.pledge_bytes = 10 << 30;
        let due = Due {
            publish: true,
            read: false,
            accept_unsigned: false,
        };
        coordinator::contact(&nas, "0.0.0.0:9797", NOW + 2, &due).expect("contact");
        assert_eq!(named(), 1, "room given after enrolling was told to nobody");

        nas.config.pledge_bytes = 0;
        coordinator::refresh_others_pledged(&nas).expect("the coordinator answers");
        assert_eq!(named(), 0, "room taken back is still offered to strangers");
    });
}

/// One connection publishes and reads, and the probe that decides whether a
/// round needs that connection names the address the connection publishes.
/// If the two disagreed on an ordinary network, `Contact` would see a machine
/// that never moved as one that moves every round, and publish every round --
/// the 288 a day this step removes, put back by a socket.
#[test]
fn a_contact_publishes_and_reads_on_one_connection_and_the_probe_agrees() {
    with_coordinator(|address| {
        let dir = tempfile::tempdir().expect("temp dir");
        let (pi, phrase) = member(&dir.path().join("pi"), address, None, None);
        coordinator::announce(&pi, "127.0.0.1:9701", NOW).expect("the Pi announces");
        let (laptop, _) = member(&dir.path().join("laptop"), address, None, phrase.as_deref());

        let listen = "0.0.0.0:9797";
        let probe = coordinator::address_now(&laptop.config, listen);
        // Loopback, or this machine's global IPv6 address where it has one
        // (`prefer_global_ipv6`): a runner has none, a machine at home does.
        // Global, not any IPv6: `[::]`, a link-local or a unique-local
        // address is one no other house can dial (red team on #346).
        let probed: std::net::SocketAddr = probe
            .as_deref()
            .and_then(|probe| probe.parse().ok())
            .expect("the probe names an address");
        let global_v6 = |ip: std::net::IpAddr| match ip {
            std::net::IpAddr::V6(v6) => {
                let [first, second, ..] = v6.segments();
                first & 0xe000 == 0x2000 && !(first == 0x2001 && second == 0x0db8)
            }
            std::net::IpAddr::V4(_) => false,
        };
        assert!(
            probed.port() == 9797 && (probed.ip().is_loopback() || global_v6(probed.ip())),
            "the probe named {probed}, which no member can dial this machine at"
        );

        let contacted = coordinator::contact(
            &laptop,
            listen,
            NOW + 1,
            &Due {
                publish: true,
                read: true,
                accept_unsigned: false,
            },
        )
        .expect("the coordinator answers");
        assert_eq!(
            contacted.published, probe,
            "the probe and the connection disagree about where this machine is"
        );
        assert_eq!(
            contacted.found,
            Some(vec![(pi.store.device_id(), "127.0.0.1:9701".to_owned())]),
            "the read on the publication's connection did not list the Pi"
        );
        assert!(contacted.pledges_not_kept.is_none());

        let mut announced = laptop.config.clone();
        announced.announce = Some("nas.example.org:9801".to_owned());
        assert_eq!(
            coordinator::address_now(&announced, listen).as_deref(),
            Some("nas.example.org:9801"),
            "an announced address is what is published, so it is what is compared"
        );
    });
}

/// A coordinator relays presences; it does not make them. This one hands out
/// an address for the VM that the VM never signed -- a coordinator that lies,
/// or a database somebody edited. Believed, it sends every machine of the
/// account to a place of the coordinator's choosing: pinning refuses the
/// connection there, but only after a connect timeout, every round, and the VM
/// is never reached at all. The laptop must drop it, keep the Pi's genuine
/// presence -- which proves the read happened rather than failed -- and say it
/// was lied to.
#[test]
fn red_team_a_coordinator_cannot_pass_off_an_address_its_machine_never_signed() {
    with_directory(|address, directory| {
        let dir = tempfile::tempdir().expect("temp dir");
        let (pi, phrase) = member(&dir.path().join("pi"), address, None, None);
        coordinator::announce(&pi, "127.0.0.1:9701", NOW).expect("the Pi announces");

        let (vm, _) = member(&dir.path().join("vm"), address, None, phrase.as_deref());
        coordinator::announce(&vm, "127.0.0.1:9702", NOW).expect("the VM announces");
        let mut forged = directory
            .presence_of(vm.store.device_id())
            .expect("the directory reads")
            .expect("the VM's presence is held");
        forged.presence.address = "203.0.113.66:9797".to_owned();
        // Planted at the server's own time, as `announce` records it: at `NOW`
        // it would have expired years ago and been left out of the list for
        // that reason, and the test would pass without checking a signature.
        directory
            .plant_presence(&forged, itsanas_discover::now_unix())
            .expect("the coordinator lies");

        let (laptop, _) = member(&dir.path().join("laptop"), address, None, phrase.as_deref());
        let contacted = coordinator::contact(
            &laptop,
            "127.0.0.1:9703",
            NOW + 1,
            &Due {
                publish: false,
                read: true,
                accept_unsigned: false,
            },
        )
        .expect("the coordinator answers");

        assert!(contacted.signed, "a signed list was reported as unsigned");
        let found = contacted.found.expect("the read went through");
        assert!(
            found.iter().all(|(_, a)| a != "203.0.113.66:9797"),
            "the laptop was handed an address the VM never signed: {found:?}"
        );
        assert_eq!(
            found,
            vec![(pi.store.device_id(), "127.0.0.1:9701".to_owned())],
            "the Pi's genuine presence must survive the check"
        );
        assert_eq!(
            contacted
                .claimed
                .iter()
                .map(|row| row.presence.presence.device)
                .collect::<Vec<_>>(),
            vec![pi.store.device_id()],
            "the Pi's presence came back without the account's claim on it"
        );
        assert_eq!(
            contacted.forged, 1,
            "the lie was dropped without a word, so nobody learns the coordinator lies"
        );
    });
}

/// The other way to pass off an address: hang up on `SignedPeers`, as a
/// coordinator older than it does, and let the client fall back to `Peers`,
/// whose addresses nobody signed. A node with no history with this coordinator
/// must still read it -- the VM is upgraded after the machines, not before --
/// and must be told the list is unsigned, so the daemon says so. A node that
/// has seen it sign must not be talked down: the hang-up is a failed read.
#[test]
fn red_team_a_coordinator_that_pretends_to_be_old_cannot_talk_a_node_down_to_an_unsigned_list() {
    with_directory(|address, directory| {
        let dir = tempfile::tempdir().expect("temp dir");
        let (pi, phrase) = member(&dir.path().join("pi"), address, None, None);
        coordinator::announce(&pi, "127.0.0.1:9701", NOW).expect("the Pi announces");
        let (laptop, _) = member(&dir.path().join("laptop"), address, None, phrase.as_deref());
        directory.play_old(true);

        let read = |accept_unsigned| {
            coordinator::contact(
                &laptop,
                "127.0.0.1:9703",
                NOW + 1,
                &Due {
                    publish: false,
                    read: true,
                    accept_unsigned,
                },
            )
        };

        let first = read(true).expect("an older coordinator is still read");
        assert_eq!(
            first.found,
            Some(vec![(pi.store.device_id(), "127.0.0.1:9701".to_owned())]),
            "a coordinator older than signed lists must still be readable"
        );
        assert!(
            !first.signed,
            "an unsigned list was reported as signed, so nobody is told"
        );
        assert!(
            first.claimed.is_empty(),
            "a list read without claims came back with something to relay"
        );

        let after = read(false);
        assert!(
            after.is_err(),
            "a node that saw this coordinator sign was talked down to its unsigned list: {after:?}"
        );
    });
}
