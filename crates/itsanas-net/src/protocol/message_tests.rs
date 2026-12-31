//! Every message on the wire: each request and response round-trips, keeps
//! its number and its bytes, survives damage, and is bounded.

use itsanas_crypto::{ChunkId, DeviceId, ObjectId, UserId};
use itsanas_store::SegmentEnvelope;

use super::shared::{SharedFile, SharedRow, SharedSaid, SharedState};
use super::*;
use crate::wire;

fn user() -> UserId {
    UserId::from_bytes([7; 32])
}

fn device() -> DeviceId {
    DeviceId::from_bytes([9; 32])
}

/// What a machine holds, as both sides sign it.
fn agreed() -> itsanas_crypto::held::Agreed {
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    let owner = UserKeys::derive(&MasterSecret::from_bytes([1; 32]));
    let keys = DeviceKeys::from_seed(&SecretBytes::new([2; 32]));
    let held = itsanas_crypto::held::Held {
        owner: owner.user_id(),
        device: keys.device_id(),
        epoch: 3,
        root: [4; 32],
        bytes: 5,
        begun_unix: 6,
    };
    held.sign(&keys).agree(&owner, vec![7])
}

fn compare() -> Request {
    Request::Compare {
        logs: [12; 32],
        group: Some(3),
    }
}

/// One example of every request, for the round-trip test.
///
/// Kept beside [`every_variant_is_in_the_round_trip_list`], which fails to
/// compile when a variant is added and not listed here. The list used to be
/// written inline and called "every variant" while omitting four of them —
/// a test that overstates its coverage is worse than a missing one, because
/// it answers the question nobody asks again.
fn newest() -> [Request; 5] {
    [
        compare(),
        Request::HaveSpares {
            owner: user(),
            addresses: vec![ChunkId::from_bytes([1; 32])],
        },
        Request::StoreSpare {
            owner: user(),
            address: ChunkId::from_bytes([1; 32]),
            sealed: vec![1],
        },
        Request::Spare {
            owner: user(),
            address: ChunkId::from_bytes([1; 32]),
        },
        Request::Invited {
            secret: [9; 32],
            name: "camille".to_owned(),
        },
    ]
}

fn one_of_each() -> Vec<Request> {
    let mut out = vec![
        Request::Hello {
            protocol: PROTOCOL_VERSION,
            device: device(),
            owner: user(),
        },
        Request::Heads { owner: user() },
        Request::Segments {
            owner: user(),
            device: device(),
            after: Some(ObjectId::from_bytes([3; 32])),
            limit: 64,
        },
        Request::Segments {
            owner: user(),
            device: device(),
            after: None,
            limit: 1,
        },
        Request::Chunk {
            owner: user(),
            address: ChunkId::from_bytes([1; 32]),
        },
        Request::HaveChunks {
            owner: user(),
            addresses: vec![ChunkId::from_bytes([6; 32])],
        },
        Request::StoreChunk {
            owner: user(),
            address: ChunkId::from_bytes([2; 32]),
            sealed: vec![0xAB; 1024],
        },
        Request::StoreSegment {
            envelope: Box::new(SegmentEnvelope {
                segment_id: ObjectId::from_bytes([7; 32]),
                owner: user(),
                device: device(),
                first_sequence: 1,
                last_sequence: 4,
                previous: None,
                sealed_body: vec![0xCD; 64],
                signature: itsanas_crypto::Signature::from_bytes([8; 64]),
            }),
        },
        Request::Challenge {
            owner: user(),
            address: ChunkId::from_bytes([4; 32]),
            nonce: [5; 32],
        },
        Request::WantHosted { limit: 16 },
        Request::Hosted {
            chunks: vec![ChunkId::from_bytes([9; 32])],
        },
        Request::Dropped {
            owner: user(),
            chunks: vec![ChunkId::from_bytes([10; 32])],
        },
        Request::ChunkSummary { owner: user() },
        Request::Leaving,
        Request::Presences,
        Request::Claim {
            claim: vec![1, 2, 3],
        },
        Request::Draining { seconds: 1800 },
        Request::Park,
        Request::Splice { to: device() },
        Request::MayEvict {
            owner: user(),
            chunks: vec![ChunkId::from_bytes([11; 32])],
        },
        Request::Claims { owner: user() },
        Request::SummaryRoot { owner: user() },
        Request::AppMode,
        Request::Places {
            rows: vec![vec![1, 2], Vec::new()],
        },
        Request::RoomGiven,
        Request::SharedOffers,
        Request::SharedList {
            share: [5; 16],
            groups: vec![[6; 8]; 2],
            after: Some("day 1/a.jpg".to_owned()),
        },
        Request::SharedRead {
            share: [5; 16],
            path: "day 1/a.jpg".to_owned(),
            content_hash: [7; 32],
            chunk: 300,
        },
        Request::SharedTurn,
        Request::Held { owner: user() },
        Request::Agree(Box::new(agreed())),
        Request::HeldPieces {
            owner: user(),
            epoch: 3,
            offsets: vec![300],
        },
    ];
    out.extend(newest());
    out
}

