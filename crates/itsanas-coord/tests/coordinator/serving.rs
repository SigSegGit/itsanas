//! A serving coordinator: what it erases at start and after, and what a
//! restart keeps.

use super::*;

/// One coordinator run over the directory file at `path`, stopped after `body`.
fn serve_once<T>(path: &std::path::Path, body: impl FnOnce(std::net::SocketAddr) -> T) -> T {
    let directory = Directory::open(path).expect("directory");
    let server = CoordServer::bind("127.0.0.1:0").expect("bind");
    let address = server.local_addr().expect("address");
    let shutdown = AtomicBool::new(false);
    let coordinator = device(0xC0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(&directory, &coordinator, &shutdown, |_| {});
        });
        let _stop = StopOnDrop(&shutdown, address);
        body(address)
    })
}

/// Nothing that only a test calls erases anything: the directory proves the
/// rule, and this proves the process that holds the directory runs it, as it
/// starts and again without a restart. Two runs, because a short period would
/// cover for a pass missing at the start.
/// The wall clock, as the serving coordinator reads it.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a clock after 1970")
        .as_secs()
}

#[test]
fn red_team_a_serving_coordinator_erases_silent_addresses_at_start_and_again_later() {
    let now = unix_now();
    let long_ago = now - PRESENCE_KEPT_FOR - 3600;

    let dir = tempfile::tempdir().expect("temp dir");
    let directory = Directory::open(dir.path().join("directory.redb")).expect("directory");
    let owner = user(0xD1);
    directory
        .register(
            &Registration {
                username: "camille".to_owned(),
                user: owner.public(),
                issued_unix: long_ago,
            }
            .sign(&owner),
            long_ago,
        )
        .expect("register");
    let on_since = |dev: &DeviceKeys, heard: u64| {
        let claim = NodeClaim {
            owner: owner.user_id(),
            device: dev.device_id(),
            pledged_bytes: 1 << 30,
            issued_unix: long_ago,
            revoked: false,
        }
        .sign(&owner);
        directory.claim(&claim, long_ago).expect("claim");
        let presence = Presence {
            device: dev.device_id(),
            address: "203.0.113.9:9797".to_owned(),
            at_unix: heard,
            head: 0,
        }
        .sign(dev);
        directory.announce(&presence, heard).expect("announce");
    };
    let (silent_at_start, silent_later, on_now) = (device(0xD1), device(0xD2), device(0xD3));
    on_since(&silent_at_start, long_ago);
    on_since(&on_now, now);

    // The default period, so this run has one pass: the one at the start.
    let events = Mutex::new(Vec::new());
    let server = CoordServer::bind("127.0.0.1:0").expect("bind");
    serving(&directory, &server, &events, |address| {
        // Answered, so the listener got as far as accepting.
        let mut client = dial(address, &device(0xD4), &user(0xD4));
        assert!(
            matches!(
                client
                    .ask(&Request::Hello {
                        version: COORD_VERSION
                    })
                    .unwrap(),
                Response::Welcome { .. }
            ),
            "a coordinator that erased what had expired stopped answering members"
        );
        assert_eq!(
            directory.presence_of(silent_at_start.device_id()).unwrap(),
            None,
            "a coordinator started on an old directory still holds an address past the keep, \
             and a coordinator restarted every night never reaches a daily pass"
        );
        on_since(&silent_later, long_ago);
        // Several times round the accept loop, which polls every 50 ms.
        std::thread::sleep(Duration::from_millis(300));
    });
    assert!(
        directory
            .presence_of(silent_later.device_id())
            .unwrap()
            .is_some(),
        "a second pass ran long before its day was up: every pass holds the directory's one \
         write lock, and every member waits behind it"
    );
    let said = events.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "one pass, one line in the log: {said:?}");
    assert!(
        !said[0].contains("203.0.113"),
        "the log now holds what the pass erased: {said:?}"
    );

    // A short period, so the second pass happens while the test watches.
    let server = CoordServer::bind("127.0.0.1:0")
        .expect("bind")
        .with_expiry_every(Duration::from_millis(50));
    serving(&directory, &server, &events, |_| {
        on_since(&device(0xD5), long_ago);
        let started = Instant::now();
        while directory
            .presence_of(device(0xD5).device_id())
            .unwrap()
            .is_some()
        {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "a coordinator left running never erases another address, so what it holds \
                 is limited only by how rarely it restarts"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    assert!(
        directory.presence_of(on_now.device_id()).unwrap().is_some(),
        "a machine heard from just now lost its address: its owner cannot be found"
    );
}

/// `server` serving `directory` for as long as `body` runs, its log in `events`.
fn serving(
    directory: &Directory,
    server: &CoordServer,
    events: &Mutex<Vec<String>>,
    body: impl FnOnce(std::net::SocketAddr),
) {
    let address = server.local_addr().expect("address");
    let shutdown = AtomicBool::new(false);
    let coordinator = device(0xC0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(directory, &coordinator, &shutdown, |event| {
                events.lock().unwrap().push(event.to_owned());
            });
        });
        let _stop = StopOnDrop(&shutdown, address);
        body(address);
    });
}

