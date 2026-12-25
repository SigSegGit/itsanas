use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_ledger::{Seats, Terms, fact_id};

use super::super::fact::{Order, What};
use super::*;
use crate::claim::NodeClaim;
use crate::directory::{Founding, Registration};
use crate::many::{Did, ENROLLED_AN_HOUR, POOL, now_unix};

fn device(seed: u8) -> DeviceKeys {
    DeviceKeys::from_seed(&SecretBytes::new([seed; 32]))
}

fn user(seed: u8) -> UserKeys {
    UserKeys::derive(&MasterSecret::from_bytes([seed; 32]))
}

/// Run `body` as the first of `count` coordinators; no other is there.
fn as_the_first_of(count: u8, trust: Trust, body: impl FnOnce(&Many<'_>, &Directory)) {
    let dir = tempfile::tempdir().unwrap();
    let directory = Directory::open(dir.path().join("directory.redb")).unwrap();
    let seat = |n| Seat {
        device: device(n).device_id(),
        address: "127.0.0.1:1".to_owned(),
    };
    let founding = Founding {
        seats: Seats::new((1..=count).map(seat).collect(), trust).unwrap(),
        terms: Terms {
            cashier: device(1).device_id(),
            commission_per_mille: 100,
            least_payout: 25_000_000,
            rehearsal: true,
        },
        at_unix: now_unix() - 60,
        salt: [0; 16],
    };
    let keys = device(1);
    directory.found(founding, false, keys.device_id()).unwrap();
    let many = Many::open(&directory, &keys).unwrap().unwrap();
    body(&many, &directory);
}

/// One machine more of `user(1)`.
fn enrolled(n: u32) -> Fact {
    let mut id = [7; 32];
    id[..4].copy_from_slice(&n.to_le_bytes());
    let claim = NodeClaim {
        owner: user(1).user_id(),
        device: DeviceId::from_bytes(id),
        pledged_bytes: 0,
        issued_unix: now_unix(),
        revoked: false,
    };
    Fact::Claim(Box::new(claim.sign(&user(1))))
}

fn registered(directory: &Directory, who: u8) {
    let signed = Registration {
        username: format!("member-{who}"),
        user: user(who).public(),
        issued_unix: now_unix(),
    };
    directory
        .register(&signed.sign(&user(who)), now_unix())
        .unwrap();
}

/// THE ATTACK: a coordinator fills the room of another with what nobody
/// signed, or with more genuine facts than there is room for, so that its
/// members are answered no more. Sabotages: keep what was not looked at; let
/// another have the whole room.
#[test]
fn red_team_another_coordinator_never_takes_all_the_room_for_facts() {
    as_the_first_of(3, Trust::OneOperator, |many, directory| {
        registered(directory, 1);
        let hands = |facts: Vec<Vec<u8>>| {
            let mut state = many.state();
            let say = Say {
                chain: state.chain.id,
                height: 0,
                facts,
                ..Say::sample()
            };
            let from = device(2).device_id();
            many.take(&mut state, from, true, say).unwrap();
            state.pool.len()
        };
        let mut forged = enrolled(0).encode();
        *forged.last_mut().unwrap() ^= 1;
        assert_eq!(hands(vec![vec![9; 40], forged]), 0, "kept what is not one");
        let mut kept = 0;
        for page in 0..=u32::try_from(POOL / FACTS_AT_ONCE).unwrap() {
            let at_once = u32::try_from(FACTS_AT_ONCE).unwrap();
            let facts = (page * at_once..(page + 1) * at_once).map(|n| enrolled(n).encode());
            kept = hands(facts.collect());
        }
        assert_eq!(kept, POOL / 2);
        let own = many.submit_within(&enrolled(u32::MAX), Duration::ZERO);
        assert!(own.is_err(), "agreed on by one of three");
        assert_eq!(many.state().pool.len(), kept + 1, "no room for a member");
    });
}

/// Sabotage: do not count them.
#[test]
fn red_team_an_account_does_not_fill_the_ledger_with_machines() {
    as_the_first_of(3, Trust::OneOperator, |many, directory| {
        registered(directory, 1);
        for n in 0..=ENROLLED_AN_HOUR {
            let said = many.submit_within(&enrolled(n), Duration::ZERO);
            let said = said.expect_err("agreed on by one of three").to_string();
            assert_eq!(
                said.contains("too many"),
                n == ENROLLED_AN_HOUR,
                "{n}: {said}"
            );
        }
    });
}

/// THE ATTACK: one operator of several answers that the other is too far
/// behind, and hands it a state of its making. Sabotage: take it.
#[test]
fn red_team_between_operators_nobodys_state_is_taken_unasked() {
    as_the_first_of(4, Trust::SeveralOperators, |many, directory| {
        let state = directory.snapshot().unwrap();
        let refused = many.start_again(&state).unwrap_err().to_string();
        assert!(refused.contains("one you trust"), "{refused}");
    });
}

/// Two coordinators that join at once read two states: each its own, though
/// a block came between. Sabotage: one copy for all who read.
#[test]
fn two_that_join_at_once_each_read_a_whole_state() {
    as_the_first_of(1, Trust::OneOperator, |many, directory| {
        registered(directory, 1);
        let (one, other) = (device(2).device_id(), device(3).device_id());
        let first = vec![1; PART + 5];
        let copy = (Instant::now(), first.clone());
        many.state().copies.insert(one, copy);
        assert!(many.part(other, 1).is_err(), "it never began");
        many.part(other, 0).unwrap();
        let (rest, parts) = many.part(one, 1).unwrap();
        assert_eq!((rest.as_slice(), parts), (&first[PART..], 2));
        assert!(!many.state().copies.contains_key(&one), "kept once read");
    });
}

/// A block that could not be written is asked for again and written then.
/// Sabotage: go on with the engine that decided, which hears nothing more.
#[test]
fn a_block_that_could_not_be_written_is_written_the_next_time() {
    as_the_first_of(1, Trust::OneOperator, |many, directory| {
        registered(directory, 1);
        let asked = many.submit_within(&enrolled(1), Duration::ZERO);
        assert!(asked.is_err(), "nobody was there to agree");
        let mut state = many.state();
        let mut out = {
            let State {
                chain,
                engine,
                pool,
                ..
            } = &mut *state;
            engine.tick(many.keys, &mut many.bench(chain, pool), 0)
        };
        let seals = out.iter_mut().filter_map(|out| match out {
            itsanas_ledger::Out::Decided { seal, .. } => Some(seal),
            itsanas_ledger::Out::Send(_) => None,
        });
        assert_eq!(seals.map(|seal| seal.votes.clear()).count(), 1);
        assert!(many.follow(&mut state, out).is_err());
        assert_eq!(state.chain.height, 0);
        many.tick(&mut state).unwrap();
        assert_eq!(state.chain.height, 1, "it decides nothing any more");
    });
}

/// Two orders with one number: the second takes the next one. Sabotage: leave
/// an order that came out of its turn.
#[test]
fn an_order_whose_number_was_taken_takes_the_next() {
    as_the_first_of(1, Trust::OneOperator, |many, directory| {
        registered(directory, 1);
        registered(directory, 2);
        let order = Order {
            serial: 0,
            what: What::Suspend(user(1).user_id()),
        };
        let id = many.chain().id;
        let first = Fact::Order(Box::new(order.sign(&id, many.keys))).encode();
        let entry = (first.clone(), Instant::now());
        many.state().pool.insert(fact_id(&first), entry);
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let ordered = scope.spawn(|| many.order(&What::Suspend(user(2).user_id())));
            let until = Instant::now() + Duration::from_secs(10);
            while many.state().pool.len() < 2 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            scope.spawn(|| many.run(&stop, &|line| eprintln!("{line}")));
            let ordered = ordered.join().unwrap();
            stop.store(true, Ordering::Relaxed);
            assert!(matches!(ordered, Ok(Did::Changed)), "{ordered:?}");
        });
        assert_eq!(many.chain().serial, 2);
        for who in [1, 2] {
            assert!(directory.is_suspended(user(who).user_id()).unwrap());
        }
    });
}
