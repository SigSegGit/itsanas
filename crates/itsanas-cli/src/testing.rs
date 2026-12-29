//! Stand-ins for the network the shells' tests need: a real coordinator, in
//! process, and a machine of the account that serves. Compiled for this crate's
//! own tests and, behind the `testing` feature, for a shell crate's.

#![allow(clippy::missing_panics_doc)]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use itsanas_coord::Directory;
use itsanas_coord::directory::{Admission, Founding};
use itsanas_coord::server::CoordServer;
use itsanas_crypto::{DeviceId, DeviceKeys, SecretBytes};
use itsanas_ledger::{Seat, Seats, Terms, Trust};
use itsanas_net::{PeerServer, PeerService, Pledge};
use itsanas_node::Node;
use itsanas_node::owners::ClaimBook;

pub const PASSPHRASE: &str = "a passphrase for a test and nowhere else";
pub const NOW: u64 = 1_700_000_000;

/// Stops the server even when the body panics, so a failed assertion is
/// reported as one and not as a hang.
struct StopOnDrop<'a>(&'a AtomicBool, SocketAddr);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.1);
    }
}

pub fn with_directory<T>(body: impl FnOnce(SocketAddr, &Directory) -> T) -> T {
    admitting(Admission::Open, body)
}

/// The keys of the coordinator these tests run, for a node that pins it.
#[must_use]
pub fn coordinator_keys() -> DeviceKeys {
    DeviceKeys::from_seed(&SecretBytes::new([0xC0; 32]))
}

/// [`with_directory`], under a stated admission policy.
pub fn admitting<T>(admission: Admission, body: impl FnOnce(SocketAddr, &Directory) -> T) -> T {
    let dir = tempfile::tempdir().expect("temp dir");
    let directory = Directory::open(dir.path().join("directory.redb")).expect("directory");
    let server = CoordServer::bind("127.0.0.1:0").expect("bind");
    answering(&server, &directory, admission, body)
}

/// [`with_directory`], by a coordinator that mails: what it sends comes here.
pub fn with_mail<T>(
    body: impl FnOnce(SocketAddr, &std::sync::mpsc::Receiver<itsanas_coord::mail::Mail>) -> T,
) -> T {
    let dir = tempfile::tempdir().expect("temp dir");
    let directory = Directory::open(dir.path().join("directory.redb")).expect("directory");
    let (outbox, mails) = itsanas_coord::mail::Outbox::new();
    let server = CoordServer::bind("127.0.0.1:0").expect("bind");
    let server = server.with_outbox(outbox.with_spacing(0));
    answering(&server, &directory, Admission::Open, |at, _| {
        body(at, &mails)
    })
}

/// [`with_directory`], by a coordinator that keeps a ledger of rented room, a
/// rehearsal, and takes its payments. Room is rented in one place there.
pub fn with_ledger<T>(body: impl FnOnce(SocketAddr, &Directory) -> T) -> T {
    with_ledger_of(1, body)
}

/// [`with_ledger`], where room is rented in `copies` places at least.
pub fn with_ledger_of<T>(copies: u8, body: impl FnOnce(SocketAddr, &Directory) -> T) -> T {
    let dir = tempfile::tempdir().expect("temp dir");
    let directory = Directory::open(dir.path().join("directory.redb")).expect("directory");
    let server = CoordServer::bind("127.0.0.1:0").expect("bind");
    let me = coordinator_keys().device_id();
    let seat = Seat {
        device: me,
        address: server.local_addr().expect("address").to_string(),
    };
    let founding = Founding {
        seats: Seats::new(vec![seat], Trust::OneOperator).expect("seats"),
        terms: Terms {
            copies,
            unbacked: u64::MAX,
            ..Terms::rehearsed(me)
        },
        at_unix: itsanas_discover::now_unix(),
        salt: [7; 16],
    };
    directory.found(founding, false, me).expect("found");
    answering(&server, &directory, Admission::Open, body)
}

fn answering<T>(
    server: &CoordServer,
    directory: &Directory,
    admission: Admission,
    body: impl FnOnce(SocketAddr, &Directory) -> T,
) -> T {
    let address = server.local_addr().expect("address");
    let shutdown = AtomicBool::new(false);
    let coordinator_device = coordinator_keys();

    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_admitting(
                directory,
                &coordinator_device,
                admission,
                &shutdown,
                |_| {},
            );
        });
        let _stop = StopOnDrop(&shutdown, address);
        body(address, directory)
    })
}

/// A phone of the account `phrase` names (a new account `username` when
/// `None`), pointed at `coordinator`, not yet enrolled.
#[must_use]
pub fn phone(
    home: &Path,
    coordinator: SocketAddr,
    username: &str,
    phrase: Option<&str>,
) -> (Node, String) {
    let (mut node, phrase) = match phrase {
        None => {
            let (node, phrase) = Node::create(home, PASSPHRASE, username).expect("create");
            (node, phrase.0.to_string())
        }
        Some(phrase) => (
            Node::restore(home, PASSPHRASE, username, phrase).expect("restore"),
            phrase.to_owned(),
        ),
    };
    node.config.coordinator = Some(coordinator.to_string());
    node.save_config().expect("save config");
    (node, phrase)
}