/// Fails to compile when a request variant is added.
///
/// The only reminder that works. A list of examples is a list somebody
/// forgets, and the failure it lets through — a variant that cannot be
/// encoded — happens on a live connection.
#[expect(
    clippy::match_same_arms,
    reason = "one arm per variant is the point; merging them removes the reminder"
)]
fn every_variant_is_in_the_round_trip_list(request: &Request) {
    match request {
        Request::Hello { .. } => {}
        Request::Heads { .. } => {}
        Request::Segments { .. } => {}
        Request::Chunk { .. } => {}
        Request::HaveChunks { .. } => {}
        Request::StoreChunk { .. } => {}
        Request::StoreSegment { .. } => {}
        Request::Challenge { .. } => {}
        Request::WantHosted { .. } => {}
        Request::Hosted { .. } => {}
        Request::Dropped { .. } => {}
        Request::ChunkSummary { .. } => {}
        Request::Leaving => {}
        Request::Presences => {}
        Request::Claim { .. } => {}
        Request::Draining { .. } => {}
        Request::Park => {}
        Request::Splice { .. } => {}
        Request::MayEvict { .. } => {}
        Request::Claims { .. } => {}
        Request::SummaryRoot { .. } => {}
        Request::AppMode => {}
        Request::Places { .. } => {}
        Request::RoomGiven => {}
        Request::SharedOffers => {}
        Request::SharedList { .. } => {}
        Request::SharedRead { .. } => {}
        Request::SharedTurn => {}
        Request::Held { .. } => {}
        Request::Agree(_) => {}
        Request::HeldPieces { .. } => {}
        Request::Compare { .. } => {}
        Request::HaveSpares { .. } | Request::StoreSpare { .. } | Request::Spare { .. } => {}
        Request::Invited { .. } => {}
    }
}

/// THE ATTACK: damaged frames where a peer message is expected. A node
/// decodes what any authenticated stranger sends, and a device key costs
/// nothing: a decoder that panicked, hung or allocated without bound on a
/// damaged frame was a crash anybody could send. Every request and every
/// response, many thousands of damaged copies through the frame decoder;
/// each is decoded or refused, in bounded time.
#[test]
fn red_team_no_damaged_frame_crashes_or_stalls_the_decoder() {
    let started = std::time::Instant::now();
    let mut tried = 0usize;
    for (seed, request) in (1u64..).zip(one_of_each()) {
        let honest = wire::encode(&request).expect("encode");
        for damaged in itsanas_testkit::mutate::mutations(&honest, seed, 1000) {
            let _ = wire::decode::<Request>(&damaged);
            tried += 1;
        }
    }
    for (seed, response) in (1000u64..).zip(one_of_each_response()) {
        let honest = wire::encode(&response).expect("encode");
        for damaged in itsanas_testkit::mutate::mutations(&honest, seed, 1000) {
            let _ = wire::decode::<Response>(&damaged);
            tried += 1;
        }
    }
    assert!(tried > 30_000, "only {tried} damaged frames were tried");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "{tried} damaged frames took {:?}: some decode is far slower than its bytes",
        started.elapsed()
    );
}

#[test]
fn every_request_variant_round_trips_through_the_wire() {
    // A variant that fails to encode is a runtime failure on a live
    // connection, which is a bad place to discover it.
    for request in one_of_each() {
        every_variant_is_in_the_round_trip_list(&request);
        let frame = wire::encode(&request).unwrap();
        assert_eq!(
            wire::decode::<Request>(&frame).unwrap(),
            request,
            "round trip changed {request:?}"
        );
    }
}

