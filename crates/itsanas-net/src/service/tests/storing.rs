//! Storing for a stranger: pledges, challenges, forged and repeated segments.

use super::*;

#[test]
fn a_node_stores_and_serves_a_strangers_chunk_without_reading_it() {
    // The whole mutual-storage bargain, in one test.
    let host = node(&alice(), 6);
    let guest_keys = UserKeys::derive(&MasterSecret::from_bytes([0xC0; 32]));
    let (address, sealed) = guest_keys.seal_chunk(b"the guest's private data").unwrap();

    let service = service(&host);

    assert_eq!(
        service
            .handle_from_test(&Request::StoreChunk {
                owner: guest_keys.user_id(),
                address,
                sealed: sealed.clone(),
            })
            .unwrap(),
        Response::Stored { accepted: true }
    );

    let served = match service
        .handle_from_test(&Request::Chunk {
            owner: guest_keys.user_id(),
            address,
        })
        .unwrap()
    {
        Response::Chunk(Some(bytes)) => bytes,
        other => panic!("the host did not serve back what it stored: {other:?}"),
    };
    assert_eq!(served, sealed);

    // The host's own keys are useless against it.
    assert!(
        UserKeys::derive(&alice())
            .open_chunk(&address, &served)
            .is_err(),
        "the host could read the data it is storing for someone else"
    );
    // The guest's keys work.
    assert_eq!(
        guest_keys.open_chunk(&address, &served).unwrap(),
        b"the guest's private data"
    );
}

#[test]
fn a_storage_challenge_passes_when_held_and_fails_when_not() {
    let host = node(&alice(), 7);
    let guest = UserKeys::derive(&MasterSecret::from_bytes([0xC1; 32]));
    let (address, sealed) = guest.seal_chunk(b"prove you have this").unwrap();

    let service = service(&host);
    service
        .handle_from_test(&Request::StoreChunk {
            owner: guest.user_id(),
            address,
            sealed: sealed.clone(),
        })
        .unwrap();

    let nonce = [0x5A; 32];
    let proof = match service
        .handle_from_test(&Request::Challenge {
            owner: guest.user_id(),
            address,
            nonce,
        })
        .unwrap()
    {
        Response::ChallengeProof(proof) => proof,
        other => panic!("expected a proof, got {other:?}"),
    };

    assert!(
        challenge_holds(&nonce, &sealed, &proof),
        "a host holding the chunk failed its own challenge"
    );

    // A chunk it never had.
    assert!(matches!(
        service
            .handle_from_test(&Request::Challenge {
                owner: guest.user_id(),
                address: ChunkId::from_bytes([0xDD; 32]),
                nonce,
            })
            .unwrap(),
        Response::Refused(_)
    ));
}

#[test]
fn a_host_that_discarded_a_chunk_cannot_fake_the_proof() {
    let host = node(&alice(), 8);
    let guest = UserKeys::derive(&MasterSecret::from_bytes([0xC2; 32]));
    let (address, sealed) = guest.seal_chunk(b"data the host will drop").unwrap();

    let service = service(&host);
    service
        .handle_from_test(&Request::StoreChunk {
            owner: guest.user_id(),
            address,
            sealed: sealed.clone(),
        })
        .unwrap();

    // The host quietly deletes it to save space.
    host.vault.remove_chunk(guest.user_id(), &address).unwrap();

    assert!(
        matches!(
            service
                .handle_from_test(&Request::Challenge {
                    owner: guest.user_id(),
                    address,
                    nonce: [1; 32],
                })
                .unwrap(),
            Response::Refused(_)
        ),
        "a host that discarded a chunk still passed its challenge"
    );
}

