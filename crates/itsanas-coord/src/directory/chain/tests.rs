use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_ledger::block::{Stage, Vote};

use super::*;
use crate::claim::{Deletion, NodeClaim, Presence};
use crate::directory::{Cursor, Registration};
use crate::many::fact::Order;

const NOW: u64 = 1_800_000_000;

fn device(seed: u8) -> DeviceKeys {
    DeviceKeys::from_seed(&SecretBytes::new([seed; 32]))
}

fn user(seed: u8) -> UserKeys {
    UserKeys::derive(&MasterSecret::from_bytes([seed; 32]))
}

/// A directory that keeps a chain alone, and the block after its last.
struct Alone {
    directory: Directory,
    keys: DeviceKeys,
    _dir: tempfile::TempDir,
}

impl Alone {
    fn new(seats: &[DeviceKeys], trust: Trust) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let directory = Directory::open(dir.path().join("directory.redb")).unwrap();
        let list = seats.iter().map(|keys| Seat {
            device: keys.device_id(),
            address: "127.0.0.1:1".to_owned(),
        });
        let founding = Founding {
            seats: Seats::new(list.collect(), trust).unwrap(),
            terms: Terms {
                copies: 1,
                unbacked: u64::MAX,
                ..Terms::rehearsed(seats[0].device_id())
            },
            at_unix: NOW,
            salt: [0; 16],
        };
        let keys = device(1);
        directory.found(founding, false, keys.device_id()).unwrap();
        Self {
            directory,
            keys,
            _dir: dir,
        }
    }

    fn block(&self, at: u64, facts: &[Fact], seats: &[DeviceKeys]) -> (Block, Seal) {
        let chain = self.directory.chain().unwrap().unwrap();
        let block = Block::after(
            chain.id,
            (chain.height + 1, chain.head),
            at,
            self.keys.device_id(),
            facts.iter().map(Fact::encode).collect(),
        );
        let vote = Vote {
            chain: chain.id,
            height: chain.height + 1,
            round: 0,
            stage: Stage::Commit,
            block: Some(block.header.id()),
        };
        let votes = seats.iter().map(|keys| (keys.device_id(), vote.sign(keys)));
        let seal = Seal {
            round: 0,
            votes: votes.collect(),
        };
        (block, seal)
    }

    fn add(&self, at: u64, facts: &[Fact]) -> Chain {
        let (block, seal) = self.block(at, facts, &[device(1)]);
        self.directory.seal(&block, &seal).unwrap()
    }
}

fn register(who: &UserKeys, name: &str) -> Fact {
    let signed = Registration {
        username: name.to_owned(),
        user: who.public(),
        issued_unix: NOW,
    }
    .sign(who);
    Fact::Register(Box::new(signed), None)
}

fn enrol(who: &UserKeys, machine: &DeviceKeys) -> Fact {
    let signed = NodeClaim {
        owner: who.user_id(),
        device: machine.device_id(),
        pledged_bytes: 0,
        issued_unix: NOW,
        revoked: false,
    }
    .sign(who);
    Fact::Claim(Box::new(signed))
}

#[test]
fn a_block_interrupted_is_finished_where_it_stopped() {
    let alone = Alone::new(&[device(1)], Trust::OneOperator);
    let facts = [
        register(&user(1), "ana"),
        enrol(&user(1), &device(11)),
        register(&user(2), "ana"),
        register(&user(3), "cleo"),
    ];
    let (block, seal) = alone.block(NOW, &facts, &[device(1)]);
    let chain = alone.directory.chain().unwrap().unwrap();
    let kept = Kept {
        header: block.header.clone(),
        seal,
        pieces: block.facts.iter().cloned().map(Piece::Fact).collect(),
    };
    let txn = alone.directory.db.begin_write().unwrap();
    txn.open_table(BLOCKS)
        .unwrap()
        .insert(1, postcard::to_stdvec(&kept).unwrap().as_slice())
        .unwrap();
    txn.commit().unwrap();
    alone.directory.apply_from(chain, &kept, 2).unwrap();
    assert_eq!(alone.directory.account("cleo").unwrap(), None);
    assert_eq!(alone.directory.chain().unwrap().unwrap().height, 0);

    alone.directory.finish_block().unwrap();
    let chain = alone.directory.chain().unwrap().unwrap();
    assert_eq!((chain.height, chain.head), (1, block.header.id()));
    assert!(alone.directory.account("cleo").unwrap().is_some());
    let taken = alone.directory.outcome(&block.ids()[2]).unwrap().unwrap();
    assert!(taken.refused.unwrap().contains("already registered"));
}

