//! A poor network between the two nodes ([`itsanas_testkit::badlink`]): cuts,
//! silence and a slow line. What arrived stays, and what moves is let be.

use std::time::{Duration, Instant};

use itsanas_testkit::badlink::{BadLink, Weather};

use super::*;

const FILE: usize = 6 << 20;
/// The largest chunk, sealed: what a cut may lose of the one under way.
const CHUNK: u64 = ChunkerConfig::DEFAULT_MAX as u64 + 64;

/// Cut every 200 kB to 1.2 MB, by an end of stream or a reset.
fn cuts(reset: bool) -> Weather {
    Weather {
        cut: Some((200_000, 1_200_000)),
        reset,
        ..Weather::default()
    }
}

/// `session` over `link` again and again until it ends well, and how many
/// times it took.
fn until_done(
    link: &BadLink,
    from: &Node,
    mut session: impl FnMut(&mut PeerClient) -> itsanas_net::Result<bool>,
) -> u64 {
    for tried in 1..=80 {
        let done = PeerClient::connect(link.address(), &from.device, from.store.owner(), None)
            .and_then(|mut client| session(&mut client));
        if done.unwrap_or(false) {
            return tried;
        }
    }
    panic!("80 sessions over a line that is cut did not finish one file");
}

/// Each session may lose the chunk under way and spend a handshake and its
/// questions; what had arrived is not sent twice.
fn assert_resumed(carried: u64, sessions: u64, what: &str) {
    assert!(sessions > 4, "{what}: the line was hardly cut ({sessions})");
    let bound = FILE as u64 * 21 / 20 + sessions * (CHUNK + 32 * 1024);
    assert!(
        carried <= bound && carried < 2 * FILE as u64,
        "{what}: {carried} bytes carried for a file of {FILE} in {sessions} sessions: it starts over"
    );
}

#[test]
fn red_team_a_file_pushed_through_cuts_arrives_whole_and_is_not_sent_twice() {
    for reset in [false, true] {
        let from = node(&alice(), 1);
        let host = node(&alice(), 2);
        let content = a_file_of_many_chunks(7, FILE);
        from.store.write_file("film.bin", &content).unwrap();
        from.store.flush_segment().unwrap();
        with_server(&host, Pledge::gigabytes(1), |address| {
            let link = BadLink::to(address, 11, cuts(reset)).unwrap();
            let sessions = until_done(&link, &from, |client| {
                session::push(&from.store, client).map(|_| true)
            });
            assert_resumed(link.carried().0, sessions, "push");
        });
        for chunk in from.store.blobs().addresses().unwrap() {
            assert!(
                host.vault.has_chunk(from.store.owner(), &chunk).unwrap(),
                "the push ended well and a chunk is not there"
            );
        }
    }
}

#[test]
fn red_team_a_file_pulled_through_cuts_arrives_whole_and_is_not_sent_twice() {
    for on_demand in [false, true] {
        let from = node(&alice(), 1);
        let to = node(&alice(), 2);
        let content = a_file_of_many_chunks(8, FILE);
        from.store.write_file("film.bin", &content).unwrap();
        from.store.flush_segment().unwrap();
        if on_demand {
            pull_listing(&to, &from);
        }
        with_server(&from, Pledge::gigabytes(1), |address| {
            let link = BadLink::to(address, 12, cuts(on_demand)).unwrap();
            let sessions = until_done(&link, &to, |client| {
                if on_demand {
                    let wanted = ["film.bin".to_owned()].into();
                    let chunks = itsanas_store::chunks_for_all(&to.store, &to.vault, &wanted)?;
                    session::fetch_only(&to.store, &to.vault, client, &chunks)?;
                } else {
                    session::pull(&to.store, &to.vault, client)?;
                }
                Ok(!to.store.list()?.is_empty())
            });
            assert_resumed(link.carried().1, sessions, "pull");
        });
        assert_eq!(to.store.read_file("film.bin").unwrap(), Some(content));
    }
}