#[test]
fn red_team_a_restarted_coordinator_still_refuses_a_spent_escrow_budget() {
    // The disk count is only as good as its wiring: directory.rs proves
    // the table, this proves the server asks it. A restart cleared the in-memory limiter, and with it the
    // budget of guesses at a passphrase (HANDOVER §9).
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("directory.redb");
    let ask = |address| {
        let mut client = dial(address, &device(0xE1), &user(0xE1));
        client
            .ask(&Request::GetEscrow {
                username: "nobody-yet".to_owned(),
            })
            .unwrap()
    };
    serve_once(&path, |address| {
        for attempt in 1..=itsanas_coord::service::ESCROW_ATTEMPTS {
            assert!(
                !matches!(ask(address), Response::Refused(_)),
                "attempt {attempt} of the budget was refused"
            );
        }
    });
    serve_once(&path, |address| {
        assert!(
            matches!(ask(address), Response::Refused(_)),
            "a restart handed out a fresh budget of guesses"
        );
    });
}

/// A machine of `owner` offering space, enrolled straight into `directory`
/// and announced at `address` by the wall clock the server reads.
fn offering_host(directory: &Directory, owner: &UserKeys, keys: &DeviceKeys, address: &str) {
    let now = unix_now();
    directory
        .register(
            &Registration {
                username: "host".to_owned(),
                user: owner.public(),
                issued_unix: now,
            }
            .sign(owner),
            now,
        )
        .expect("register");
    directory
        .claim(
            &NodeClaim {
                owner: owner.user_id(),
                device: keys.device_id(),
                pledged_bytes: 1 << 30,
                issued_unix: now,
                revoked: false,
            }
            .sign(owner),
            now,
        )
        .expect("claim");
    directory
        .announce(
            &Presence {
                device: keys.device_id(),
                address: address.to_owned(),
                at_unix: now,
                head: 0,
            }
            .sign(keys),
            now,
        )
        .expect("announce");
}

/// Answer every connection to `listener` as `keys` until `stop`.
fn answer_as(listener: &std::net::TcpListener, keys: &DeviceKeys, stop: &AtomicBool) {
    let identity = itsanas_tls::Identity::generate().expect("identity");
    let config = identity.server_config().expect("config");
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = itsanas_tls::accept_within(
                    &config,
                    keys,
                    stream,
                    Duration::from_secs(5),
                    Duration::from_secs(5),
                );
            }
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// The serving process probes a host nobody asked about, with the handshake
/// that proves the device, and counts what answered: the loop is wired into
/// what runs, not only into a test of one step. The host listens on this
/// machine, so the directory is told to let probes dial loopback, which no
/// coordinator built to run can be. Sabotage: no probe loop in
/// `serve_admitting`.
#[test]
fn red_team_a_serving_coordinator_probes_a_host_nobody_asked_about() {
    let server = CoordServer::bind("127.0.0.1:0")
        .expect("bind")
        .with_unasked_probes(Some(Duration::from_millis(20)));
    with_server(&server, |_, directory| {
        directory.dial_private(true);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("non-blocking");
        let address = listener.local_addr().expect("address").to_string();
        offering_host(directory, &user(0x71), &device(0x71), &address);
        let host = device(0x71).device_id();
        let stop = AtomicBool::new(false);
        let measure = std::thread::scope(|scope| {
            scope.spawn(|| answer_as(&listener, &device(0x71), &stop));
            let started = Instant::now();
            let mut measure = itsanas_coord::directory::Measure::default();
            while started.elapsed() < Duration::from_secs(20) && measure.seen < 2 {
                std::thread::sleep(Duration::from_millis(50));
                measure = directory
                    .measure_of(host, itsanas_coord::service::today(unix_now()))
                    .expect("measure");
            }
            stop.store(true, Ordering::Relaxed);
            measure
        });
        assert!(
            measure.seen >= 2 && measure.seen == measure.probes,
            "a host answering every probe was measured at {measure:?}"
        );
    });
}

/// Second audit, 2026-12-26: a caller with a key made for it said it had a long
/// request and sent a byte every few seconds: each read was in time, and the
/// place was held for ever; four addresses held them all. One that asks slowly,
/// each request whole, is answered. Sabotage: a timeout for each read alone.
#[test]
fn red_team_a_request_sent_a_byte_at_a_time_gives_its_place_back() {
    use std::io::{Read as _, Write as _};
    let limit = Duration::from_millis(600);
    let server = CoordServer::bind("127.0.0.1:0")
        .expect("bind")
        .with_request_deadline(limit);
    with_server(&server, |address, _| {
        let identity = itsanas_tls::Identity::generate().expect("identity");
        let config = identity.client_config().expect("config");
        let connected = || {
            let stream = std::net::TcpStream::connect(address).expect("dial");
            itsanas_tls::connect(&config, &device(0x72), stream, None).expect("a session")
        };
        let mut slow = connected().connection;
        for _ in 0..4 {
            std::thread::sleep(limit / 2);
            let answer: Option<Response> = slow
                .ask(&Request::Hello { version: 4 })
                .and_then(|()| slow.receive())
                .expect("answered");
            assert!(matches!(answer, Some(Response::Welcome { .. })));
        }

        let (mut raw, _) = connected().connection.into_parts();
        let began = Instant::now();
        // The length of a message a caller may send, as the wire has it.
        let whole = itsanas_wire::encode(&vec![0_u8; 1_000]).expect("a frame");
        raw.write_all(&whole[..whole.len() - 990])
            .expect("its start");
        while began.elapsed() < limit * 10 {
            if raw.write_all(&[0]).and_then(|()| raw.flush()).is_err() {
                break;
            }
            std::thread::sleep(limit / 10);
        }
        let mut left = [0; 1];
        assert!(raw.read(&mut left).is_ok_and(|read| read == 0) || began.elapsed() < limit * 10);
        assert!(
            began.elapsed() < limit * 5,
            "held for {:?}",
            began.elapsed()
        );
    });
}