#[test]
fn red_team_a_block_without_enough_seals_is_not_taken() {
    let seats = [device(1), device(2), device(3)];
    let alone = Alone::new(&seats, Trust::OneOperator);
    let facts = [register(&user(1), "ana")];
    let (block, seal) = alone.block(NOW, &facts, &seats[..1]);
    assert!(alone.directory.seal(&block, &seal).is_err());
    assert_eq!(alone.directory.account("ana").unwrap(), None);
    let (block, seal) = alone.block(NOW, &facts, &seats[..2]);
    alone.directory.seal(&block, &seal).unwrap();
    assert!(alone.directory.account("ana").unwrap().is_some());
}

#[test]
fn a_members_facts_leave_the_chain_and_it_still_checks() {
    let alone = Alone::new(&[device(1)], Trust::OneOperator);
    let first = alone.add(NOW, &[register(&user(1), "ana")]);
    assert!(alone.directory.block(1).unwrap().is_some());
    let gone = Deletion {
        user: user(1).user_id(),
        username: "ana".to_owned(),
        at_unix: NOW + 5,
    }
    .sign(&user(1));
    alone.add(NOW + 5, &[Fact::Delete(Box::new(gone))]);
    let later = NOW + FACTS_KEPT_FOR + 60;
    alone.add(later, &[register(&user(2), "bo")]);
    alone.add(later, &[register(&user(3), "cleo")]);

    assert_eq!(alone.directory.block(1).unwrap(), None);
    let kept = alone.directory.kept(1).unwrap().unwrap();
    assert_eq!(kept.header.id(), first.head);
    let raw = postcard::to_stdvec(&kept).unwrap();
    assert!(
        !raw.windows(3).any(|three| three == b"ana"),
        "the chain still says who it was"
    );
    assert!(alone.directory.block(4).unwrap().is_some());
}

#[test]
fn red_team_between_operators_one_alone_orders_nothing() {
    let seats = [device(1), device(2), device(3), device(4)];
    let alone = Alone::new(&seats, Trust::SeveralOperators);
    alone
        .directory
        .register(
            &match register(&user(1), "ana") {
                Fact::Register(signed, _) => *signed,
                _ => unreachable!(),
            },
            NOW,
        )
        .unwrap();
    let ana = user(1).user_id();
    let chain = alone.directory.chain().unwrap().unwrap();
    let ask = |keys: &DeviceKeys| {
        let order = Order {
            serial: 0,
            what: What::Suspend(ana),
        };
        Fact::Order(Box::new(order.sign(&chain.id, keys)))
    };
    for (count, keys) in (1..).zip(&seats[..3]) {
        let (block, seal) = alone.block(NOW + count, &[ask(keys)], &seats);
        alone.directory.seal(&block, &seal).unwrap();
        assert_eq!(
            alone.directory.is_suspended(ana).unwrap(),
            count == 3,
            "after {count}"
        );
    }
}

/// A coordinator let in by mistake, or stolen since, read every account for
/// good: nothing took one that only follows out. Sabotage: leave it awaited.
#[test]
fn red_team_a_coordinator_that_only_follows_can_be_sent_away() {
    let site = Alone::new(&[device(1)], Trust::OneOperator);
    let id = site.directory.chain().unwrap().unwrap().id;
    let seat = Seat {
        device: device(9).device_id(),
        address: "192.0.2.9:9".to_owned(),
    };
    let ordered = |serial, what| {
        let order = Order { serial, what }.sign(&id, &device(1));
        site.add(NOW, &[Fact::Order(Box::new(order))]).awaited.len()
    };
    assert_eq!(ordered(0, What::Await(seat.clone())), 1);
    assert_eq!(ordered(1, What::Dismiss(seat.device)), 0);
}

