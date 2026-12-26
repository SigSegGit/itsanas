//! How a machine with much to send sends it: several chunks on the way at
//! once, whole files first, and nothing forgotten when the line drops.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};

use super::*;
use itsanas_net::{CHUNKS_ON_THE_WAY, MOST_ON_THE_WAY};

/// Sabotage: wait for each answer (`most` stays 1), or send without bound.
#[test]
fn a_push_has_several_chunks_on_the_way_and_finds_out_with_one() {
    let author = node(&alice(), 120);
    let host = node(&alice(), 121);
    let owner = author.store.owner();
    author
        .store
        .write_file("film.bin", &a_file_of_many_chunks(1, 6 * 1024 * 1024))
        .unwrap();
    let chunks = author.store.live_chunks_page(None, 10_000).unwrap().0;
    assert!(chunks.len() > 3 * CHUNKS_ON_THE_WAY, "fixture: few chunks");

    let (on_the_way, most) = (Cell::new(0_usize), Cell::new(0_usize));
    let before_the_first_answer = Cell::new(None);
    let heard = RefCell::new(Vec::new());
    with_server(&host, Pledge::gigabytes(1), |address| {
        let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
        let mut left = chunks.iter();
        client
            .store_chunks(
                owner,
                || {
                    Ok(left.next().map(|chunk| {
                        on_the_way.set(on_the_way.get() + 1);
                        most.set(most.get().max(on_the_way.get()));
                        (*chunk, author.store.blobs().get(chunk).unwrap().unwrap())
                    }))
                },
                |chunk, _, offer| {
                    before_the_first_answer
                        .set(before_the_first_answer.get().or(Some(on_the_way.get())));
                    on_the_way.set(on_the_way.get() - 1);
                    assert_eq!(offer, Offer::Taken);
                    heard.borrow_mut().push(chunk);
                    Ok(true)
                },
            )
            .unwrap();
        // In step afterwards: an ordinary question gets its own answer.
        assert!(
            client
                .missing_chunks(owner, chunks[..4].to_vec())
                .unwrap()
                .is_empty(),
            "the host lacks what it said it took"
        );
    });
    assert_eq!(
        heard.into_inner(),
        chunks,
        "an answer went to another chunk"
    );
    assert_eq!(
        before_the_first_answer.get(),
        Some(1),
        "more than one chunk was sent before the peer took any: a full one is sent them all"
    );
    assert!(
        (CHUNKS_ON_THE_WAY..=MOST_ON_THE_WAY).contains(&most.get()),
        "{} on the way: chunks wait for a round trip each, or have no bound",
        most.get()
    );
}

/// A library too large for one session, or for the host: what went must be
/// whole, the last photos first. By the ids of the chunks, half a library on
/// the other side was no photo at all. Sabotage: no `whole_files` before the
/// walk, or the oldest first.
#[test]
fn red_team_half_a_library_sent_is_its_last_photos_whole_not_half_of_each() {
    let author = node(&alice(), 122);
    let host = node(&MasterSecret::from_bytes([0xD8; 32]), 123);
    let owner = author.store.owner();
    let photo = |index: u64| format!("Phone/Camera/{index:02}.jpg");
    let write = |path: &str, made: u64| {
        let bytes = itsanas_testkit::filler(path, 512 * 1024);
        author
            .store
            .write_stream_dated(path, bytes.as_slice(), Some(made))
            .unwrap();
    };
    write("Phone/Camera/film.mp4", 5_000);
    for index in 0..12 {
        write(&photo(index), 1_000 + index);
    }
    author.store.flush_segment().unwrap();

    with_server(&host, Pledge::bytes(3 * 1024 * 1024), |address| {
        let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
        let report = session::push(&author.store, &mut client).unwrap();
        assert_eq!(
            report.refusal,
            Some(Refusal::PledgeFull),
            "fixture: it all fitted"
        );
    });

    let whole = |path: &str| {
        author
            .store
            .stat(path)
            .unwrap()
            .unwrap()
            .chunks
            .iter()
            .all(|chunk| host.vault.has_chunk(owner, chunk).unwrap())
    };
    for index in 8..12 {
        assert!(
            whole(&photo(index)),
            "{} is not whole on the host, though it took several photos' worth",
            photo(index)
        );
    }
    assert!(!whole(&photo(0)), "the oldest went before the last ones");
    assert!(
        !whole("Phone/Camera/film.mp4"),
        "a film went before the photos"
    );
}