/// A machine of `username`, enrolled, that pins its coordinator and says it is
/// at `at` when it hosts.
#[must_use]
pub fn member(
    home: &Path,
    coordinator: SocketAddr,
    username: &str,
    phrase: Option<&str>,
    at: Option<&PeerServer>,
) -> (Node, String) {
    let (mut node, phrase) = phone(home, coordinator, username, phrase);
    node.config.coordinator_device = Some(coordinator_keys().device_id().to_hex());
    let now = itsanas_discover::now_unix();
    itsanas_node::coordinator::ensure_enrolled(&node, now).expect("enrol");
    if let Some(server) = at {
        node.config.contribute = true;
        node.config.pledge_bytes = 1_000_000_000;
        let at = server.local_addr().expect("address").to_string();
        itsanas_node::coordinator::announce(&node, &at, now).expect("announce");
    }
    (node, phrase)
}

/// Two machines of one account: the first holds `files`, the second knows of
/// them from the first's log and holds none.
#[must_use]
pub fn one_that_knows_of(files: &[(&str, &str)]) -> (tempfile::TempDir, Node, Node) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (first, phrase) =
        Node::create(&dir.path().join("first"), PASSPHRASE, "camille").expect("create");
    for (path, content) in files {
        first
            .store
            .write_file(path, content.as_bytes())
            .expect("write");
    }
    first.store.flush_segment().expect("flush");
    let second = Node::restore(&dir.path().join("second"), PASSPHRASE, "camille", &phrase.0)
        .expect("restore");
    for segment in first.store.segments().expect("segments") {
        second.vault.put_segment(&segment).expect("host");
    }
    (dir, first, second)
}

pub fn live(directory: &Directory, device: DeviceId) -> bool {
    directory
        .claim_for(device)
        .expect("read")
        .is_some_and(|signed| !signed.claim.revoked)
}

/// Stops the peer server even when the body panics.
struct StopServing<'a>(&'a AtomicBool, std::net::SocketAddr);

impl Drop for StopServing<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.1);
    }
}

/// `host` serving as a machine of the account does, for the length of `body`.
pub fn serving<T>(host: &Node, body: impl FnOnce(std::net::SocketAddr) -> T) -> T {
    serving_on(&PeerServer::bind("127.0.0.1:0").expect("bind"), host, body)
}

/// [`serving`] on a listener already bound, for a test that has to publish
/// the address first.
pub fn serving_on<T>(
    server: &PeerServer,
    host: &Node,
    body: impl FnOnce(std::net::SocketAddr) -> T,
) -> T {
    serving_pledged(server, host, Pledge::gigabytes(1), body)
}

/// [`serving`] as a machine that speaks no newer protocol than `version`.
pub fn serving_version<T>(
    host: &Node,
    version: u16,
    body: impl FnOnce(std::net::SocketAddr) -> T,
) -> T {
    let server = PeerServer::bind("127.0.0.1:0").expect("bind");
    serving_as(&server, host, Pledge::gigabytes(1), version, body)
}

/// [`serving_on`] at `pledge`: a new node pledges nothing.
pub fn serving_pledged<T>(
    server: &PeerServer,
    host: &Node,
    pledge: Pledge,
    body: impl FnOnce(std::net::SocketAddr) -> T,
) -> T {
    serving_as(server, host, pledge, itsanas_net::PROTOCOL_VERSION, body)
}

fn serving_as<T>(
    server: &PeerServer,
    host: &Node,
    pledge: Pledge,
    version: u16,
    body: impl FnOnce(std::net::SocketAddr) -> T,
) -> T {
    serving_with(server, host, pledge, version, &ClaimBook::new(), body)
}

/// [`serving_on`] as the daemon of a host does: another account's machine is
/// asked about at the coordinator, and holds the room `host` gives it.
///
/// # Panics
///
/// When the account's own files cannot be read.
pub fn hosting<T>(server: &PeerServer, host: &Node, body: impl FnOnce(SocketAddr) -> T) -> T {
    let book = ClaimBook::new().asking(host.store.owner(), itsanas_node::coordinator::asker(host));
    let rooms = itsanas_store::rooms::Rooms::read(&host.store, &host.vault).expect("rooms");
    host.apply_rooms(&rooms, &book).expect("rooms");
    let version = itsanas_net::PROTOCOL_VERSION;
    serving_with(server, host, Pledge::gigabytes(1), version, &book, body)
}

fn serving_with<T>(
    server: &PeerServer,
    host: &Node,
    pledge: Pledge,
    version: u16,
    book: &ClaimBook,
    body: impl FnOnce(SocketAddr) -> T,
) -> T {
    let service = PeerService::new(&host.store, &host.vault, pledge)
        .with_owners(book)
        .with_shares(host)
        .with_places(host)
        .speaking_at_most(version)
        .claiming(host.claim_bytes(itsanas_discover::now_unix()));
    let address = server.local_addr().expect("address");
    let shutdown = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(&service, &host.device, &shutdown);
        });
        let _stop = StopServing(&shutdown, address);
        body(address)
    })
}

/// Bytes no chunk of which repeats.
#[must_use]
pub fn noise(bytes: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    (0..bytes)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}