#[test]
fn an_order_is_not_obeyed_twice() {
    let alone = Alone::new(&[device(1)], Trust::OneOperator);
    alone.add(NOW, &[register(&user(1), "ana")]);
    let ana = user(1).user_id();
    let id = alone.directory.chain().unwrap().unwrap().id;
    let order = |serial, what| Fact::Order(Box::new(Order { serial, what }.sign(&id, &device(1))));
    alone.add(NOW, &[order(0, What::Suspend(ana))]);
    alone.add(NOW, &[order(1, What::Unsuspend(ana))]);
    alone.add(NOW, &[order(0, What::Suspend(ana))]);
    assert!(!alone.directory.is_suspended(ana).unwrap());
}

/// Two directories that know `user(1)` and its machine `device(11)`.
fn pair() -> (Alone, Alone) {
    let first = Alone::new(&[device(1)], Trust::OneOperator);
    first.add(
        NOW,
        &[register(&user(1), "ana"), enrol(&user(1), &device(11))],
    );
    let dir = tempfile::tempdir().unwrap();
    let directory = Directory::open(dir.path().join("directory.redb")).unwrap();
    directory
        .install(&first.directory.snapshot().unwrap(), device(2).device_id())
        .unwrap();
    let second = Alone {
        directory,
        keys: device(2),
        _dir: dir,
    };
    (first, second)
}

/// Hand `to` everything `from` has that it has not read.
fn pass(from: &Alone, to: &Alone, trust: Trust) {
    let seat = from.keys.device_id();
    let read = to.directory.cursor(seat).unwrap();
    let page = from.directory.feed_after(read, trust).unwrap();
    to.directory.take_page(seat, &page, trust).unwrap();
}

fn seen_at(address: &str) -> crate::claim::SignedPresence {
    Presence {
        device: device(11).device_id(),
        address: address.to_owned(),
        at_unix: NOW,
        head: 0,
    }
    .sign(&device(11))
}

fn address_at(site: &Alone) -> Option<String> {
    let found = site.directory.presence_of(device(11).device_id()).unwrap();
    found.map(|signed| signed.presence.address)
}

#[test]
fn the_latest_word_of_two_coordinators_stays_at_both() {
    let (first, second) = pair();
    first.directory.announce(&seen_at("a:1"), NOW).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    second.directory.announce(&seen_at("b:2"), NOW).unwrap();
    pass(&first, &second, Trust::OneOperator);
    pass(&second, &first, Trust::OneOperator);
    assert_eq!(address_at(&first).as_deref(), Some("b:2"));
    assert_eq!(address_at(&second).as_deref(), Some("b:2"));

    // A sealed blob and its withdrawal travel alike.
    let ana = user(1).user_id();
    first.directory.put_escrow(ana, b"sealed").unwrap();
    first.directory.set_escrow_enabled(ana, true).unwrap();
    pass(&first, &second, Trust::OneOperator);
    assert_eq!(
        second.directory.escrow("ana").unwrap().as_deref(),
        Some(b"sealed".as_slice())
    );
    second.directory.set_escrow_enabled(ana, false).unwrap();
    pass(&second, &first, Trust::OneOperator);
    assert_eq!(first.directory.escrow("ana").unwrap(), None);

    // Nobody is told twice.
    let read = first.directory.cursor(device(2).device_id()).unwrap();
    let page = second
        .directory
        .feed_after(read, Trust::OneOperator)
        .unwrap();
    assert!(page.is_empty());
    assert_ne!(read, Cursor::default());
}