/// A host where this account's share is spent refuses each chunk in turn, and
/// the whole files and the walk after them both come across it. Sabotage: no
/// `refused` left out of the walk.
#[test]
fn red_team_a_refused_chunk_is_offered_once_a_round() {
    struct ShareSpent;
    impl itsanas_net::Owners for ShareSpent {
        fn may_read(&self, _: itsanas_crypto::DeviceId, _: itsanas_crypto::UserId) -> bool {
            true
        }
        fn present(&self, _: itsanas_crypto::DeviceId, _: &[u8], _: &Vault) -> Result<(), String> {
            Ok(())
        }
        fn admits(
            &self,
            _: itsanas_crypto::DeviceId,
            _: itsanas_crypto::UserId,
            _: u64,
            _: &Store,
            _: &Vault,
            _: u64,
        ) -> Result<(), String> {
            Err(itsanas_net::ACCOUNT_FULL.to_owned())
        }
    }
    let author = node(&alice(), 128);
    let host = node(&MasterSecret::from_bytes([0xD9; 32]), 129);
    author
        .store
        .write_file("film.bin", &a_file_of_many_chunks(4, 2 * 1024 * 1024))
        .unwrap();
    author.store.flush_segment().unwrap();
    let chunks = author.store.live_chunks_page(None, 10_000).unwrap().0.len();

    let server = PeerServer::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let shutdown = AtomicBool::new(false);
    let service =
        PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1)).with_owners(&ShareSpent);
    let report = std::thread::scope(|scope| {
        scope.spawn(|| {
            let _ = server.serve_until(&service, &host.device, &shutdown);
        });
        let _stop = StopOnDrop(&shutdown, address);
        let mut client =
            PeerClient::connect(address, &author.device, author.store.owner(), None).unwrap();
        session::push(&author.store, &mut client).unwrap()
    });
    assert_eq!(report.refusal, Some(Refusal::AccountFull), "{report:?}");
    assert_eq!(
        report.chunks_offered, chunks,
        "a chunk the host refused was sent to it again in the same round: {report:?}"
    );
}

/// A phone leaves the Wi-Fi in the middle of a batch. Sabotage: `?` on the
/// push before its records are written.
#[test]
fn red_team_a_line_that_drops_in_a_batch_keeps_the_record_of_what_was_taken() {
    let author = node(&alice(), 124);
    let host = node(&alice(), 125);
    author
        .store
        .write_file("film.bin", &a_file_of_many_chunks(2, 8 * 1024 * 1024))
        .unwrap();
    author.store.flush_segment().unwrap();
    let chunks = author.store.live_chunks_page(None, 10_000).unwrap().0;
    let peer = host.device.device_id();

    with_server(&host, Pledge::gigabytes(1), |address| {
        let line = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = line.local_addr().unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| cut_after(&line, address, 4 * 1024 * 1024));
            let mut client =
                PeerClient::connect(at, &author.device, author.store.owner(), None).unwrap();
            assert!(
                session::push(&author.store, &mut client).is_err(),
                "fixture: the line held"
            );
        });
    });

    let recorded = author.store.with_record(&chunks, &peer).unwrap().len();
    assert!(
        recorded > 0 && recorded < chunks.len(),
        "{recorded} of {} chunks recorded after a line that dropped half-way: the next \
         session starts over",
        chunks.len()
    );
}

/// Carry one connection to `host`, and cut it once `most` bytes went there.
fn cut_after(line: &TcpListener, host: std::net::SocketAddr, most: u64) {
    let (caller, _) = line.accept().unwrap();
    let server = TcpStream::connect(host).unwrap();
    let (mut back_from, mut back_to) = (server.try_clone().unwrap(), caller.try_clone().unwrap());
    let back = std::thread::spawn(move || {
        let _ = std::io::copy(&mut back_from, &mut back_to);
    });
    let mut there = &server;
    let mut buffer = [0u8; 16 * 1024];
    let mut went = 0_u64;
    while went < most {
        match (&caller).read(&mut buffer) {
            Ok(read) if read > 0 && there.write_all(&buffer[..read]).is_ok() => {
                went += read as u64;
            }
            _ => break,
        }
    }
    let _ = caller.shutdown(Shutdown::Both);
    let _ = server.shutdown(Shutdown::Both);
    let _ = back.join();
}