#[test]
fn storing_beyond_the_pledge_is_refused() {
    // A node must be able to bound what it takes on, or "pledge 10 GB" is
    // meaningless and the disk fills.
    let host = node(&alice(), 9);
    let guest = UserKeys::derive(&MasterSecret::from_bytes([0xC3; 32]));
    let service = PeerService::new(&host.store, &host.vault, Pledge { bytes: 512 });

    let (first, first_sealed) = guest.seal_chunk(&vec![1u8; 400]).unwrap();
    assert_eq!(
        service
            .handle_from_test(&Request::StoreChunk {
                owner: guest.user_id(),
                address: first,
                sealed: first_sealed,
            })
            .unwrap(),
        Response::Stored { accepted: true }
    );

    let (second, second_sealed) = guest.seal_chunk(&vec![2u8; 400]).unwrap();
    assert!(
        matches!(
            service
                .handle_from_test(&Request::StoreChunk {
                    owner: guest.user_id(),
                    address: second,
                    sealed: second_sealed,
                })
                .unwrap(),
            Response::Refused(_)
        ),
        "the node accepted more than it pledged and will fill its disk"
    );
}

/// THE ATTACK: many connections offer a chunk at the same instant. The
/// listener serves connections concurrently, and "is there room" is a read
/// that happens before "store it". Every connection sees the same free
/// space, every one is accepted, and the host has taken on its pledge many
/// times over -- its owner's disk fills with a stranger's data.
#[test]
fn red_team_concurrent_stores_cannot_take_a_host_past_its_pledge() {
    const CALLERS: usize = 16;
    let host = node(&alice(), 11);
    let guest = UserKeys::derive(&MasterSecret::from_bytes([0xC4; 32]));
    let offers: Vec<_> = (0..CALLERS)
        .map(|n| guest.seal_chunk(&n.to_le_bytes().repeat(50)).unwrap())
        .collect();
    let room = offers[0].1.len() as u64 * 4;
    let service = PeerService::new(&host.store, &host.vault, Pledge::bytes(room));
    let start = std::sync::Barrier::new(CALLERS);
    let owner = guest.user_id();

    std::thread::scope(|scope| {
        for (address, sealed) in &offers {
            let (service, start) = (&service, &start);
            scope.spawn(move || {
                start.wait();
                service
                    .handle_from_test(&Request::StoreChunk {
                        owner,
                        address: *address,
                        sealed: sealed.clone(),
                    })
                    .unwrap();
            });
        }
    });

    let held = host.vault.stats().unwrap().bytes;
    assert!(
        held <= room,
        "{CALLERS} simultaneous offers left the host holding {held} bytes \
         against a pledge of {room}; concurrent connections can fill a \
         disk its owner never offered"
    );
}

#[test]
fn a_node_that_pledged_nothing_still_serves_its_own_data() {
    // Hosting nothing must not break syncing your own devices.
    let node = node(&alice(), 10);
    node.store.write_file("mine.txt", b"my own file").unwrap();
    node.store.flush_segment().unwrap();

    let service = PeerService::new(&node.store, &node.vault, Pledge::NONE).with_owners(&Unscoped);

    match service
        .handle_from_test(&Request::Heads {
            owner: node.store.owner(),
        })
        .unwrap()
    {
        Response::Heads(heads) => assert_eq!(heads.len(), 1),
        other => panic!("expected heads, got {other:?}"),
    }
}

#[test]
fn red_team_pledge_zero_takes_the_accounts_log_from_a_member_only() {
    // A pledge is room for other accounts: a sibling's segments are taken
    // at pledge 0 (#409's iPhone run). The owner an envelope names is the
    // sender's word, so the roster decides who is a sibling: with no claim
    // book to refuse a stranger later, the pledge is all that stops one
    // filling this disk in the account's name.
    let host = node(&alice(), 40);
    let sibling = node(&alice(), 41);
    let stranger = node(&MasterSecret::from_bytes([0xC7; 32]), 42);
    sibling.store.write_file("deleted.txt", b"gone").unwrap();
    let envelope = sibling.store.flush_segment().unwrap().unwrap();
    host.store
        .admit_member(&sibling.store.device_id(), false)
        .unwrap();
    let service = PeerService::new(&host.store, &host.vault, Pledge::NONE);
    let offer = Request::StoreSegment {
        envelope: Box::new(envelope),
    };

    let from_stranger = service.handle(&offer, stranger.store.device_id()).unwrap();
    assert!(
        matches!(from_stranger, Response::Refused(_)),
        "a host at pledge 0 stored its account's segment for a device outside its roster: anybody can fill its disk ({from_stranger:?})"
    );
    let from_sibling = service.handle(&offer, sibling.store.device_id()).unwrap();
    assert!(
        matches!(from_sibling, Response::Stored { accepted: true }),
        "a host at pledge 0 refused its own account's log from a member: a delete made on the phone never reaches it ({from_sibling:?})"
    );
}

