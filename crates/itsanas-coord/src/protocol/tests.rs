//! The coordinator protocol pinned: its numbers, its bytes, its decoder.

use itsanas_crypto::ID_LEN;

use super::*;

#[test]
fn only_hello_and_escrow_retrieval_are_reachable_without_proving_anything() {
    // The hostile-internet argument rests on this list being short. If a
    // message is added and lands here by accident, a stranger on a public
    // address can reach it — so the list is asserted rather than described.
    assert!(Request::Hello { version: 1 }.is_open());
    assert!(
        Request::GetEscrow {
            username: "a".to_owned()
        }
        .is_open()
    );

    assert!(
        !Request::Lookup {
            username: "a".to_owned()
        }
        .is_open()
    );
    assert!(
        !Request::Peers {
            user: UserId::from_bytes([0; ID_LEN])
        }
        .is_open()
    );
    assert!(
        !Request::SignedPeers {
            user: UserId::from_bytes([0; ID_LEN])
        }
        .is_open()
    );
    assert!(
        !Request::ClaimedPeers {
            user: UserId::from_bytes([0; ID_LEN])
        }
        .is_open()
    );
    assert!(!Request::PutEscrow { blob: None }.is_open());
    let owner =
        itsanas_crypto::UserKeys::derive(&itsanas_crypto::MasterSecret::from_bytes([9; 32]));
    let claim = crate::claim::NodeClaim {
        owner: owner.user_id(),
        device: DeviceId::from_bytes([1; ID_LEN]),
        pledged_bytes: 0,
        issued_unix: 0,
        revoked: false,
    }
    .sign(&owner);
    assert!(!Request::Standing(Box::new(claim)).is_open());
}

#[test]
fn a_log_line_never_contains_anything_a_caller_wrote() {
    // Otherwise a stranger picks their own username and writes into the
    // operator's journal — newlines, escape sequences, whatever they like.
    let hostile = Request::Lookup {
        username: "\n\u{1b}[2Jroot: everything is fine".to_owned(),
    };
    assert_eq!(hostile.kind(), "lookup");
}

/// Every request and every response, each with its deployed number.
type Numbered = (Vec<(u8, Request)>, Vec<(u8, Response)>);

/// THE ATTACK: damaged bytes where a message is expected. A coordinator
/// decodes a request before it knows anything about the sender, and a
/// client decodes whatever answered at the address: a decoder that
/// panicked, hung or allocated without bound on a damaged message was a
/// crash anybody could send. Every message, many thousands of damaged
/// copies, both directions; each is decoded or refused, in bounded time.
#[test]
fn red_team_no_damaged_message_crashes_or_stalls_the_decoder() {
    let (mut requests, mut responses) = one_of_each_numbered();
    let (more_requests, more_responses) = deletions_numbered();
    requests.extend(more_requests);
    responses.extend(more_responses);
    let (email_requests, email_responses) = emails_numbered();
    requests.extend(email_requests);
    responses.extend(email_responses);
    let (probe_requests, probe_responses) = probes_numbered();
    requests.extend(probe_requests);
    responses.extend(probe_responses);
    let (many_requests, many_responses) = many_numbered();
    requests.extend(many_requests);
    responses.extend(many_responses);
    let started = std::time::Instant::now();
    let mut tried = 0usize;
    for (seed, (_, request)) in (1u64..).zip(&requests) {
        let honest = postcard::to_stdvec(request).expect("encode");
        for damaged in itsanas_testkit::mutate::mutations(&honest, seed, 1500) {
            let _ = postcard::from_bytes::<Request>(&damaged);
            tried += 1;
        }
    }
    for (seed, (_, response)) in (1000u64..).zip(&responses) {
        let honest = postcard::to_stdvec(response).expect("encode");
        for damaged in itsanas_testkit::mutate::mutations(&honest, seed, 1500) {
            let _ = postcard::from_bytes::<Response>(&damaged);
            tried += 1;
        }
    }
    assert!(tried > 30_000, "only {tried} damaged messages were tried");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "{tried} damaged messages took {:?}: some decode is far slower than its bytes",
        started.elapsed()
    );
}