/// A restore across a long round trip. Sabotage: wait for each chunk, or stop
/// reading at a refusal and leave the answers owed.
#[test]
fn red_team_chunks_asked_for_ahead_come_in_order_and_a_failure_leaves_no_answer_behind() {
    let host = node(&alice(), 126);
    let me = node(&alice(), 127);
    let owner = host.store.owner();
    host.store
        .write_file("film.bin", &a_file_of_many_chunks(3, 4 * 1024 * 1024))
        .unwrap();
    let mut chunks = host.store.live_chunks_page(None, 10_000).unwrap().0;
    let absent = ChunkId::from_bytes([0x5A; 32]);
    chunks.insert(3, absent);
    with_server(&host, Pledge::gigabytes(1), |address| {
        let mut client = PeerClient::connect(address, &me.device, owner, None).unwrap();
        let mut came = Vec::new();
        client
            .chunks(owner, &chunks, |chunk, sealed| {
                assert_eq!(sealed.is_none(), *chunk == absent);
                if let Some(sealed) = sealed {
                    assert!(me.store.accept_chunk(chunk, &sealed)?, "another chunk's");
                }
                came.push(*chunk);
                Ok(())
            })
            .unwrap();
        assert_eq!(came, chunks);

        let full = client.chunks(owner, &chunks, |_, _| {
            Err(itsanas_net::NetError::Refused(
                "the disk is full".to_owned(),
            ))
        });
        assert!(full.is_err(), "a failure of this side went unsaid");
        assert_eq!(
            client.missing_chunks(owner, vec![absent]).unwrap(),
            vec![absent],
            "the next question was answered by a chunk asked for before it"
        );
    });
}

/// A segment sealed before flushes were split, larger than a frame: the host
/// refused it, and everything this machine did afterwards waited behind it for
/// ever. It is sealed again, in parts, and all of it arrives. Sabotage: offer
/// the chain as it stands.
#[test]
fn red_team_a_log_blocked_by_one_oversized_segment_is_sealed_again_and_sent() {
    let author = node(&alice(), 126);
    let host = node(&alice(), 127);
    let owner = author.store.owner();
    let small = author.store.write_file("before.txt", b"before").unwrap();
    author.store.flush_segment().unwrap();
    let film = itsanas_store::FileEntry {
        chunks: vec![small.chunks[0]; 50_000],
        ..small
    };
    for index in 0..6 {
        author
            .store
            .republish(&format!("films/{index}.mkv"), &film)
            .unwrap();
    }
    let whole = author.store.flush_unsplit().unwrap();
    assert!(
        whole.sealed_body.len() > itsanas_net::protocol::MAX_SEGMENT_BYTES,
        "fixture: it fits a frame"
    );
    author.store.write_file("after.txt", b"after").unwrap();
    author.store.flush_segment().unwrap();
    let before = author.store.chain_length().unwrap();
    // A machine restored from a backup taken then, which no frame limits.
    let restored = node(&alice(), 130);
    for segment in author.store.segments().unwrap() {
        restored.vault.put_segment(&segment).unwrap();
    }

    with_server(&host, Pledge::gigabytes(1), |address| {
        // Sealing again takes long on a slow machine, and the host may hang up
        // meanwhile: what was sealed is kept, and the next session sends it.
        let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
        let _ = session::push(&author.store, &mut client);
        let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
        session::push(&author.store, &mut client).unwrap();
    });
    let length = author.store.chain_length().unwrap();
    assert!(
        length >= before,
        "the chain is shorter than what this machine signed: it reads as withheld everywhere"
    );
    let head = author.store.head_segment().unwrap();
    author
        .store
        .reseal_from(1, itsanas_net::protocol::MAX_SEGMENT_BYTES)
        .unwrap();
    assert_eq!(
        author.store.head_segment().unwrap(),
        head,
        "a second session sealed again what already fits, and forked the chain"
    );
    with_server(&restored, Pledge::gigabytes(1), |address| {
        let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
        let report = session::push(&author.store, &mut client).unwrap();
        assert!(
            !report.twin && author.store.twin().is_none(),
            "a backup's copy of the old segment stopped this machine as a twin"
        );
    });
    let on_the_host = host.vault.heads_for(owner).unwrap();
    assert_eq!(
        on_the_host
            .iter()
            .map(|(_, head, length)| (Some(*head), *length))
            .collect::<Vec<_>>(),
        [(
            author.store.head_segment().unwrap(),
            author.store.chain_length().unwrap()
        )],
        "the log stays blocked behind a segment nobody can be sent"
    );
    let chain = author.store.segments().unwrap();
    itsanas_store::validate_chain(&chain).unwrap();
    let sequences: Vec<u64> = chain
        .iter()
        .flat_map(|segment| author.store.open_segment(segment).unwrap().entries)
        .map(|entry| entry.sequence)
        .collect();
    assert_eq!(sequences, (1..=8).collect::<Vec<_>>(), "an entry was lost");
}