/// A computer that lends nothing has its owner's files all the same: those of a
/// phone it cannot dial came as names alone (Nicolas, 2026-12-26). One with a
/// limit takes up to it, and what came is kept once. Sabotages: ask the pledge
/// of a sibling; do not look at the limit; keep it in the vault too.
#[test]
fn red_team_a_machine_that_lends_nothing_takes_its_own_accounts_files_once() {
    let host = node(&alice(), 43);
    let (phone, stranger) = (
        node(&alice(), 44),
        node(&MasterSecret::from_bytes([0xC8; 32]), 45),
    );
    for (name, seed) in [("one.jpg", 1), ("two.jpg", 2)] {
        phone.store.write_file(name, &vec![seed; 50_000]).unwrap();
    }
    let envelope = phone.store.flush_segment().unwrap().unwrap();
    let sibling = phone.store.device_id();
    host.store.admit_member(&sibling, false).unwrap();
    let chunks: Vec<_> = phone
        .store
        .entries()
        .unwrap()
        .into_iter()
        .flat_map(|(_, entry)| entry.chunks)
        .collect();
    assert_eq!(chunks.len(), 2, "one chunk a file");
    let offer = |chunk: &itsanas_crypto::ChunkId| Request::StoreChunk {
        owner: host.store.owner(),
        address: *chunk,
        sealed: phone.store.blobs().get(chunk).unwrap().unwrap(),
    };
    let takes = |service: &PeerService<'_>, chunk, from| {
        let answer = service.handle(&offer(chunk), from).unwrap();
        matches!(answer, Response::Stored { .. })
    };
    let service = PeerService::new(&host.store, &host.vault, Pledge::NONE);
    assert!(!takes(&service, &chunks[0], stranger.store.device_id()));
    let limited =
        PeerService::new(&host.store, &host.vault, Pledge::NONE).keeping_of_its_own(Some(60_000));
    assert!(takes(&limited, &chunks[0], sibling));
    assert!(!takes(&limited, &chunks[1], sibling), "past what it keeps");
    assert!(
        takes(&service, &chunks[1], sibling),
        "it lends nothing, and refused its owner's file"
    );

    let log = Request::StoreSegment {
        envelope: Box::new(envelope),
    };
    service.handle(&log, sibling).unwrap();
    crate::session::drain_vault(&host.store, &host.vault).unwrap();
    assert_eq!(
        host.store.read_file("one.jpg").unwrap().unwrap(),
        vec![1; 50_000]
    );
    assert_eq!(
        host.store.read_file("two.jpg").unwrap().unwrap(),
        vec![2; 50_000]
    );
    assert_eq!(host.vault.chunks_for(host.store.owner()).unwrap(), []);
    let ask = Request::Chunk {
        owner: host.store.owner(),
        address: chunks[0],
    };
    let served = super::service(&host).handle_from_test(&ask).unwrap();
    assert!(matches!(served, Response::Chunk(Some(_))), "{served:?}");
}