/// One of every message, with the number it is deployed under.
/// The deletion messages, numbered apart so the list above stays short.
fn deletions_numbered() -> Numbered {
    use itsanas_crypto::{MasterSecret, UserKeys};
    let owner = UserKeys::derive(&MasterSecret::from_bytes([1; 32]));
    let user = owner.user_id();
    let gone = crate::claim::Deletion {
        user,
        username: "a".to_owned(),
        at_unix: 0,
    }
    .sign(&owner);
    (
        vec![
            (16, Request::DeleteAccount(Box::new(gone.clone()))),
            (17, Request::Deleted { users: vec![user] }),
        ],
        vec![(13, Response::Deleted(vec![gone]))],
    )
}

/// The email messages ([`EMAIL_VERSION`]), numbered apart.
fn emails_numbered() -> Numbered {
    (
        vec![
            (18, Request::Hosts),
            (
                19,
                Request::BindEmail {
                    address: Some("a@b.example".to_owned()),
                },
            ),
            (
                20,
                Request::ConfirmEmail {
                    code: "00000000".to_owned(),
                },
            ),
            (21, Request::Email),
            (
                22,
                Request::AskRecovery {
                    username: "a".to_owned(),
                },
            ),
            (
                23,
                Request::RecoverEscrow {
                    username: "a".to_owned(),
                    code: String::new(),
                },
            ),
            (
                24,
                Request::RemindUsername {
                    address: "a@b.example".to_owned(),
                },
            ),
        ],
        vec![(
            15,
            Response::Email(Some(EmailStatus {
                address: "a@b.example".to_owned(),
                verified: true,
            })),
        )],
    )
}

/// The availability messages ([`PROBE_VERSION`]), numbered apart.
fn probes_numbered() -> Numbered {
    let device = DeviceId::from_bytes([4; ID_LEN]);
    (
        vec![
            (
                25,
                Request::Declare {
                    level: 990,
                    band: Some(2),
                },
            ),
            (
                26,
                Request::Measured {
                    devices: vec![device],
                },
            ),
        ],
        vec![(
            16,
            Response::Measured(vec![MeasuredHost {
                device,
                declared: 990,
                band: Some(2),
                probes: 40,
                seen: 30,
                lower_bound: 600,
            }]),
        )],
    )
}

fn a_want(
    user: itsanas_crypto::UserId,
    device: itsanas_crypto::DeviceId,
) -> itsanas_ledger::book::Wanted {
    use itsanas_ledger::book::{Best, Wanted};

    Wanted {
        buyer: user,
        copies: 2,
        bytes: 1,
        periods: 2,
        ceiling: 3,
        fit: itsanas_ledger::book::Fit {
            countries: vec!["PT".parse().unwrap()],
            apart: true,
            least_there: 9,
        },
        renews: true,
        closes_unix: 4,
        latest_unix: 5,
        held: 6,
        best: vec![Best {
            host: user,
            device,
            offer: [8; 32],
            price: 7,
            caution: 8,
        }],
    }
}

fn a_spot(device: itsanas_crypto::DeviceId) -> crate::protocol::Spot {
    crate::protocol::Spot {
        place: PlaceRow {
            device,
            said: None,
            seen: None,
        },
        networks: vec![[5; 8]],
    }
}

