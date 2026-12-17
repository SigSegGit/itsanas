//! How a machine with much to send sends it: several chunks on the way at
//! once, whole files first, and nothing forgotten when the line drops.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};

use super::*;
use itsanas_net::CHUNKS_ON_THE_WAY;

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
    assert_eq!(
        most.get(),
        CHUNKS_ON_THE_WAY,
        "chunks wait for a round trip each"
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