/// A copy here that no longer reads is not the one to count on: the good one a
/// sibling sent stays. Sabotage: ask whether it is there, and not look at it.
#[test]
fn red_team_a_good_copy_is_not_let_go_of_for_a_damaged_one() {
    let (host, phone) = (node(&alice(), 46), node(&alice(), 47));
    let sibling = phone.store.device_id();
    host.store.admit_member(&sibling, false).unwrap();
    let service = PeerService::new(&host.store, &host.vault, Pledge::NONE);
    let mine = host.store.owner();
    let sends = |name: &str, seed: u8| {
        phone.store.write_file(name, &vec![seed; 50_000]).unwrap();
        let envelope = Box::new(phone.store.flush_segment().unwrap().unwrap());
        let chunk = phone.store.stat(name).unwrap().unwrap().chunks[0];
        let sealed = phone.store.blobs().get(&chunk).unwrap().unwrap();
        host.vault.put_chunk(mine, &chunk, &sealed).unwrap();
        let log = Request::StoreSegment { envelope };
        service.handle(&log, sibling).unwrap();
        (chunk, sealed)
    };
    let (chunk, sealed) = sends("one.jpg", 1);
    crate::session::drain_vault(&host.store, &host.vault).unwrap();
    assert_eq!(host.vault.get_chunk(mine, &chunk).unwrap(), None);
    // The disk spoils the one kept; a sibling sends a good one again.
    host.store.blobs().damage(&chunk).unwrap();
    // Its name still reads, over bytes that no longer do.
    assert!(!host.store.has_chunk(&chunk));
    host.store.blobs().put(&chunk, &sealed[1..]).unwrap();
    assert!(host.store.has_chunk(&chunk));
    host.vault.put_chunk(mine, &chunk, &sealed).unwrap();
    sends("two.jpg", 2);
    crate::session::drain_vault(&host.store, &host.vault).unwrap();
    assert_eq!(host.vault.get_chunk(mine, &chunk).unwrap(), Some(sealed));
}

/// What this account's own machines keep here is no room taken from those it is
/// lent to. Sabotage: count it in the pledge.
#[test]
fn red_team_ones_own_files_take_no_room_from_guests() {
    let host = node(&alice(), 48);
    let guest = UserKeys::derive(&MasterSecret::from_bytes([0xC9; 32]));
    let owner = host.store.owner();
    let own = itsanas_crypto::ChunkId::from_bytes([1; 32]);
    host.vault.put_chunk(owner, &own, &vec![1; 90_000]).unwrap();
    let pledge = Pledge::bytes(100_000);
    let service = PeerService::new(&host.store, &host.vault, pledge);
    let takes = |byte: u8, len: usize| {
        let request = Request::StoreChunk {
            owner: guest.user_id(),
            address: itsanas_crypto::ChunkId::from_bytes([byte; 32]),
            sealed: vec![byte; len],
        };
        let answer = service.handle_from_test(&request).unwrap();
        matches!(answer, Response::Stored { .. })
    };
    assert!(takes(2, 60_000), "the room lent is taken by its owner");
    assert!(!takes(3, 60_000), "past the pledge");
}

/// A signed segment of `guest`'s whose sealed body is about `bytes` long.
fn large_segment(
    guest: &UserKeys,
    device: &DeviceKeys,
    previous: Option<itsanas_crypto::ObjectId>,
    sequence: u64,
    bytes: usize,
) -> itsanas_store::SegmentEnvelope {
    let entry = itsanas_store::LogEntry {
        sequence,
        recorded_unix: 1_700_000_000,
        operation: itsanas_store::Operation::Remove {
            path: "x".repeat(bytes),
            version: itsanas_store::VersionVector::new(),
        },
    };
    itsanas_store::SegmentEnvelope::create(
        guest.oplog_root(),
        guest.user_id(),
        device,
        previous,
        vec![entry],
    )
    .expect("segment")
}