/// One of each thing a member is shown of the ledger.
fn a_ledger(
    owner: &itsanas_crypto::UserKeys,
    device: itsanas_crypto::DeviceId,
) -> (crate::protocol::LedgerView, itsanas_ledger::book::Offered) {
    use itsanas_ledger::book::{
        Band, Lease, Move, Moved, Offered, Price, Rate, Rates, Rent, Said, Tariff, Totals, Wallet,
    };

    let user = owner.user_id();
    let offer = Offered {
        host: user,
        device,
        bytes: 10,
        left: 5,
        price: Price::Asked(3),
        until_unix: 7,
        open: true,
        failed: false,
    };
    let par = Rate { sell: 2, buy: 1 };
    let rates = Rates { eur: par, usd: par };
    let lease = Lease {
        offer: [8; 32],
        set: [7; 32],
        copies: 2,
        host: user,
        device,
        buyer: user,
        bytes: 5,
        rent: Rent::Flat { price: 4, off: 1 },
        from_unix: 1,
        until_unix: 2,
        agreed_end: 3,
        held: 3,
        backed: 4,
        caution: 4,
        stake: 5,
        pays: 6,
        paid_before: Some((7, 8)),
        agreed: 7,
        paid: 5,
        first: 6,
        said: vec![Said {
            period: 7,
            there: Some(990),
            paid: Some(9),
        }],
        ahead: 12,
        renews: true,
        fit: itsanas_ledger::book::Fit {
            countries: vec!["PT".parse().unwrap()],
            apart: true,
            least_there: 9,
        },
        declined: false,
        turns: (1, 2),
        ended: Some(itsanas_ledger::book::Ended {
            by: user,
            sought: true,
        }),
        owes: 10,
        owes_house: 0,
        instead: Some([7; 32]),
        closed: false,
    };
    let want = a_want(user, device);
    let view = crate::protocol::LedgerView {
        chain: [9; 32],
        terms: itsanas_ledger::Terms {
            cashier: device,
            commission_per_mille: 100,
            stake_per_mille: 100,
            unbacked: 5,
            copies: 2,
            rates,
            least_payout: 1,
            rehearsal: true,
        },
        rates,
        tariff: Some(Tariff {
            host: user,
            bands: vec![Band { from: 0, price: 1 }],
            year_off_per_mille: 2,
        }),
        totals: Totals::default(),
        wallet: Wallet::default(),
        offers: vec![([8; 32], offer.clone())],
        leases: vec![([7; 32], lease)],
        spots: vec![a_spot(device)],
        ending: vec![[7; 32]],
        signed: vec![[8; 32]],
        backs: itsanas_ledger::book::Backs::default(),
        wants: vec![([6; 32], want)],
        moves: vec![Move {
            at_unix: 1,
            what: Moved::Rent,
            amount: 2,
        }],
    };
    (view, offer)
}

/// What a host says it holds for `owner`, and shows of it.
fn what_is_held(
    owner: &itsanas_crypto::UserKeys,
    host: &itsanas_crypto::DeviceKeys,
) -> [Request; 2] {
    use itsanas_crypto::held::{Held, Proof};

    let held = Held {
        owner: owner.user_id(),
        device: host.device_id(),
        epoch: 1,
        root: [2; 32],
        bytes: 3,
        begun_unix: 4,
    };
    let address = itsanas_crypto::ChunkId::from_bytes([3; 32]);
    let proof = Proof::new(address, &[1; 5_000], 4_500, Vec::new());
    [
        Request::Held(Box::new(held.sign(host).agree(owner, vec![1]))),
        Request::Proved {
            owner: owner.user_id(),
            proofs: proof.into_iter().collect(),
        },
    ]
}

fn hosts_and() -> Request {
    Request::HostsAnd {
        known: vec![DeviceId::from_bytes([2; 32])],
    }
}

fn listed(offer: itsanas_ledger::book::Offered, place: PlaceRow, year: Year) -> OfferRow {
    OfferRow {
        id: [8; 32],
        offer,
        place,
        networks: vec![[6; 8]],
        there: Some(990),
        year,
        record: Record::default(),
        backs: itsanas_ledger::book::Backs {
            free: 1,
            unbacked: 2,
        },
    }
}