#[test]
fn red_team_another_operator_makes_nothing_up_about_a_member() {
    let (first, second) = pair();
    let ana = user(1).user_id();
    let machine = device(11).device_id();
    second.directory.declare(machine, 999, None).unwrap();
    second.directory.put_escrow(ana, b"mine").unwrap();
    second.directory.set_escrow_enabled(ana, true).unwrap();
    second.directory.announce(&seen_at("b:2"), NOW).unwrap();
    // It says so whatever it was told to keep to itself.
    let page = second
        .directory
        .feed_after(Cursor::default(), Trust::OneOperator)
        .unwrap();
    first
        .directory
        .take_page(device(2).device_id(), &page, Trust::SeveralOperators)
        .unwrap();
    assert_eq!(first.directory.declared(machine).unwrap(), 0);
    assert_eq!(first.directory.escrow("ana").unwrap(), None);
    assert_eq!(address_at(&first).as_deref(), Some("b:2"));
}

#[test]
fn a_directory_with_members_of_its_own_joins_nobody() {
    let (first, _) = pair();
    let dir = tempfile::tempdir().unwrap();
    let other = Directory::open(dir.path().join("directory.redb")).unwrap();
    if let Fact::Register(signed, _) = register(&user(9), "zoe") {
        other.register(&signed, NOW).unwrap();
    }
    let state = first.directory.snapshot().unwrap();
    assert!(other.install(&state, device(3).device_id()).is_err());
    assert!(other.account("zoe").unwrap().is_some());
    assert_eq!(other.account("ana").unwrap(), None);
}

/// THE ATTACK: a state as old as this coordinator's, or older, put over it:
/// it would vote again where it voted. Sabotage: take any state of the chain.
#[test]
fn red_team_a_state_that_is_no_newer_replaces_nothing() {
    let (first, second) = pair();
    let old = first.directory.snapshot().unwrap();
    let me = second.keys.device_id();
    assert!(second.directory.install(&old, me).is_err(), "as high");
    first.add(NOW + 1, &[register(&user(2), "bo")]);
    let new = first.directory.snapshot().unwrap();
    assert_eq!(second.directory.install(&new, me).unwrap().height, 2);
    assert!(second.directory.install(&old, me).is_err(), "older");
    assert!(second.directory.account("bo").unwrap().is_some());
}

/// An account deleted while a coordinator was away leaves nothing there.
/// Sabotage: keep what the feeds had brought of it.
#[test]
fn red_team_a_state_taken_leaves_nothing_of_a_deleted_account() {
    let (first, second) = pair();
    let ana = user(1).user_id();
    let there = &second.directory;
    there.put_escrow(ana, b"sealed").unwrap();
    there
        .bind_email(ana, "ana@example.org", "1234", NOW)
        .unwrap();
    there.announce(&seen_at("a:1"), NOW).unwrap();
    let gone = Deletion {
        user: ana,
        username: "ana".to_owned(),
        at_unix: NOW + 5,
    }
    .sign(&user(1));
    first.add(NOW + 5, &[Fact::Delete(Box::new(gone))]);
    let state = first.directory.snapshot().unwrap();
    there.install(&state, second.keys.device_id()).unwrap();
    assert_eq!(there.account("ana").unwrap(), None);
    assert_eq!(there.email_of(ana).unwrap(), None, "her address is kept");
    assert_eq!(address_at(&second), None, "where her machine is");
    let txn = there.db.begin_read().unwrap();
    let blobs = txn.open_table(crate::directory::ESCROW).unwrap();
    assert!(blobs.get(ana.as_bytes().as_slice()).unwrap().is_none());
}

/// Every coordinator frees a name at the same block, not by its own clock.
/// Sabotage: free it by the clock.
#[test]
fn red_team_a_name_is_free_at_every_coordinator_or_at_none() {
    let alone = Alone::new(&[device(1)], Trust::OneOperator);
    alone.add(NOW, &[register(&user(1), "ana")]);
    let gone = Deletion {
        user: user(1).user_id(),
        username: "ana".to_owned(),
        at_unix: NOW,
    }
    .sign(&user(1));
    alone.add(NOW, &[Fact::Delete(Box::new(gone))]);
    let later = NOW + crate::directory::NAME_RETIRED_FOR + 60;
    assert_eq!(alone.directory.expire_retired_names(later).unwrap(), 0);
    alone.add(later, &[register(&user(2), "bo")]);
    assert_eq!(alone.directory.expire_retired_names(later).unwrap(), 1);
}