/// A backlog longer than a session: the host hung up in the middle of it, so
/// the round ended in an error, every time, and what the host had for this
/// machine was never asked for. The sending stops by itself, says there is
/// more, and the round goes on. Sabotage: send without looking at the time.
#[test]
fn red_team_a_backlog_longer_than_a_session_leaves_time_for_the_rest_of_the_round() {
    let author = node(&alice(), 128);
    let host = node(&alice(), 129);
    let owner = author.store.owner();
    author
        .store
        .write_file("film.bin", &a_file_of_many_chunks(3, 4 * 1024 * 1024))
        .unwrap();
    author.store.flush_segment().unwrap();
    host.store.write_file("from-the-host.txt", b"here").unwrap();
    host.store.flush_segment().unwrap();

    with_server(&host, Pledge::gigabytes(1), |address| {
        let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
        client.send_for(std::time::Duration::ZERO);
        let (pushed, pulled) = session::round(&author.store, &author.vault, &mut client)
            .map(|r| (r.push, r.pull))
            .unwrap();
        assert!(pushed.more, "nothing says that some is left to send");
        assert_eq!(pushed.chunks_asked_about, 0, "it asked with no time left");
        let now = itsanas_store::now_unix();
        let peer = host.store.device_id();
        assert!(
            author.store.ledger_walk_due(&peer, now).unwrap(),
            "a walk cut short is noted as done"
        );
        assert_eq!(pushed.chunks_accepted, 0, "it went on past its time");
        assert!(
            pushed.segments_accepted > 0,
            "the log waits with the chunks"
        );
        assert_eq!(pulled.adopted, 1, "what the host had was not taken");

        let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
        let pushed = session::push(&author.store, &mut client).unwrap();
        assert!(!pushed.more, "a whole push says some is left");
        let film = author.store.stat("film.bin").unwrap().unwrap();
        assert!(
            film.chunks
                .iter()
                .all(|chunk| host.vault.has_chunk(owner, chunk).unwrap()
                    || host.store.has_chunk(chunk)),
            "a walk cut short was taken for a whole one: the rest is never sent"
        );
    });
}

/// The time runs out in the middle of one batch: up to a thousand chunks, so
/// minutes on a slow line. What went is recorded, and a walk that asks only
/// what was not heard since it began ends, however often it is cut. Sabotage:
/// look at the time between batches only, or ask everything again each time.
#[test]
fn red_team_a_batch_stops_in_the_middle_and_the_next_session_goes_on_from_there() {
    let author = node(&alice(), 131);
    let host = node(&alice(), 132);
    let owner = author.store.owner();
    author
        .store
        .write_file("film.bin", &a_file_of_many_chunks(5, 8 * 1024 * 1024))
        .unwrap();
    author.store.flush_segment().unwrap();
    let all = author.store.live_chunks_page(None, 10_000).unwrap().0.len();

    with_server(&host, Pledge::gigabytes(1), |address| {
        let push = |time| {
            let mut client = PeerClient::connect(address, &author.device, owner, None).unwrap();
            client.send_for(time);
            session::push(&author.store, &mut client).unwrap()
        };
        // Longer until something is sent: on a busy machine the first times
        // ended before a chunk had left, and then there is nothing not to ask.
        let mut time = std::time::Duration::from_millis(50);
        let cut = loop {
            let cut = push(time);
            if cut.chunks_accepted > 0 {
                break cut;
            }
            time = time * 3 / 2;
        };
        assert!(cut.more && cut.chunks_accepted < all, "it ended its batch");
        // A walk tells what it heard by the second.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let rest = push(std::time::Duration::from_secs(60));
        assert!(!rest.more);
        assert_eq!(
            rest.chunks_asked_about,
            all - cut.chunks_accepted,
            "a walk cut short asks everything again: a long one never ends"
        );
    });
    let (peer, now) = (host.store.device_id(), itsanas_store::now_unix());
    let later = now + itsanas_store::holders::REFRESH_AFTER + 10;
    let store = &author.store;
    assert!(store.ledger_walk_due(&peer, later).unwrap());
    assert_eq!(store.ledger_walk_began(&peer, later).unwrap(), later);
    store.note_ledger_walk_cut(&peer, later).unwrap();
    assert_eq!(
        store.ledger_walk_began(&peer, later + 60).unwrap(),
        later,
        "a walk cut short begins again from nothing"
    );
    store.note_ledger_walk(&peer, later + 90).unwrap();
    assert_eq!(
        store.ledger_walk_began(&peer, later + 99).unwrap(),
        later + 99
    );
}