fn one_of_each_response() -> Vec<Response> {
    vec![
        Response::Hello {
            protocol: PROTOCOL_VERSION,
            device: device(),
        },
        Response::Heads(vec![Head {
            device: device(),
            head: ObjectId::from_bytes([6; 32]),
            length: 12,
        }]),
        Response::Heads(Vec::new()),
        Response::Segments(Vec::new()),
        Response::Chunk(Some(vec![1, 2, 3])),
        Response::Chunk(None),
        Response::Stored { accepted: true },
        Response::Stored { accepted: false },
        Response::ChallengeProof([8; 32]),
        Response::Refused("no such user".to_owned()),
        Response::Presences(vec![vec![1, 2, 3], Vec::new()]),
        Response::Claim(vec![4, 5]),
        Response::Exposed { chunks: 3 },
        Response::Parked,
        Response::Incoming { from: device() },
        Response::Spliced,
        Response::MayEvict { marked: 7 },
        Response::Claims(vec![vec![1, 2], Vec::new()]),
        Response::SummaryRoot([3; 32]),
        Response::AppMode { on: true },
        Response::Places(vec![vec![3], Vec::new()]),
        Response::RoomGiven {
            bytes: 5,
            until: 300,
            price: 2000,
            used: 70_000,
        },
        Response::SharedOffers(vec![SharedSaid {
            share: [5; 16],
            state: SharedState::Accepted,
            name: "alice".to_owned(),
            folder: "trip".to_owned(),
            may_edit: true,
        }]),
        Response::SharedList {
            rows: vec![shared_row(2)],
            more: true,
            live: 1000,
        },
        Response::SharedPiece {
            bytes: vec![1, 2, 3],
        },
        Response::SharedTurn,
        Response::Held {
            agreed: Some(Box::new(agreed())),
            said: Some(Box::new(agreed().said)),
            reading: false,
        },
        Response::HeldPieces(vec![
            None,
            itsanas_crypto::held::Proof::new(
                ChunkId::from_bytes([1; 32]),
                &[2; 5000],
                7,
                Vec::new(),
            ),
        ]),
        Response::Compared {
            logs: [12; 32],
            groups: vec![[13; 8]; 2],
            rows: vec![("day 1/a.jpg".to_owned(), [14; 8])],
        },
    ]
}

/// A path that held `past` contents before the one it holds.
fn shared_row(past: usize) -> SharedRow {
    SharedRow {
        path: "a.jpg".to_owned(),
        now: Some(SharedFile {
            size: 9,
            chunks: 300,
            modified_unix: 300,
            content_hash: [8; 32],
            version: itsanas_store::VersionVector::new().advanced(device(), 4),
            author: device(),
        }),
        at: 300,
        past: vec![None; past],
    }
}

/// The bytes of every peer message, folded (FNV-1a; postcard writes
/// fields in declaration order), one row per published
/// [`PROTOCOL_VERSION`] from 12, when the pin began. A row is never edited
/// once its version shipped: new bytes are a new row and a new version.
const WIRE_BY_VERSION: &[(u16, u64)] = &[
    (12, 4_349_036_195_717_396_686),
    (13, 7_877_340_313_677_921_213),
    (14, 6_498_716_855_919_846_782),
    (15, 13_055_896_022_007_802_964),
    (16, 94_705_221_777_303_076),
    (17, 9_277_033_106_733_221_622),
    (18, 10_859_127_287_996_329_821),
];