/// `bo` rents room of `ana` on machine 11 from `start` on.
fn rented_room(site: &Alone, start: u64) -> itsanas_ledger::Hash {
    rented_as(site, start, false)
}

/// The same, which `renews` or not.
fn rented_as(site: &Alone, start: u64, renews: bool) -> itsanas_ledger::Hash {
    use itsanas_ledger::book::{Amount, Currency, PERIOD, Price};

    let (ana, bo) = (user(1), user(2));
    let nas = device(11);
    site.add(
        start,
        &[
            register(&ana, "ana"),
            register(&bo, "bo"),
            enrol(&ana, &nas),
        ],
    );
    let id = site.directory.chain().unwrap().unwrap().id;
    let say = |who: &UserKeys, entry| {
        let entry = SignedEntry::member(&id, who, entry);
        let name = entry.id(&id);
        site.add(start, &[Fact::Book(Box::new(entry))]);
        name
    };
    let deposit = Entry::Deposit {
        to: bo.user_id(),
        currency: Currency::Eur,
        cents: 10_000,
        reference: "x".to_owned(),
    };
    let deposit = SignedEntry::cashier(&id, &site.keys, deposit);
    site.add(start, &[Fact::Book(Box::new(deposit))]);
    let offer = Entry::Offer {
        device: nas.device_id(),
        bytes: 5_000_000_000,
        price: Price::Asked(5_000_000),
        until_unix: start + 4 * PERIOD,
        nonce: 1,
    };
    let take = Entry::Take {
        offers: vec![say(&ana, offer)],
        bytes: 5_000_000_000,
        periods: 2,
        most: Amount::MAX,
        renews,
        nonce: 1,
        fit: itsanas_ledger::book::Fit::default(),
    };
    say(&bo, take)
}

/// THE ATTACK: an account cut off, or that leaves, goes on taking what others
/// set aside. Sabotages: let a lease go on with somebody suspended; delete an
/// account whatever it owes or is owed.
#[test]
fn red_team_nothing_goes_on_with_somebody_cut_off_and_nobody_leaves_a_lease_behind() {
    use itsanas_ledger::book::{Currency, PERIOD};

    let site = Alone::new(&[device(1)], Trust::OneOperator);
    let lease = rented_as(&site, NOW, true);
    let at = NOW + 2 * PERIOD - 60;
    let chain = || site.directory.chain().unwrap().unwrap();
    let id = chain().id;
    let (ana, bo) = (user(1), user(2));
    let until_unix = NOW + 2 * PERIOD;
    let extend = SignedEntry::member(&id, &bo, Entry::Extend { lease, until_unix });
    let goes_on = || site.directory.would_book(&chain(), &extend, at);
    let obeyed = |serial, what| {
        let order = Order { serial, what }.sign(&id, &device(1));
        site.add(at, &[Fact::Order(Box::new(order))]);
    };
    goes_on().unwrap();
    for (turn, side) in (0..).zip([&ana, &bo]) {
        obeyed(2 * turn, What::Suspend(side.user_id()));
        assert!(goes_on().is_err(), "side {turn} is cut off");
        obeyed(2 * turn + 1, What::Unsuspend(side.user_id()));
    }
    goes_on().unwrap();

    let leaves = |who: &UserKeys, name: &str| {
        let gone = Deletion {
            user: who.user_id(),
            username: name.to_owned(),
            at_unix: at,
        };
        let fact = Fact::Delete(Box::new(gone.sign(who)));
        let tried = site.directory.apply_in(&chain(), &fact, (at, Pass::Try));
        site.add(at, &[fact]);
        let gone = site.directory.account_of(who.user_id()).unwrap().is_none();
        assert_eq!(tried.is_ok(), gone, "{name}: said {tried:?}");
        gone
    };
    assert!(!leaves(&ana, "ana"), "its buyer is left with nothing");
    assert!(!leaves(&bo, "bo"));
    let cleo = user(3);
    site.add(at, &[register(&cleo, "cleo")]);
    let deposit = Entry::Deposit {
        to: cleo.user_id(),
        currency: Currency::Eur,
        cents: 10_000,
        reference: "y".to_owned(),
    };
    let deposit = SignedEntry::cashier(&id, &site.keys, deposit);
    site.add(at, &[Fact::Book(Box::new(deposit))]);
    assert!(!leaves(&cleo, "cleo"), "with a hundred euros");
    site.add(at, &[register(&user(4), "dan")]);
    assert!(leaves(&user(4), "dan"));
}