fn many_numbered() -> Numbered {
    use crate::many::Say;
    use crate::place::Place;
    use crate::protocol::PlaceRow;
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
    use itsanas_ledger::{Entry, Seat, SignedEntry, book::Record};

    let keys = DeviceKeys::from_seed(&SecretBytes::new([2; 32]));
    let owner = UserKeys::derive(&MasterSecret::from_bytes([1; 32]));
    let device = keys.device_id();
    let place = Place {
        device,
        country: Some("PT".parse().unwrap()),
        at_unix: 5,
    }
    .sign(&keys);
    let (days, missed) = (300, 2);
    let year = Year { days, missed };
    let row = PlaceRow {
        device,
        said: Some(place),
        seen: Some("FR".parse().unwrap()),
    };
    let entry = SignedEntry::member(
        &[9; 32],
        &owner,
        Entry::Cash {
            amount: 1,
            currency: itsanas_ledger::book::Currency::Eur,
            nonce: 2,
        },
    );
    let (view, offer) = a_ledger(&owner, device);
    let [held, proved] = what_is_held(&owner, &keys);
    (
        vec![
            (27, Request::Seat(Box::new(Say::sample()))),
            (28, Request::State { part: 1 }),
            (29, Request::Seats),
            (30, Request::Place(Box::new(place))),
            (
                31,
                Request::Places {
                    devices: vec![device],
                },
            ),
            (32, Request::Book(Box::new(entry))),
            (33, Request::Ledger),
            (34, Request::Offers),
            (
                35,
                Request::PayIn {
                    currency: itsanas_ledger::book::Currency::Usd,
                    cents: 1,
                },
            ),
            (36, held),
            (37, proved),
            (38, hosts_and()),
        ],
        vec![
            (17, Response::Seat(Box::new(Say::sample()))),
            (
                18,
                Response::State {
                    bytes: vec![1],
                    parts: 2,
                },
            ),
            (
                19,
                Response::Seats(vec![Seat {
                    device,
                    address: "a:1".to_owned(),
                }]),
            ),
            (20, Response::Places(vec![row])),
            (
                22,
                Response::Offers {
                    offers: vec![listed(offer, row, year)],
                    wants: vec![(view.wants[0].0, view.wants[0].1.clone(), Record::default())],
                },
            ),
            (21, Response::Ledger(Some(Box::new(view)))),
            (23, Response::PayIn(Some("a".to_owned()))),
            (
                24,
                Response::Look {
                    epoch: 1,
                    offsets: vec![1],
                },
            ),
        ],
    )
}

fn one_of_each_numbered() -> Numbered {
    use crate::{claim::NodeClaim, claim::Presence, directory::Registration};
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    let owner = UserKeys::derive(&MasterSecret::from_bytes([1; 32]));
    let keys = DeviceKeys::from_seed(&SecretBytes::new([2; 32]));
    let user = owner.user_id();
    let registration = Registration {
        username: "a".to_owned(),
        user: owner.public(),
        issued_unix: 0,
    }
    .sign(&owner);
    let invitation = crate::invitation::Invitation {
        inviter: user,
        code: [0; 32],
        issued_unix: 0,
        expires_unix: 0,
        uses: 1,
    }
    .sign(&owner);
    let claim = NodeClaim {
        owner: user,
        device: keys.device_id(),
        pledged_bytes: 0,
        issued_unix: 0,
        revoked: false,
    }
    .sign(&owner);
    let presence = Presence {
        device: keys.device_id(),
        address: "a:1".to_owned(),
        at_unix: 0,
        head: 0,
    }
    .sign(&keys);
    let departure = crate::claim::Departure {
        device: keys.device_id(),
        at_unix: 0,
    }
    .sign(&keys);

    let requests = vec![
        (0, Request::Hello { version: 1 }),
        (1, Request::Register(Box::new(registration.clone()))),
        (
            2,
            Request::RegisterInvited {
                registration: Box::new(registration),
                secret: [0; crate::invitation::SECRET_LEN],
            },
        ),
        (3, Request::Invite(Box::new(invitation))),
        (
            4,
            Request::Lookup {
                username: "a".to_owned(),
            },
        ),
        (5, Request::Claim(Box::new(claim.clone()))),
        (6, Request::Announce(Box::new(presence.clone()))),
        (7, Request::Peers { user }),
        (8, Request::PutEscrow { blob: None }),
        (
            9,
            Request::GetEscrow {
                username: "a".to_owned(),
            },
        ),
        (10, Request::Devices { user }),
        (11, Request::CheckMe),
        (12, Request::Depart(Box::new(departure))),
        (13, Request::SignedPeers { user }),
        (14, Request::ClaimedPeers { user }),
        (15, Request::Standing(Box::new(claim.clone()))),
    ];
    let account = crate::directory::Account {
        username: "a".to_owned(),
        user: owner.public(),
        registered_unix: 0,
        escrow_enabled: false,
    };
    let responses = vec![
        (0, Response::Welcome { version: 1 }),
        (1, Response::Done),
        (2, Response::Account(Box::new(account))),
        (3, Response::Peers(vec![presence.presence.clone()])),
        (4, Response::Escrow(Vec::new())),
        (5, Response::Missing),
        (6, Response::Refused(String::new())),
        (7, Response::Devices(Vec::new())),
        (
            8,
            Response::Reachable {
                reachable: false,
                detail: String::new(),
            },
        ),
        (9, Response::Unknown(String::new())),
        (10, Response::SignedPeers(vec![presence])),
        (12, Response::Standing(Some(Box::new(claim)))),
    ];
    (requests, responses)
}