#[test]
fn red_team_a_page_of_large_segments_still_fits_one_frame() {
    // THE ATTACK, by a device that may push to this host: segments of
    // several MiB each, then `Segments { limit: 256 }` on a few
    // connections. Counted only by number, the host decoded every one
    // into one answer (2 GiB at 8 MiB each), which the framing then
    // refused to send: the chain could never be fetched by anybody.
    // Sabotage: give `segments_page` `usize::MAX` in `segments`.
    let host = node(&alice(), 60);
    let guest = UserKeys::derive(&MasterSecret::from_bytes([0xC9; 32]));
    let device = DeviceKeys::from_seed(&SecretBytes::new([61; 32]));
    let mut previous = None;
    for sequence in 1..=3 {
        let envelope = large_segment(&guest, &device, previous, sequence, 3 << 20);
        host.vault.put_segment(&envelope).expect("stored");
        previous = Some(envelope.segment_id);
    }

    let mut fetched = Vec::new();
    let mut after = None;
    loop {
        let response = service(&host)
            .handle_from_test(&Request::Segments {
                owner: guest.user_id(),
                device: device.device_id(),
                after,
                limit: MAX_SEGMENTS_PER_REQUEST,
            })
            .unwrap();
        assert!(
            crate::wire::encode(&response).is_ok(),
            "a page of segments was assembled that no frame can carry"
        );
        let Response::Segments(page) = response else {
            panic!("expected segments, got {response:?}");
        };
        let Some(last) = page.last() else { break };
        assert!(
            page.len() <= 2,
            "{} segments of 3 MiB in one page",
            page.len()
        );
        after = Some(last.segment_id);
        fetched.extend(page);
    }
    assert_eq!(fetched.len(), 3, "byte-capped pages lost part of the chain");
}

#[test]
fn red_team_an_oversized_segment_is_refused_before_storing() {
    // A sealed body that leaves no room in a frame for the envelope can
    // never be served back; refused for the price of the parse.
    // Sabotage: drop the `StoreSegment` arm in `is_acceptable`.
    let host = node(&alice(), 62);
    let guest = UserKeys::derive(&MasterSecret::from_bytes([0xCA; 32]));
    let device = DeviceKeys::from_seed(&SecretBytes::new([63; 32]));
    let envelope = large_segment(&guest, &device, None, 1, crate::protocol::MAX_SEGMENT_BYTES);
    let response = service(&host)
        .handle(
            &Request::StoreSegment {
                envelope: Box::new(envelope),
            },
            device.device_id(),
        )
        .unwrap();
    assert_eq!(response, Response::Refused("malformed request".to_owned()));
    assert!(
        host.vault.heads_for(guest.user_id()).unwrap().is_empty(),
        "an oversized segment was stored"
    );
}

#[test]
fn a_forged_segment_is_refused_rather_than_stored() {
    let host = node(&alice(), 11);
    let guest_master = MasterSecret::from_bytes([0xC4; 32]);
    let guest = node(&guest_master, 12);

    guest.store.write_file("theirs.txt", b"content").unwrap();
    let mut envelope = guest.store.flush_segment().unwrap().unwrap();
    envelope.sealed_body[0] ^= 0xFF;

    let response = service(&host)
        .handle_from_test(&Request::StoreSegment {
            envelope: Box::new(envelope),
        })
        .unwrap();

    assert!(
        matches!(response, Response::Refused(_)),
        "a host accepted a segment with a broken signature"
    );
}

#[test]
fn a_segment_already_held_is_answered_not_stored() {
    // `accepted` has to be what happened, not what the call returned. The
    // handler mapped `Ok(_)` to `accepted: true`, so re-offering the tip --
    // which stores nothing, and which every push used to do on every round
    // -- was reported as a segment moved. Downstream, `changed_anything()`
    // was true on every idle round for ever, and the daemon printed a line
    // every five minutes on a fleet where nothing was happening.
    //
    // Found by reading three machines' logs, not by a test. The push side
    // no longer re-offers, so this is the only place that keeps the answer
    // honest for any other caller.
    let node = node(&alice(), 25);
    node.store.write_file("notes.txt", b"content").unwrap();
    let envelope = node
        .store
        .flush_segment()
        .unwrap()
        .expect("a written file produces a segment");

    let service = service(&node);
    let request = Request::StoreSegment {
        envelope: Box::new(envelope),
    };

    match service.handle_from_test(&request).unwrap() {
        Response::Stored { accepted } => assert!(accepted, "the first offer was not stored"),
        other => panic!("expected stored, got {other:?}"),
    }

    match service.handle_from_test(&request).unwrap() {
        Response::Stored { accepted } => assert!(
            !accepted,
            "a segment the vault already held was reported as stored"
        ),
        other => panic!("expected stored, got {other:?}"),
    }
}