/// A recovery blob given to a coordinator that was cut off outlives the state
/// it then takes from another. Sabotages: begin its feed again; take the
/// other's word on who may recover.
#[test]
fn red_team_a_state_taken_loses_nothing_said_here_meanwhile() {
    let (first, second) = pair();
    let ana = user(1).user_id();
    let there = &second.directory;
    there.put_escrow(ana, b"sealed").unwrap();
    there.set_escrow_enabled(ana, true).unwrap();
    first.add(NOW + 1, &[register(&user(2), "bo")]);
    let state = first.directory.snapshot().unwrap();
    there.install(&state, second.keys.device_id()).unwrap();
    assert_eq!(
        there.escrow("ana").unwrap().as_deref(),
        Some(b"sealed".as_slice())
    );
    pass(&second, &first, Trust::OneOperator);
    let blob = first.directory.escrow("ana").unwrap();
    assert_eq!(
        blob.as_deref(),
        Some(b"sealed".as_slice()),
        "nobody else has it"
    );
}

/// A month of probes on both sides of what a lease is paid by. Sabotages: say
/// it of a month that is not over; skip the days it was silent; measure it by
/// the few days it could be dialled; say it again.
#[test]
fn red_team_the_cashier_says_of_each_machine_what_the_probes_found() {
    use itsanas_ledger::book::PERIOD;

    let site = Alone::new(&[device(1)], Trust::OneOperator);
    let nas = device(11);
    // A month begins here.
    let start = NOW / PERIOD * PERIOD + PERIOD;
    let lease = rented_room(&site, start);
    let found = |now: u64| {
        let chain = site.directory.chain().unwrap().unwrap();
        let said = crate::many::till::who_was_there(&site.directory, &chain, now).unwrap();
        let mut said = said.into_iter();
        match (said.next(), said.next()) {
            (Some(Entry::There { leases, .. }), None) => {
                assert_eq!(leases[0].0, lease);
                Some(leases[0].1)
            }
            (None, None) => None,
            other => panic!("{other:?}"),
        }
    };
    let first = u32::try_from(start / 86_400).unwrap();
    let probe = |days: std::ops::Range<u32>, seen: bool| {
        for day in days {
            let machine = nas.device_id();
            site.directory
                .record_probe(machine, first + day, seen)
                .unwrap();
        }
    };
    let over = start + PERIOD + 3_600;
    // Another machine is probed every day but the last five.
    for day in 0..25 {
        let other = device(12).device_id();
        site.directory
            .record_probe(other, first + day, true)
            .unwrap();
    }
    // Not found once, then silent.
    probe(0..1, false);
    assert_eq!(found(over), None, "one probe says nothing of a month");
    let before = nas.device_id();
    site.directory
        .record_probe(before, first - 1, true)
        .unwrap();
    probe(0..9, true);
    assert_eq!(found(over), None, "too few probes to say");
    // Found for ten days, then dialled by nobody: it chose what was measured.
    probe(0..10, true);
    assert_eq!(found(over), None, "most of the month is not known");
    // Not found for five more, then silent, whatever it says since.
    probe(10..15, false);
    site.directory
        .announce(&seen_at("a:1"), start + PERIOD + 60)
        .unwrap();
    assert_eq!(
        found(start + PERIOD),
        None,
        "its last probes may still come"
    );
    assert_eq!(found(over), Some(400), "of the days somebody looked");
    probe(20..25, true);
    assert_eq!(found(over), Some(600));
    let chain = site.directory.chain().unwrap().unwrap();
    for entry in crate::many::till::who_was_there(&site.directory, &chain, over).unwrap() {
        let entry = SignedEntry::cashier(&chain.id, &site.keys, entry);
        site.add(over, &[Fact::Book(Box::new(entry))]);
    }
    let kept = site.directory.book(&chain).unwrap();
    let kept = kept.lease(&lease).unwrap().unwrap();
    assert_eq!(kept.said[0].there, Some(600));
    assert_eq!(found(over), None, "said again");
}

