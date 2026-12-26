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
        terms: Terms::rehearsed(device(1).device_id()),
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
/// behind, and hands it a state of its making. Sabotages: take it; read it
/// before looking whose it is.
#[test]
fn red_team_between_operators_nobodys_state_is_taken_unasked() {
    as_the_first_of(4, Trust::SeveralOperators, |many, directory| {
        let state = directory.snapshot().unwrap();
        let mut read = false;
        let handed = || {
            read = true;
            Ok(state)
        };
        let refused = many.start_again(handed).unwrap_err().to_string();
        assert!(refused.contains("one you trust"), "{refused}");
        assert!(!read, "gigabytes of it, for nothing");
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

/// THE ATTACK: a state that never ends, or grows as it is read. Sabotages:
/// read all that comes; believe each part about how many there are.
#[test]
fn red_team_a_state_is_no_longer_than_it_said_nor_than_what_fits() {
    let parts = |count: u32| move |part| Ok((vec![u8::try_from(part).unwrap(); 10], count));
    assert_eq!(read_parts(30, parts(3)).unwrap().len(), 30);
    assert!(read_parts(29, parts(3)).is_err(), "more than fits");
    let grows = |part: u32| Ok((vec![1; 10], part + 2));
    assert!(read_parts(100, grows).is_err(), "it never ends");
    let empty = |_| Ok((Vec::new(), u32::MAX));
    assert!(read_parts(100, empty).is_err(), "parts of nothing");
}

/// THE ATTACK: each block two minutes after the last, and the ledger is in
/// next month: rent is paid for time that did not come. Sabotage: measure from
/// the last block.
#[test]
fn red_team_blocks_do_not_run_ahead_of_the_clock() {
    as_the_first_of(4, Trust::SeveralOperators, |many, _| {
        let pool = BTreeMap::new();
        let mut chain = many.chain();
        let now = now_unix();
        chain.at_unix = now + 100;
        let takes = |at: u64| {
            let here = (chain.height + 1, chain.head);
            let block = Block::after(chain.id, here, at, many.me(), Vec::new());
            itsanas_ledger::Judge::accepts(&mut many.bench(&chain, &pool), &block)
        };
        assert!(takes(now + 100), "the time of the last one");
        assert!(!takes(now + 99), "before it");
        assert!(!takes(now + 220), "two minutes more");
    });
}

/// THE ATTACK: write what a member signed another way, and have it done again
/// after they took it back. Sabotage: take it however it is written.
#[test]
fn red_team_a_fact_is_written_one_way_only() {
    let entry = itsanas_ledger::Entry::Withdraw { id: [3; 32] };
    let entry = itsanas_ledger::SignedEntry::member(&[1; 32], &user(1), entry);
    let bytes = Fact::Book(Box::new(entry)).encode();
    let longer = [&[bytes[0] | 0x80, 0], &bytes[1..]].concat();
    let same: Fact = postcard::from_bytes(&longer).unwrap();
    assert_eq!(same.encode(), bytes, "it no longer reads as the same");
    assert!(Fact::decode(&bytes).is_some());
    assert!(Fact::decode(&longer).is_none());
}

/// Between several people nobody takes another's word for what the probes
/// found, so each looks at every machine. Sabotage: share them out whoever
/// runs the others.
#[test]
fn red_team_between_operators_each_looks_at_every_machine() {
    for (trust, all) in [(Trust::SeveralOperators, true), (Trust::OneOperator, false)] {
        as_the_first_of(4, trust, |many, directory| {
            for n in 2..=4 {
                let heard = Heard {
                    height: 0,
                    at: Instant::now(),
                };
                many.state().heard.insert(device(n).device_id(), heard);
            }
            let service = crate::service::CoordService::new(directory).among(many);
            let mine = (0..16).filter(|n| service.probes(DeviceId::from_bytes([*n; 32])));
            let mine = mine.count();
            assert!(mine > 0 && (mine == 16) == all, "{mine} under {trust:?}");
        });
    }
}

/// THE ATTACK: change one's own key, or say where a machine is, every second:
/// each is a block every coordinator keeps. Sabotages: count neither.
#[test]
fn red_team_an_account_does_not_fill_the_ledger_with_its_own_entry() {
    as_the_first_of(3, Trust::OneOperator, |many, directory| {
        registered(directory, 1);
        let Fact::Claim(claim) = enrolled(0) else {
            unreachable!()
        };
        let mut claim = claim.claim;
        claim.device = device(9).device_id();
        directory.claim(&claim.sign(&user(1)), now_unix()).unwrap();
        let entry = |n: u32| {
            let mut public = user(1).public();
            public.agreement[..4].copy_from_slice(&n.to_le_bytes());
            let signed = Registration {
                username: "member-1".to_owned(),
                user: public,
                issued_unix: now_unix(),
            };
            Fact::Register(Box::new(signed.sign(&user(1))), None)
        };
        let place = |n: u32| {
            let place = crate::place::Place {
                device: device(9).device_id(),
                country: None,
                at_unix: now_unix() + u64::from(n),
            };
            Fact::Place(Box::new(place.sign(&device(9))))
        };
        let kinds: [&dyn Fn(u32) -> Fact; 2] = [&entry, &place];
        for fact in kinds {
            for n in 0..=ENROLLED_AN_HOUR {
                let said = many.submit_within(&fact(n), Duration::ZERO);
                let said = said.expect_err("agreed on by one of three").to_string();
                assert_eq!(
                    said.contains("too many"),
                    n == ENROLLED_AN_HOUR,
                    "{n}: {said}"
                );
            }
        }
    });
}

/// A link opened again goes on where the last one stopped. Sabotage: take the
/// page of its first message, which brings none.
#[test]
fn a_link_opened_again_does_not_say_everything_again() {
    as_the_first_of(3, Trust::OneOperator, |many, directory| {
        registered(directory, 1);
        let from = device(2).device_id();
        let trust = Trust::OneOperator;
        let page = directory.feed_after(Cursor::default(), trust).unwrap();
        directory.take_page(from, &page, trust).unwrap();
        let read = directory.cursor(from).unwrap();
        assert_ne!(read, Cursor::default());
        let mut state = many.state();
        let say = Say {
            chain: state.chain.id,
            height: 0,
            facts: Vec::new(),
            ..Say::sample()
        };
        many.take(&mut state, from, true, say).unwrap();
        assert_eq!(directory.cursor(from).unwrap(), read);
    });
}