/// The bytes of every message, folded (FNV-1a: postcard writes fields in
/// declaration order, so the figure is the same on every build), one row
/// per published [`COORD_VERSION`]. A row is never edited once its
/// version shipped: new bytes are a new row, which the last-row check
/// below makes a new version.
const WIRE_BY_VERSION: &[(u16, u64)] = &[
    (1, 3_629_543_649_988_875_695),
    (2, 16_060_752_457_061_024_134),
    (3, 14_136_529_597_289_200_563),
    (4, 8_526_922_290_890_785_161),
];

#[test]
fn red_team_a_message_that_changes_its_bytes_changes_the_version() {
    // #435 added a field to a presence and left `COORD_VERSION` at 1: the
    // first byte of every message stayed, which is all the test below
    // pins, so nothing went red. Every client of the release before read
    // the new listing as "Hit the end of buffer", and the fleet was red for
    // a week, where a client speaking the old version would have been
    // told "upgrade one side". Any change to what a message writes changes
    // this figure: raise `COORD_VERSION`, make the directory read rows of
    // the old version (or skip them, `Directory::presence_of`), and set the
    // new figure here.
    let (mut requests, mut responses) = one_of_each_numbered();
    let (more_requests, more_responses) = deletions_numbered();
    requests.extend(more_requests);
    responses.extend(more_responses);
    let (email_requests, email_responses) = emails_numbered();
    requests.extend(email_requests);
    responses.extend(email_responses);
    let (probe_requests, probe_responses) = probes_numbered();
    requests.extend(probe_requests);
    responses.extend(probe_responses);
    let (many_requests, many_responses) = many_numbered();
    requests.extend(many_requests);
    responses.extend(many_responses);
    let mut folded: u64 = 0xcbf2_9ce4_8422_2325;
    let bytes = requests
        .iter()
        .map(|(_, request)| postcard::to_stdvec(request).unwrap())
        .chain(
            responses
                .iter()
                .map(|(_, response)| postcard::to_stdvec(response).unwrap()),
        );
    for message in bytes {
        for byte in message {
            folded = (folded ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    assert_eq!(
        WIRE_BY_VERSION.last().map(|row| row.0),
        Some(COORD_VERSION),
        "COORD_VERSION has no row: add one with this build's figure, {folded}"
    );
    assert_eq!(
        (COORD_VERSION, folded),
        *WIRE_BY_VERSION.last().unwrap(),
        "a coordinator message writes other bytes at the same version: every deployed client and coordinator of the release before reads it as garbage. A message that shipped keeps its bytes: add a new variant, raise COORD_VERSION, use it only when `agreed` reaches it, and add a row"
    );
}

#[test]
fn red_team_coordinator_messages_keep_their_wire_numbers() {
    // postcard writes a variant as its position in the enum. The peer
    // protocol learnt this on the fleet: version 4 inserted a response
    // mid-enum and every deployed peer read the ones after it as other
    // messages for a week. This protocol had no such pin, and this change
    // is the first to add a variant since the coordinator was deployed on
    // the Raspberry Pi. A round trip cannot see a renumbering, because both
    // ends compile the same enum; the first byte can.
    let (mut requests, mut responses) = one_of_each_numbered();
    let (more_requests, more_responses) = deletions_numbered();
    requests.extend(more_requests);
    responses.extend(more_responses);
    let (email_requests, email_responses) = emails_numbered();
    requests.extend(email_requests);
    responses.extend(email_responses);
    let (probe_requests, probe_responses) = probes_numbered();
    requests.extend(probe_requests);
    responses.extend(probe_responses);
    let (many_requests, many_responses) = many_numbered();
    requests.extend(many_requests);
    responses.extend(many_responses);
    for (number, request) in &requests {
        // An exhaustive match, so a new variant does not compile until it
        // is given a number here.
        match request {
            Request::Hello { .. }
            | Request::Register(_)
            | Request::RegisterInvited { .. }
            | Request::Invite(_)
            | Request::Lookup { .. }
            | Request::Claim(_)
            | Request::Announce(_)
            | Request::Peers { .. }
            | Request::PutEscrow { .. }
            | Request::GetEscrow { .. }
            | Request::Devices { .. }
            | Request::CheckMe
            | Request::Depart(_)
            | Request::SignedPeers { .. }
            | Request::ClaimedPeers { .. }
            | Request::Standing(_)
            | Request::DeleteAccount(_)
            | Request::Deleted { .. }
            | Request::Hosts
            | Request::BindEmail { .. }
            | Request::ConfirmEmail { .. }
            | Request::Email
            | Request::AskRecovery { .. }
            | Request::RecoverEscrow { .. }
            | Request::RemindUsername { .. }
            | Request::Declare { .. }
            | Request::Measured { .. }
            | Request::Seat(_)
            | Request::State { .. }
            | Request::Seats
            | Request::Place(_)
            | Request::Places { .. }
            | Request::Book(_)
            | Request::Ledger
            | Request::Offers
            | Request::Held(_)
            | Request::Proved { .. }
            | Request::PayIn { .. }
            | Request::HostsAnd { .. } => {}
        }
        assert_eq!(
            postcard::to_stdvec(request).unwrap()[0],
            *number,
            "{} is written under a new number; a deployed coordinator reads it as a different request",
            request.kind()
        );
    }

    for (number, response) in &responses {
        match response {
            Response::Welcome { .. }
            | Response::Done
            | Response::Account(_)
            | Response::Peers(_)
            | Response::Escrow(_)
            | Response::Missing
            | Response::Refused(_)
            | Response::Devices(_)
            | Response::Reachable { .. }
            | Response::Unknown(_)
            | Response::SignedPeers(_)
            | Response::ClaimedPeers(_)
            | Response::Standing(_)
            | Response::Deleted(_)
            | Response::Hosts(_)
            | Response::Email(_)
            | Response::Measured(_)
            | Response::Seat(_)
            | Response::State { .. }
            | Response::Seats(_)
            | Response::Places(_)
            | Response::Ledger(_)
            | Response::Offers { .. }
            | Response::PayIn(_)
            | Response::Look { .. } => {}
        }
        assert_eq!(
            postcard::to_stdvec(response).unwrap()[0],
            *number,
            "{response:?} is written under a new number; every deployed client reads it as a different answer"
        );
    }
}

#[test]
fn a_request_round_trips_through_postcard() {
    let request = Request::Peers {
        user: UserId::from_bytes([3; ID_LEN]),
    };
    let bytes = postcard::to_stdvec(&request).unwrap();
    assert_eq!(postcard::from_bytes::<Request>(&bytes).unwrap(), request);
}