/// What ana's machine 11 holds for bo, one chunk of it, as both say, and how
/// it proves any place of it.
fn held_for_bo(
    epoch: u32,
) -> (
    itsanas_crypto::held::Agreed,
    impl Fn(u64) -> itsanas_crypto::held::Proof,
) {
    use itsanas_crypto::ChunkId;
    use itsanas_crypto::held::{Held, Proof, Span, pieces_of};

    let (address, chunk) = (ChunkId::from_bytes([4; 32]), vec![9; 50_000]);
    let whole = Span::chunk(&address, chunk.len() as u64, &pieces_of(&chunk));
    let held = Held {
        owner: user(2).user_id(),
        device: device(11).device_id(),
        epoch,
        root: whole.hash,
        bytes: whole.bytes,
        begun_unix: NOW,
    };
    let agreed = held.sign(&device(11)).agree(&user(2), Vec::new());
    let show = move |at| Proof::new(address, &chunk, at, Vec::new()).unwrap();
    (agreed, show)
}

/// What a lease comes to when its host shows, or does not, what it holds.
/// Sabotages: count what it says without a proof; read one coordinator's row
/// alone; take a proof of other places.
#[test]
fn red_team_a_host_is_there_for_the_days_it_proved_what_it_holds() {
    use itsanas_ledger::book::PERIOD;

    let site = Alone::new(&[device(1)], Trust::OneOperator);
    let start = NOW / PERIOD * PERIOD + PERIOD;
    let lease = rented_room(&site, start);
    let directory = &site.directory;
    let chain = directory.chain().unwrap().unwrap();
    let first = u32::try_from(start / 86_400).unwrap();
    let over = start + PERIOD + 3_600;
    let there = || match crate::many::till::who_was_there(directory, &chain, over)
        .unwrap()
        .first()
    {
        Some(Entry::There { leases, .. }) => Some(leases[0]),
        _ => None,
    };
    let (agreed, show) = held_for_bo(1);
    let asked = [0, 4_096, 30_000, 49_999];
    let pair = (device(11).device_id(), user(2).user_id());
    let proves = |seat: u8, day: u32, at: [u64; 4]| {
        let proofs: Vec<_> = at.into_iter().map(&show).collect();
        let seat = device(seat).device_id();
        let days = (first, first + day);
        assert!(directory.keep_held(seat, &agreed, days).unwrap().1);
        directory
            .see_held(seat, pair, &proofs, (|_: &_| asked, first + day))
            .unwrap()
    };
    // Nobody can dial it: another machine is probed all month.
    for day in 0..30 {
        let other = device(12).device_id();
        directory.record_probe(other, first + day, true).unwrap();
    }
    assert_eq!(there(), None, "neither found nor told what it holds");
    for seat in [1, 2] {
        let seat = device(seat).device_id();
        assert!(
            directory
                .keep_held(seat, &agreed, (first, first))
                .unwrap()
                .1
        );
    }
    assert_eq!(there(), Some((lease, 68)), "two of 29 days forgiven");
    assert!(!proves(1, 1, [1, 2, 3, 4]), "other places than asked for");
    assert_eq!(there(), Some((lease, 68)));
    for day in 1..10 {
        assert!(proves(1, day, asked));
        let seat = device(1).device_id();
        let days = (first, first + day);
        assert!(!directory.keep_held(seat, &agreed, days).unwrap().1);
    }
    // Another coordinator saw it on the days after.
    for day in 8..20 {
        assert!(proves(2, day, asked));
    }
    assert_eq!(there(), Some((lease, 724)), "19 days and two, of 29");
    // Found by one probe of three in the last half, it is paid for that.
    for day in 0..30 {
        directory.record_probe(pair.0, first + day, true).unwrap();
        for _ in 0..2 * u32::from(day >= 15) {
            directory.record_probe(pair.0, first + day, false).unwrap();
        }
    }
    assert_eq!(there(), Some((lease, 666)), "nor for more than the probes");
}