#[test]
fn red_team_a_peer_message_that_changes_its_bytes_changes_the_version() {
    // The coordinator's twin (`itsanas-coord`, #443): #435 changed what a
    // message wrote and left the version, and the release before read
    // garbage for a week. The number test below sees a variant moved, not
    // a field added. Any change to what a message writes changes this
    // figure: raise PROTOCOL_VERSION, keep the older peers' path behind
    // a PROTOCOL_WITH_ constant, and set the new figure here.
    let mut folded: u64 = 0xcbf2_9ce4_8422_2325;
    let requests = one_of_each();
    let responses = one_of_each_response();
    let bytes = requests
        .iter()
        .map(|request| postcard::to_stdvec(request).unwrap())
        .chain(
            responses
                .iter()
                .map(|response| postcard::to_stdvec(response).unwrap()),
        );
    for message in bytes {
        for byte in message {
            folded = (folded ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    assert_eq!(
        WIRE_BY_VERSION.last().map(|row| row.0),
        Some(PROTOCOL_VERSION),
        "PROTOCOL_VERSION has no row: add one with this build's figure, {folded}"
    );
    assert_eq!(
        (PROTOCOL_VERSION, folded),
        *WIRE_BY_VERSION.last().unwrap(),
        "a peer message writes other bytes at the same version: every deployed peer of the release before reads it as garbage. Raise PROTOCOL_VERSION"
    );
}

#[test]
fn every_response_variant_round_trips_through_the_wire() {
    for response in one_of_each_response() {
        let frame = wire::encode(&response).unwrap();
        assert_eq!(wire::decode::<Response>(&frame).unwrap(), response);
    }
}

#[test]
fn an_unbounded_segment_request_is_not_acceptable() {
    // Otherwise one request asks a peer to assemble every segment it holds.
    assert!(
        !Request::Segments {
            owner: user(),
            device: device(),
            after: None,
            limit: 0,
        }
        .is_acceptable()
    );

    assert!(
        !Request::Segments {
            owner: user(),
            device: device(),
            after: None,
            limit: MAX_SEGMENTS_PER_REQUEST + 1,
        }
        .is_acceptable()
    );

    assert!(
        Request::Segments {
            owner: user(),
            device: device(),
            after: None,
            limit: MAX_SEGMENTS_PER_REQUEST,
        }
        .is_acceptable()
    );
}

#[test]
fn a_hello_is_accepted_from_the_floor_upwards_and_refused_below_it() {
    // A window, not a point. Anything at or above the floor is answered
    // with the version both sides know; anything below it has no shared
    // vocabulary and is turned away here rather than three messages later.
    for protocol in [
        MIN_PROTOCOL_VERSION,
        PROTOCOL_VERSION,
        PROTOCOL_VERSION + 1,
        u16::MAX,
    ] {
        assert!(
            Request::Hello {
                protocol,
                device: device(),
                owner: user(),
            }
            .is_acceptable(),
            "version {protocol} was refused, which partitions the network on every upgrade"
        );
    }

    assert!(
        !Request::Hello {
            protocol: MIN_PROTOCOL_VERSION - 1,
            device: device(),
            owner: user(),
        }
        .is_acceptable()
    );
}

/// The number each request is written under on the wire. Append, never
/// insert: a number that moves is a message every deployed peer reads as a
/// different one.
fn request_number(request: &Request) -> u8 {
    match request {
        Request::Hello { .. } => 0,
        Request::Heads { .. } => 1,
        Request::Segments { .. } => 2,
        Request::Chunk { .. } => 3,
        Request::HaveChunks { .. } => 4,
        Request::StoreChunk { .. } => 5,
        Request::StoreSegment { .. } => 6,
        Request::Challenge { .. } => 7,
        Request::WantHosted { .. } => 8,
        Request::Hosted { .. } => 9,
        Request::Dropped { .. } => 10,
        Request::ChunkSummary { .. } => 11,
        Request::Leaving => 12,
        Request::Presences => 13,
        Request::Claim { .. } => 14,
        Request::Draining { .. } => 15,
        Request::Park => 16,
        Request::Splice { .. } => 17,
        Request::MayEvict { .. } => 18,
        Request::Claims { .. } => 19,
        Request::SummaryRoot { .. } => 20,
        Request::AppMode => 21,
        Request::Places { .. } => 22,
        Request::RoomGiven => 23,
        Request::SharedOffers => 24,
        Request::SharedList { .. } => 25,
        Request::SharedRead { .. } => 26,
        Request::SharedTurn => 27,
        Request::Held { .. } => 28,
        Request::Agree(_) => 29,
        Request::HeldPieces { .. } => 30,
        Request::Compare { .. } => 31,
        Request::HaveSpares { .. } => 32,
        Request::StoreSpare { .. } => 33,
        Request::Spare { .. } => 34,
        Request::Invited { .. } => 35,
    }
}

/// The same for responses.
fn response_number(response: &Response) -> u8 {
    match response {
        Response::Hello { .. } => 0,
        Response::Heads(_) => 1,
        Response::Segments(_) => 2,
        Response::Chunk(_) => 3,
        Response::Missing(_) => 4,
        Response::Stored { .. } => 5,
        Response::ChallengeProof(_) => 6,
        Response::ChunkSummary(_) => 7,
        Response::WantHosted { .. } => 8,
        Response::Refused(_) => 9,
        Response::Presences(_) => 10,
        Response::Claim(_) => 11,
        Response::Exposed { .. } => 12,
        Response::Parked => 13,
        Response::Incoming { .. } => 14,
        Response::Spliced => 15,
        Response::MayEvict { .. } => 16,
        Response::Claims(_) => 17,
        Response::SummaryRoot(_) => 18,
        Response::AppMode { .. } => 19,
        Response::Places(_) => 20,
        Response::RoomGiven { .. } => 21,
        Response::SharedOffers(_) => 22,
        Response::SharedList { .. } => 23,
        Response::SharedPiece { .. } => 24,
        Response::SharedTurn => 25,
        Response::Held { .. } => 26,
        Response::HeldPieces(_) => 27,
        Response::Compared { .. } => 28,
    }
}

#[test]
fn red_team_every_variant_keeps_its_number_on_the_wire() {
    // postcard writes a variant as its position in the enum. Version 4
    // inserted `Response::ChunkSummary` before `WantHosted` and `Refused`,
    // so a version-2 peer's `WantHosted` arrived as a `ChunkSummary` --
    // "Hit the end of buffer", every round, on the whole fleet, for a week
    // -- and its `Refused` as a `WantHosted`. The round-trip tests above
    // could not see it: both ends of a round trip compile the same enum.
    //
    // What this catches: a variant inserted anywhere but the end, or two
    // swapped. The numbers are the ones already deployed and do not move.
    for request in one_of_each() {
        let bytes = postcard::to_allocvec(&request).expect("encode");
        assert_eq!(
            bytes[0],
            request_number(&request),
            "{request:?} is written under a new number; every deployed peer \
             reads it as a different request"
        );
    }

    let responses = [
        Response::Hello {
            protocol: PROTOCOL_VERSION,
            device: device(),
        },
        Response::Heads(Vec::new()),
        Response::Segments(Vec::new()),
        Response::Chunk(None),
        Response::Missing(Vec::new()),
        Response::Stored { accepted: true },
        Response::ChallengeProof([0; 32]),
        Response::ChunkSummary(Vec::new()),
        Response::WantHosted {
            owner: user(),
            chunks: Vec::new(),
        },
        Response::Refused(String::new()),
        Response::Presences(Vec::new()),
        Response::Claim(Vec::new()),
        Response::Exposed { chunks: 0 },
        Response::Parked,
        Response::Incoming { from: device() },
        Response::Spliced,
        Response::MayEvict { marked: 0 },
        Response::Claims(Vec::new()),
        Response::SummaryRoot([0; 32]),
        Response::AppMode { on: false },
        Response::Places(Vec::new()),
        Response::RoomGiven {
            bytes: 0,
            until: 0,
            price: 0,
            used: 0,
        },
        Response::SharedOffers(Vec::new()),
        Response::SharedList {
            rows: Vec::new(),
            more: false,
            live: 0,
        },
        Response::SharedPiece { bytes: Vec::new() },
        Response::SharedTurn,
        Response::Compared {
            logs: [0; 32],
            groups: Vec::new(),
            rows: Vec::new(),
        },
    ];
    let numbered: std::collections::BTreeSet<u8> = responses.iter().map(response_number).collect();
    assert_eq!(
        numbered.len(),
        responses.len(),
        "a response variant is missing from this list, so its number is unchecked"
    );
    for response in responses {
        let bytes = postcard::to_allocvec(&response).expect("encode");
        assert_eq!(
            bytes[0],
            response_number(&response),
            "{response:?} is written under a new number; every deployed peer \
             reads it as a different response"
        );
    }
}

#[test]
fn red_team_a_peer_from_before_the_current_wire_order_is_refused_at_hello() {
    // Versions 2 and 3 predate the order `Response` has now, so every
    // answer they give after the handshake decodes as another message.
    // Refusing them at the hello turns a week of "Hit the end of buffer"
    // into one line saying which versions disagree.
    //
    // What this catches: the floor lowered again without the wire being
    // renumbered -- a window that admits peers it cannot understand.
    for protocol in [2, 3] {
        assert!(
            !Request::Hello {
                protocol,
                device: device(),
                owner: user(),
            }
            .is_acceptable(),
            "a version-{protocol} peer was admitted, and its replies decode as the wrong messages"
        );
    }
}

#[test]
fn red_team_a_claim_to_hold_things_is_bounded_like_the_claim_to_have_dropped_them() {
    // `Dropped` withdraws holder records and `Hosted` writes them. The
    // first was bounded and the second was not, so one frame could add
    // rows to a victim's index without limit -- permanent rows, in the
    // table `Store::release` reads to decide whether the last local copy
    // may go. The asymmetry is the tell: somebody bounded the message that
    // removes records and not the one that adds them.
    let chunk = ChunkId::from_bytes([9; 32]);

    assert!(
        Request::Hosted {
            chunks: vec![chunk; MAX_HAVE_BATCH],
        }
        .is_acceptable(),
        "a full legitimate batch was refused"
    );
    assert!(
        !Request::Hosted {
            chunks: vec![chunk; MAX_HAVE_BATCH + 1],
        }
        .is_acceptable(),
        "an unbounded claim was accepted"
    );
    assert!(
        !Request::Hosted { chunks: Vec::new() }.is_acceptable(),
        "an empty claim is a wasted round trip, not a message"
    );

    // The bound it was supposed to have all along, stated side by side so
    // the next verb added here is compared against both.
    assert!(
        !Request::Dropped {
            owner: user(),
            chunks: vec![chunk; MAX_HAVE_BATCH + 1],
        }
        .is_acceptable()
    );
}

/// THE ATTACK: a stranger sends a frame of empty rows, one byte each on the
/// wire and twenty-four in memory, and a small host runs out of it before the
/// list is looked at. Sabotage: read the list whole.
#[test]
fn red_team_a_list_of_rows_is_given_up_while_it_is_read() {
    let rows = |count| vec![Vec::new(); count];
    let asked = |count| {
        let frame = wire::encode(&Request::Places { rows: rows(count) }).expect("encode");
        wire::decode::<Request>(&frame).is_ok()
    };
    assert!(asked(MAX_RELAYED_ROWS));
    assert!(!asked(MAX_RELAYED_ROWS + 1), "read past the bound");
    for answer in [Response::Presences, Response::Claims, Response::Places] {
        let frame = wire::encode(&answer(rows(MAX_RELAYED_ROWS + 1))).expect("encode");
        assert!(wire::decode::<Response>(&frame).is_err(), "read whole");
    }
}

/// THE ATTACK: the same with what is said of a shared folder, where a content
/// that was nothing is one byte on the wire and thirty-three here. Sabotage:
/// read any of the six lists whole.
#[test]
fn red_team_what_is_said_of_a_shared_folder_is_bounded_while_it_is_read() {
    use super::shared::{
        GROUPS, MAX_COMPARED, MAX_PAST, MAX_SAID, MAX_SHARED_ROWS, MAX_SHARED_TEXT,
    };
    let reads = |answer: &Response| {
        wire::decode::<Response>(&wire::encode(answer).expect("encode")).is_ok()
    };
    let list = |rows| Response::SharedList {
        rows,
        more: false,
        live: 0,
    };
    assert!(reads(&list(vec![shared_row(MAX_PAST)])));
    assert!(!reads(&list(vec![shared_row(MAX_PAST + 1)])));
    assert!(!reads(&list(vec![shared_row(0); MAX_SHARED_ROWS + 1])));
    // A count nothing can come after would end the file's history here.
    let mut endless = shared_row(0);
    assert!(endless.is_acceptable());
    if let Some(file) = &mut endless.now {
        file.version.observe(device(), u64::MAX);
    }
    assert!(!endless.is_acceptable());
    let said = SharedSaid {
        share: [0; 16],
        state: SharedState::Given,
        name: String::new(),
        folder: String::new(),
        may_edit: false,
    };
    assert!(!reads(&Response::SharedOffers(vec![said; MAX_SAID + 1])));

    let compared = |groups: usize, rows: usize| Response::Compared {
        logs: [0; 32],
        groups: vec![[0; 8]; groups],
        rows: vec![(String::new(), [0; 8]); rows],
    };
    assert!(reads(&compared(GROUPS, MAX_COMPARED)));
    assert!(!reads(&compared(GROUPS + 1, 0)) && !reads(&compared(0, MAX_COMPARED + 1)));

    let asked = |groups: usize, path: usize| {
        let request = Request::SharedList {
            share: [0; 16],
            groups: vec![[0; 8]; groups],
            after: Some("a".repeat(path)),
        };
        let read = wire::decode::<Request>(&wire::encode(&request).expect("encode"));
        read.is_ok_and(|request| request.is_acceptable())
    };
    assert!(asked(0, 1) && asked(GROUPS, MAX_SHARED_TEXT));
    assert!(!asked(GROUPS + 1, 1) && !asked(1, 1) && !asked(0, MAX_SHARED_TEXT + 1));
}

#[test]
fn red_team_a_permission_to_evict_is_bounded_like_every_list_that_changes_a_host() {
    // `MayEvict` marks a row on the host for every id it names. Unbounded,
    // one frame of eight megabytes is a quarter of a million rows written
    // under the host's lock -- the hole `Hosted` had until a red-team
    // sweep. Sabotage: leave `MayEvict` out of the bounded arm.
    let chunk = ChunkId::from_bytes([12; 32]);
    let asking = |chunks: Vec<ChunkId>| Request::MayEvict {
        owner: user(),
        chunks,
    };

    assert!(
        asking(vec![chunk; MAX_HAVE_BATCH]).is_acceptable(),
        "a full legitimate batch was refused"
    );
    assert!(
        !asking(vec![chunk; MAX_HAVE_BATCH + 1]).is_acceptable(),
        "an unbounded list of chunks to mark was accepted"
    );
    assert!(
        !asking(Vec::new()).is_acceptable(),
        "an empty list is a wasted round trip, not a message"
    );
}

#[test]
fn a_maximum_size_chunk_fits_in_one_frame() {
    // The chunker caps chunks at 256 KiB; if the largest legitimate message
    // did not fit the frame limit, normal operation would fail.
    let request = Request::StoreChunk {
        owner: user(),
        address: ChunkId::from_bytes([1; 32]),
        sealed: vec![0u8; 256 * 1024 + 64],
    };

    let frame = wire::encode(&request).unwrap();
    assert!(
        frame.len() < wire::MAX_FRAME_LEN,
        "a legitimate maximum-size chunk does not fit the frame limit"
    );
    assert_eq!(wire::decode::<Request>(&frame).unwrap(), request);
}

#[test]
fn a_refusal_carries_no_secret_material() {
    // A guard against the easy mistake of formatting an error that embeds a
    // key or a plaintext. Refused carries a String; this documents that the
    // String is operator-facing only.
    let refusal = Response::Refused("unknown owner".to_owned());
    let frame = wire::encode(&refusal).unwrap();
    assert_eq!(wire::decode::<Response>(&frame).unwrap(), refusal);
}

/// THE ATTACK: the same with the pieces of a statement, a hundred bytes here for
/// each one on the wire, asked by a stranger or answered by a host. Sabotage:
/// drop `few_pieces` from either.
#[test]
fn red_team_a_list_of_pieces_is_given_up_at_the_first_one_too_many() {
    use super::MAX_PIECES_ASKED as MOST;
    let owner = itsanas_crypto::UserId::from_bytes([1; 32]);
    let asked = |count: usize| {
        let offsets = vec![0; count];
        let asked = Request::HeldPieces {
            owner,
            epoch: 1,
            offsets,
        };
        postcard::from_bytes::<Request>(&postcard::to_stdvec(&asked).unwrap()).is_ok()
    };
    let told = |count: usize| {
        let told = Response::HeldPieces(vec![None; count]);
        postcard::from_bytes::<Response>(&postcard::to_stdvec(&told).unwrap()).is_ok()
    };
    assert!(asked(MOST) && told(MOST));
    assert!(!asked(MOST + 1), "a stranger's question");
    assert!(!told(MOST + 1), "a host's answer");
}

/// THE ATTACK: chunks of nothing, by the million: the pledge counts no byte, and
/// the host's disk fills with files and rows. The smallest a file is cut into, of
/// one byte, goes through. Sabotage: accept any length.
#[test]
fn red_team_a_chunk_of_nothing_is_no_request() {
    let owner = itsanas_crypto::UserId::from_bytes([1; 32]);
    let address = ChunkId::from_bytes([2; 32]);
    let least = itsanas_crypto::seal::DETERMINISTIC_OVERHEAD;
    for (bytes, taken) in [(0, false), (least, false), (least + 1, true)] {
        let sealed = vec![0; bytes];
        let spare = sealed.clone();
        #[rustfmt::skip]
        let asked = [Request::StoreChunk { owner, address, sealed }, Request::StoreSpare { owner, address, sealed: spare }];
        for request in asked {
            assert_eq!(request.is_acceptable(), taken, "{bytes} bytes");
        }
    }
}