#[test]
fn red_team_a_slow_line_that_moves_is_not_given_up() {
    // 2G in a stairwell: half a second each way, and one session longer than
    // the time a silent line is given.
    let from = node(&alice(), 1);
    let host = node(&alice(), 2);
    let content = a_file_of_many_chunks(9, 800_000);
    from.store.write_file("film.bin", &content).unwrap();
    from.store.flush_segment().unwrap();
    with_server(&host, Pledge::gigabytes(1), |address| {
        let weather = Weather {
            latency: Duration::from_millis(500),
            rate: Some(32_000),
            ..Weather::default()
        };
        let link = BadLink::to(address, 13, weather).unwrap();
        let began = Instant::now();
        let mut client =
            PeerClient::connect(link.address(), &from.device, from.store.owner(), None)
                .expect("a slow line is dialled");
        session::push(&from.store, &mut client).expect("a slow line that moves was cut");
        assert!(began.elapsed() > itsanas_net::transport::IO_TIMEOUT);
        assert_eq!(link.connections(), 1);
    });
}

#[test]
fn red_team_a_silent_line_is_given_up_within_the_stated_time() {
    let from = node(&alice(), 1);
    let host = node(&alice(), 2);
    from.store.write_file("a.txt", b"a").unwrap();
    from.store.flush_segment().unwrap();
    with_server(&host, Pledge::gigabytes(1), |address| {
        let link = BadLink::to(address, 14, Weather::default()).unwrap();
        let mut client =
            PeerClient::connect(link.address(), &from.device, from.store.owner(), None).unwrap();
        link.change(|weather| weather.silent = true);
        std::thread::sleep(Duration::from_millis(50));
        let began = Instant::now();
        session::push(&from.store, &mut client).expect_err("nobody answered");
        let took = began.elapsed();
        assert!(
            took < itsanas_net::transport::IO_TIMEOUT + Duration::from_secs(5),
            "{took:?}"
        );
        // The line is back: a new session goes through at once.
        link.change(|weather| weather.silent = false);
        let mut client =
            PeerClient::connect(link.address(), &from.device, from.store.owner(), None).unwrap();
        session::push(&from.store, &mut client).unwrap();
    });
}

/// Sabotage: do not watch a session for a stop.
#[test]
fn red_team_a_stop_ends_a_session_that_waits_or_sends_on_a_silent_line() {
    let from = node(&alice(), 1);
    let host = node(&alice(), 2);
    let owner = from.store.owner();
    with_server(&host, Pledge::gigabytes(1), |address| {
        for sending in [false, true] {
            let link = BadLink::to(address, 15, Weather::default()).unwrap();
            let stop = std::sync::Arc::new(AtomicBool::new(false));
            let asked = std::sync::Arc::clone(&stop);
            let limits = itsanas_net::transport::Limits {
                budget: None,
                halt: Some(std::sync::Arc::new(move || asked.load(Ordering::SeqCst))),
            };
            let mut client =
                PeerClient::connect_within(link.address(), &from.device, owner, None, limits)
                    .unwrap();
            link.change(|weather| weather.silent = true);
            std::thread::sleep(Duration::from_millis(50));
            let took = std::thread::scope(|scope| {
                let session = scope.spawn(|| {
                    if sending {
                        // More than any buffer holds, so the write itself waits.
                        let large = vec![7; 7 << 20];
                        for _ in 0..8 {
                            client.store_chunk(
                                owner,
                                ChunkId::from_bytes([1; 32]),
                                large.clone(),
                            )?;
                        }
                        return Ok(());
                    }
                    client.heads(owner).map(|_| ())
                });
                std::thread::sleep(Duration::from_secs(1));
                assert!(!session.is_finished(), "nothing was waiting");
                stop.store(true, Ordering::SeqCst);
                let began = Instant::now();
                session.join().unwrap().expect_err("nobody answered");
                began.elapsed()
            });
            assert!(took < Duration::from_secs(5), "sending {sending}: {took:?}");
        }
    });
}

/// Sabotage: let the listener join its connections as they are.
#[test]
fn red_team_a_stopping_listener_does_not_wait_for_a_peer_that_says_nothing() {
    let from = node(&alice(), 1);
    let host = node(&alice(), 2);
    let mut silent = None;
    let mut began = Instant::now();
    with_server(&host, Pledge::gigabytes(1), |address| {
        silent = PeerClient::connect(address, &from.device, from.store.owner(), None).ok();
        began = Instant::now();
    });
    assert!(silent.is_some());
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );
}