/// Sabotages: end the lease of a host while no coordinator looks at anybody;
/// wait for a host that is there and shows nothing as for one that is away;
/// judge a lease by what was seen in the last one.
#[test]
fn red_team_a_host_that_lost_what_it_held_fails_and_one_nobody_looked_at_does_not() {
    use itsanas_ledger::book::PERIOD;

    let start = NOW / PERIOD * PERIOD + PERIOD;
    let first = u32::try_from(start / 86_400).unwrap();
    let host = device(11).device_id();
    let failed = |site: &Alone, day: u64| {
        let chain = site.directory.chain().unwrap().unwrap();
        let now = start + day * 86_400 + 60;
        let said = crate::many::till::who_failed(&site.directory, &chain, now).unwrap();
        !said.is_empty()
    };
    let probe = |site: &Alone, machine, days: std::ops::Range<u32>, seen| {
        for day in days {
            site.directory
                .record_probe(machine, first + day, seen)
                .unwrap();
        }
    };
    let new = || {
        let site = Alone::new(&[device(1)], Trust::OneOperator);
        let lease = rented_room(&site, start);
        (site, lease)
    };

    // There every day, and shows nothing of what it signed for.
    let (site, lease) = new();
    let seat = device(1).device_id();
    let (agreed, _) = held_for_bo(1);
    site.directory
        .keep_held(seat, &agreed, (first, first))
        .unwrap();
    assert!(!failed(&site, 20), "nobody looked at anybody");
    probe(&site, host, 0..9, true);
    assert!(!failed(&site, 4), "three days");
    assert!(failed(&site, 5), "four days");
    let chain = site.directory.chain().unwrap().unwrap();
    let at = start + 5 * 86_400 + 60;
    for entry in crate::many::till::who_failed(&site.directory, &chain, at).unwrap() {
        let entry = SignedEntry::cashier(&chain.id, &site.keys, entry);
        site.add(at, &[Fact::Book(Box::new(entry))]);
    }
    assert!(!failed(&site, 6), "said once");
    let book = site.directory.book(&chain).unwrap();
    let kept = book.lease(&lease).unwrap().unwrap();
    assert!(kept.ended.is_some_and(|ended| ended.sought) && kept.paid == 0);

    // Away: it has a week.
    let (site, _) = new();
    site.directory
        .keep_held(seat, &agreed, (first, first))
        .unwrap();
    probe(&site, device(12).device_id(), 0..20, true);
    assert!(!failed(&site, 7));
    assert!(failed(&site, 8));
    // It signed again with its buyer: another count, from one.
    let (again, _) = held_for_bo(2);
    site.directory
        .keep_held(seat, &again, (first, first + 7))
        .unwrap();
    assert!(failed(&site, 8), "signing is no proof");

    // Seen in a lease that ended long before this one, and not told since.
    let (site, _) = new();
    let before = (first - 60, first - 30);
    site.directory.keep_held(seat, &agreed, before).unwrap();
    probe(&site, host, 0..20, true);
    assert!(!failed(&site, 20), "judged by the last lease");
    // Told now: this lease's days count from here.
    let (known, looks) = site
        .directory
        .keep_held(seat, &agreed, (first, first + 20))
        .unwrap();
    assert!(looks && known == agreed);
    assert!(!failed(&site, 20));
    probe(&site, host, 20..26, true);
    assert!(failed(&site, 26));

    // Told nothing, as when its buyer never came back: being there is enough.
    let (site, _) = new();
    probe(&site, host, 0..20, true);
    assert!(!failed(&site, 21));
    probe(&site, device(12).device_id(), 20..28, true);
    assert!(failed(&site, 28));
}

mod keeping;
