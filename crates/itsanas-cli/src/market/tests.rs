use itsanas_net::PeerServer;
use itsanas_node::config::CountryChoice;
use itsanas_placement::HostTier;
use itsanas_store::countries::Rule;

use super::*;
use crate::testing::{hosting, member, noise, with_ledger, with_ledger_of};

const GB: u64 = 1_000_000_000;

#[test]
fn tokens_and_money_are_read_and_written_as_a_person_does() {
    for (text, amount) in [("2", 2_000), ("2.5", 2_500), ("2,50", 2_500), ("0.001", 1)] {
        assert_eq!(parse_tokens(text), Some(amount), "{text}");
    }
    for wrong in [
        "",
        "-1",
        "1.0001",
        "1.2.3",
        "a",
        "+1.+2",
        "99999999999999999999",
    ] {
        assert_eq!(parse_tokens(wrong), None, "{wrong}");
    }
    assert_eq!(parse_decimal("2.5", 2), Some(250));
    assert_eq!(parse_decimal("2.505", 2), None, "less than a cent");
    assert_eq!(tokens(2_500), "2.5");
    assert_eq!(tokens(12_345_000), "12345");
    assert_eq!(money(2_505), "25.05");
}

fn do_it(node: &Node, action: &str, id: &str, bytes: Option<u64>, amount: &str) -> Value {
    let wish = Wish {
        action,
        id,
        bytes,
        amount,
        sure: true,
        ..Wish::default()
    };
    change(node, &wish, itsanas_discover::now_unix())
        .unwrap_or_else(|failure| panic!("{action}: {}", failure.message()))
}

fn round(node: &Node) {
    let now = itsanas_discover::now_unix();
    crate::phone::sync_node(node, false, now)
        .unwrap_or_else(|failure| panic!("a round: {}", failure.message()));
}

/// Room rented on a rehearsal is real room: the files of an account that
/// offers nothing go to the machine it rents from, and not a byte before
/// that. Sabotages: leave leases out of what a machine gives; leave their
/// hosts out of those a round dials.
#[test]
fn red_team_an_account_that_offers_nothing_keeps_its_files_in_room_it_rents() {
    with_ledger(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        nas.config.pledge_bytes = 4 * GB;
        let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
        bob.store
            .write_file("photo.jpg", &noise(300_000))
            .expect("write");
        bob.store.flush_segment().expect("flush");
        let held = || nas.vault.held_bytes_for(bob.store.owner()).expect("held");

        do_it(&nas, "offer", "", Some(3 * GB), "5000");
        // Nobody to send to yet: the round says so.
        let alone = hosting(&door, &nas, |_| {
            crate::phone::sync_node(&bob, false, itsanas_discover::now_unix())
        });
        assert!(alone.is_err());
        assert_eq!(held(), 0, "stored before anything was rented");

        let shown = do_it(&bob, "buy", "", None, "20");
        assert_eq!(shown["free"], "20000", "{shown}");
        let offer = shown["others"][0]["id"]
            .as_str()
            .expect("offered")
            .to_owned();
        let shown = do_it(&bob, "take", &offer[..12], Some(2 * GB), "99999");
        assert_eq!(shown["rents"][0]["runs"], true, "{shown}");
        assert_eq!(shown["others"][0]["left"], GB, "{shown}");
        println!("{}", render(&shown));

        // The host hears of it with its next publication.
        let shown = to_json(&nas, itsanas_discover::now_unix()).expect("shown");
        assert_eq!(shown["offers"][0]["rented"], 2 * GB, "{shown}");
        hosting(&door, &nas, |_| round(&bob));
        assert!(held() >= 300_000, "the room rented took nothing");

        let shown = to_json(&bob, now_unix()).expect("shown");
        let lease = shown["rents"][0]["id"].as_str().expect("leased");
        let shown = do_it(&bob, "end", lease, None, "");
        assert_eq!(shown["rents"][0]["runs"], false, "{shown}");
        assert_eq!(itsanas_node::rooms::sources(&bob.home), []);
    });
}

/// One word, and the files are with two people: no machine is picked, nothing
/// is agreed twice; and while one alone offers room, nothing is rented.
/// Sabotages: rent of the one there is; send to one of the two; take more than
/// was shown.
#[test]
fn red_team_one_rent_puts_the_files_with_two_people_or_with_nobody() {
    with_ledger_of(2, |coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let doors = [0, 1].map(|_| PeerServer::bind("127.0.0.1:0").expect("bind"));
        let nas = |at: usize, name: &str| {
            let home = dir.path().join(name);
            let mut nas = member(&home, coordinator, name, None, Some(&doors[at])).0;
            nas.config.pledge_bytes = 4 * GB;
            nas
        };
        let (one, other) = (nas(0, "alice"), nas(1, "carol"));
        let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
        write(&bob, 300_000);
        do_it(&bob, "buy", "", None, "30");
        do_it(&one, "offer", "", Some(3 * GB), "5000");
        let rent = |amount: &str| {
            let wish = Wish {
                action: "take",
                bytes: Some(2 * GB),
                amount,
                ..Wish::default()
            };
            change(&bob, &wish, now_unix())
        };
        let refused = rent("").expect_err("one machine for two copies");
        assert!(
            refused.message().contains("not 2 machines"),
            "{}",
            refused.message()
        );
        do_it(&other, "offer", "", Some(3 * GB), "6000");

        let shown = do_it(&bob, "quote", "", Some(2 * GB), "");
        assert_eq!(shown["rents"], json!([]), "asking the price is no rent");
        assert_eq!(shown["quote"]["places"].as_array().map(Vec::len), Some(2));
        let total = shown["quote"]["total"].as_str().expect("a price");
        println!("{}", render(&shown));
        // 2 GB at 5 000 and at 6 000 tokens a terabyte.
        assert!(total.starts_with("21.9"), "{total}");
        assert!(rent("21").is_err(), "at more than was agreed");
        let unsaid = rent("").expect_err("at any price");
        assert!(
            unsaid.message().contains("--at-most 21.9"),
            "{}",
            unsaid.message()
        );
        let shown = rent(total).unwrap_or_else(|failure| panic!("{}", failure.message()));
        let rent = &shown["rents"][0];
        assert_eq!(rent["places"].as_array().map(Vec::len), Some(2), "{shown}");
        assert_eq!(rent["month"], shown["held"], "all copies, one price");
        println!("{}", render(&shown));

        for nas in [&one, &other] {
            to_json(nas, now_unix()).expect("the host hears of it");
        }
        hosting(&doors[0], &one, |_| {
            hosting(&doors[1], &other, |_| round(&bob));
        });
        let entry = bob.store.stat("photo.jpg").expect("read").expect("there");
        for nas in [&one, &other] {
            for chunk in &entry.chunks {
                let there = nas.vault.has_chunk(bob.store.owner(), chunk);
                assert!(there.expect("read"), "a copy is missing");
            }
        }
        let shown = do_it(
            &bob,
            "end",
            rent["id"].as_str().expect("its name"),
            None,
            "",
        );
        assert_eq!(shown["rents"][0]["runs"], false, "{shown}");
        assert_eq!(shown["rents"].as_array().map(Vec::len), Some(1));
    });
}

/// THE ATTACK: the room rented is full of what fills it, and the phone that
/// has photos to send is told there is none left. Sabotages: a phone's round
/// makes no way; it does not go on in the room made.
#[test]
fn red_team_a_phone_sends_its_photos_to_room_a_computer_filled() {
    const MB: u64 = 1_000_000;
    with_ledger(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        nas.config.pledge_bytes = 4 * GB;
        let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
        do_it(&nas, "offer", "", Some(GB), "20000");
        let shown = do_it(&bob, "buy", "", None, "50");
        let offer = shown["others"][0]["id"].as_str().expect("offered");
        let shown = do_it(&bob, "take", offer, Some(GB), "99999");
        assert!(
            shown["rents"][0]["places"][0]["passed"].is_null(),
            "{shown}"
        );
        to_json(&nas, now_unix()).expect("the host hears of it");
        // The least that can be rented takes too long to fill for a test: both
        // sides read a smaller lease.
        for home in [&nas.home, &bob.home] {
            let kept = home.join("leases");
            let leases = std::fs::read_to_string(&kept).expect("kept");
            assert!(leases.contains(" 1000000000 "), "{leases}");
            let small = leases.replace(" 1000000000 ", " 32000000 ");
            std::fs::write(kept, small).expect("written");
        }
        let held = || nas.vault.held_bytes_for(bob.store.owner()).expect("held");

        // What the computer of the account does with it.
        hosting(&door, &nas, |at| {
            let owner = bob.store.owner();
            let mut client =
                itsanas_net::PeerClient::connect(at, &bob.device, owner, None).expect("connect");
            itsanas_node::coordinator::hold_to_the_choice(&bob, now_unix()).expect("held");
            crate::daemon::present_claim(&bob, "nas", &mut client);
            let quiet = itsanas_net::PushReport::default();
            crate::rented::begin(
                &bob,
                "nas",
                &mut client,
                itsanas_net::session::Scope::Everything,
            );
            crate::rented::go_on(&bob, "nas", &mut client, &quiet, &|| true);
        });
        assert!(held() >= 26 * MB, "filled with {}", held());
        let looked = itsanas_node::filling::looked(&bob.home, nas.store.device_id());
        assert_eq!(looked.map(|it| it.held), Some(held()));

        write(&bob, 12_000_000);
        // In one round, as the phone's own job runs it.
        hosting(&door, &nas, |_| {
            let limits = crate::rounds::Limits::all(std::time::Duration::from_secs(60));
            let now = itsanas_discover::now_unix();
            crate::phone::sync_node_within(&bob, false, now, limits)
                .unwrap_or_else(|failure| panic!("a round: {}", failure.message()));
        });
        assert!(held() <= 32 * MB, "more than was rented");
        let entry = bob.store.stat("photo.jpg").expect("read").expect("there");
        let there = |chunk| nas.vault.has_chunk(bob.store.owner(), chunk).expect("read");
        let missing = entry.chunks.iter().filter(|chunk| !there(chunk)).count();
        assert_eq!(missing, 0, "of {}", entry.chunks.len());

        let shown = to_json(&bob, now_unix()).expect("shown");
        let looked = &shown["rents"][0]["places"][0];
        assert!(looked["passed"].as_u64().is_some(), "{looked}");
        assert_eq!(looked["failed"], false, "{looked}");
        let its_own = to_json(&nas, now_unix()).expect("shown");
        assert_eq!(its_own["rents"], json!([]), "not its room");
    });
}

/// Sabotage: do not look where the machine of an offer says it is.
#[test]
fn red_team_room_is_not_rented_outside_the_countries_of_the_account() {
    with_ledger(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        nas.config.pledge_bytes = 4 * GB;
        nas.config.country = CountryChoice::parse("FR").expect("a country");
        let now = itsanas_discover::now_unix();
        let mut client = dial(&nas).expect("dial");
        itsanas_node::coordinator::say_country(&mut client, &nas, now).expect("said");
        do_it(&nas, "offer", "", Some(3 * GB), "5000");

        let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
        let shown = do_it(&bob, "buy", "", None, "20");
        assert_eq!(shown["others"][0]["country"], "FR", "{shown}");
        let id = shown["others"][0]["id"]
            .as_str()
            .expect("offered")
            .to_owned();
        let take = Wish {
            action: "take",
            amount: "99999",
            id: &id,
            bytes: Some(GB),
            ..Wish::default()
        };
        only(&bob, "PT, ES");
        let refused = change(&bob, &take, now).expect_err("rented in France");
        assert!(
            refused.message().contains("ES, PT"),
            "{}",
            refused.message()
        );
        only(&bob, "PT, FR");
        if let Err(failure) = change(&bob, &take, now) {
            panic!("not rented: {}", failure.message());
        }
    });
}

/// Bob, whose copies go to a machine in France that he rents, and the
/// machine. `body` is told how much it holds of his.
fn renting(body: impl FnOnce(&Node, &Node, &PeerServer, &dyn Fn() -> u64)) {
    with_ledger(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        nas.config.pledge_bytes = 4 * GB;
        nas.config.country = CountryChoice::parse("FR").expect("a country");
        let now = itsanas_discover::now_unix();
        let mut client = dial(&nas).expect("dial");
        itsanas_node::coordinator::say_country(&mut client, &nas, now).expect("said");
        do_it(&nas, "offer", "", Some(3 * GB), "5000");
        let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
        let shown = do_it(&bob, "buy", "", None, "20");
        let offer = shown["others"][0]["id"].as_str().expect("offered");
        do_it(&bob, "take", offer, Some(2 * GB), "99999");
        to_json(&nas, now).expect("the host hears of it");
        let held = || nas.vault.held_bytes_for(bob.store.owner()).expect("held");
        body(&bob, &nas, &door, &held);
    });
}

/// The cashier moved a copy to another machine while the daemon ran: it is
/// dialled in the next round, not once the hourly list is read again (seen on
/// two real machines, 2026-12-26). Sabotage: look anew only when a file of the
/// account says it.
#[test]
fn red_team_a_machine_rented_meanwhile_is_dialled_at_once() {
    renting(|bob, nas, _, _| {
        let device = nas.store.device_id();
        let dials = || {
            crate::daemon::refresh_rooms(bob, false).expect("rooms");
            itsanas_node::rooms::sources(&bob.home).contains(&nas.store.owner())
                && !crate::daemon::is_listed(bob)
        };
        let leases = bob.home.join("leases");
        let rented = std::fs::read_to_string(&leases).expect("leases");
        std::fs::remove_file(&leases).expect("before it was rented");
        assert!(!dials());
        crate::daemon::introduced(bob);
        assert!(crate::daemon::is_listed(bob));
        std::fs::write(&leases, rented).expect("rented");
        assert!(dials(), "it waits for the hour to be over");
        let next = crate::daemon::introduced(bob);
        assert!(next.iter().any(|(at, _)| *at == device));
        assert!(!dials(), "asked again at every round");
    });
}

fn only(node: &Node, list: &str) {
    let rule = Rule {
        allowed: Some(itsanas_placement::country::parse_list(list).expect("a list")),
        ..Default::default()
    };
    itsanas_store::countries::set(&node.store, &node.vault, &rule).expect("chosen");
}

fn write(node: &Node, bytes: usize) {
    node.store
        .write_file("photo.jpg", &noise(bytes))
        .expect("write");
    node.store.flush_segment().expect("flush");
}

/// A phone runs no daemon: its own round asks where the hosts are.
/// Sabotage: do not hold the round of a phone to the countries.
#[test]
fn red_team_a_phone_sends_nothing_outside_the_countries_of_the_account() {
    renting(|bob, nas, door, held| {
        only(bob, "PT");
        write(bob, 300_000);
        let sync = || {
            hosting(door, nas, |_| {
                let _ = crate::phone::sync_node(bob, false, itsanas_discover::now_unix());
            });
        };
        sync();
        assert_eq!(held(), 0, "its files left for France");
        only(bob, "PT, FR");
        sync();
        assert!(held() >= 300_000, "nothing went where it may");
    });
}

/// A copy lost by a host outside the countries is not sent to it again.
/// Sabotage: send it whatever the account chose.
#[test]
fn red_team_reading_files_back_sends_nothing_outside_the_countries() {
    renting(|bob, nas, door, held| {
        write(bob, 300_000);
        hosting(door, nas, |_| round(bob));
        assert!(held() >= 300_000);
        let lose = || {
            let entry = bob.store.stat("photo.jpg").expect("read").expect("there");
            for chunk in &entry.chunks {
                nas.vault
                    .remove_chunk(bob.store.owner(), chunk)
                    .expect("lost");
            }
            held()
        };
        let prove = || {
            let now = itsanas_discover::now_unix();
            itsanas_node::coordinator::hold_to_the_choice(bob, now).expect("held");
            hosting(door, nas, |_| {
                crate::proof::prove(bob, &|| false).expect("proved");
            });
        };
        let left = lose();
        prove();
        assert!(held() >= 300_000, "a lost copy was not put back");
        lose();
        only(bob, "PT");
        prove();
        assert_eq!(held(), left, "sent to France again");
    });
}

/// The machine of one copy is gone, and what replaces it asks more: its buyer
/// is told a copy is missing, that it costs nothing, and what comes after the
/// time that was paid. Sabotages: show what the machine there asks; say
/// nothing of what comes.
#[test]
fn red_team_a_buyer_is_shown_its_own_price_and_what_comes_after() {
    renting(|bob, _, _, _| {
        let mut client = dial(bob).expect("dial");
        let view = market::ledger(bob, &mut client).expect("read");
        let mut view = view.expect("a ledger");
        let me = bob.store.owner();
        let shown = |view: &LedgerView| {
            let shown = rents(view, (&bob.home, me), now_unix());
            (print::rent(&shown[0]), shown)
        };
        let (_, one) = shown(&view);
        assert_eq!((one.len(), &one[0]["next"]), (1, &Value::Null));
        let month = one[0]["month"].clone();
        let lease = &mut view.leases[0].1;
        lease.renews = true;
        lease.rent = itsanas_ledger::book::Rent::Asked(9_000 * TOKEN);
        let mut gone = lease.clone();
        gone.until_unix = lease.from_unix;
        gone.ended = Some(itsanas_ledger::book::Ended {
            by: lease.host,
            sought: true,
        });
        view.leases.push(([9; 32], gone));
        view.leases[0].1.copies = 2;
        let (words, one) = shown(&view);
        assert_eq!(one[0]["missing"], 1, "one passes for two");
        let both = view.leases[0].1.pays + view.leases[1].1.pays;
        assert_eq!(one[0]["month"], tokens(both), "the price of one copy");
        assert!(one[0]["next"].is_null(), "the price of one copy");
        assert!(words.contains("a copy is missing"), "{words}");
        view.leases[0].1.copies = 1;
        let (words, both) = shown(&view);
        assert_eq!(both.len(), 1, "one line for all copies");
        assert_eq!(both[0]["month"], month, "the price of another machine");
        assert_eq!(both[0]["looks"], true);
        assert!(words.contains("--at-most 17.99"), "{words}");
        // None is left: it is looked for, and may be ended.
        let name = hex(&view.leases[1].0);
        view.leases[0].1.closed = true;
        view.leases[0].1.until_unix = 1;
        let (words, none) = shown(&view);
        assert_eq!(
            (&none[0]["looks"], &none[0]["id"]),
            (&true.into(), &name.into())
        );
        assert_eq!(none[0]["runs"], false);
        assert!(words.contains("no copy at present"), "{words}");
        // Both are over, for want of tokens: nobody looks for anything.
        let still = view.clone();
        for (_, lease) in &mut view.leases {
            (lease.closed, lease.ended, lease.until_unix) = (true, None, 1);
        }
        assert_eq!(shown(&view).1[0]["looks"], false, "looked for, for ever");
        view = still;
        // Its host stops at its end: the copy already goes on elsewhere, and
        // is not one more.
        let lease = view.leases[0].1.clone();
        let one = |instead, until_unix| Lease {
            instead,
            until_unix,
            closed: false,
            copies: 1,
            agreed: lease.a_period(),
            ..lease.clone()
        };
        let far = now_unix() + 86_400;
        view.leases = vec![
            ([1; 32], one(Some([2; 32]), far)),
            ([2; 32], one(None, far)),
        ];
        view.ending = [[1; 32]].into();
        let (_, one) = shown(&view);
        assert_eq!(one[0]["month"], tokens(lease.pays), "three copies for two");
        assert_eq!(
            (&one[0]["next"], &one[0]["stops"]),
            (&Value::Null, &0.into())
        );
        // Two copies set aside by one word are one line, and one sum.
        let line = view.moves[0];
        view.moves = vec![line, line];
        let told = moves(&view);
        assert_eq!(told.len(), 1, "the price of each copy");
        assert_eq!(told[0]["amount"], tokens(2 * line.amount));
        // One copy goes on elsewhere at the same price: nothing moved.
        let [back, aside] = [Moved::Returned, Moved::SetAside]
            .map(|what| itsanas_ledger::book::Move { what, ..line });
        view.moves = vec![back, aside];
        assert_eq!(moves(&view), Vec::<Value>::new(), "the price of a copy");
    });
}

/// No answer came though it was done, and it is asked again: the same entry,
/// done once. Once answered, the same is asked for another; and a machine
/// offers for rent no more than it has. Sabotages: number entries by the
/// clock; forget what had no answer; leave out what is for rent already.
#[test]
fn red_team_what_is_asked_again_for_want_of_an_answer_is_done_once() {
    let mut wallet = Wallet::default();
    let first = nonce(&wallet);
    assert_eq!(first, nonce(&wallet), "asked again it is another entry");
    wallet.free = 1;
    assert_ne!(first, nonce(&wallet), "a second one is taken for the first");

    with_ledger(|coordinator, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        nas.config.pledge_bytes = 5 * GB;
        let wish = Wish {
            action: "offer",
            bytes: Some(2 * GB),
            amount: "5000",
            sure: true,
            ..Wish::default()
        };
        let now = now_unix();
        let mut client = dial(&nas).expect("dial");
        let view = market::ledger(&nas, &mut client)
            .expect("read")
            .expect("a ledger");
        let lost = entry(&nas, &mut client, &view, (&wish, now));
        let lost = lost.unwrap_or_else(|failure| panic!("{}", failure.message()));
        asked::keep(&nas.home, (&wish, now), &lost);
        market::say(&nas, &mut client, &view.chain, lost).expect("said");
        for offers in [1, 2] {
            let shown =
                change(&nas, &wish, now).unwrap_or_else(|failure| panic!("{}", failure.message()));
            let listed = shown["offers"].as_array().map(Vec::len);
            assert_eq!(listed, Some(offers), "{shown}");
        }
        let refused = change(&nas, &wish, now).expect_err("6 GB of 5");
        assert!(refused.message().contains("for rent already"));
        let view = market::ledger(&nas, &mut client).expect("read");
        let view = view.expect("a ledger");
        let ends = view.offers.iter().map(|(_, offer)| offer.until_unix);
        let ends = ends.max().expect("offers");
        let again = wish.size_here(&nas, &view, ends);
        assert!(again.is_ok(), "an offer that is over takes room for ever");

        let nowhere = Rule {
            allowed: Some(std::collections::BTreeSet::new()),
            ..Rule::default()
        };
        itsanas_store::countries::set(&nas.store, &nas.vault, &nowhere).expect("chosen");
        let want = Wish {
            action: "want",
            ..wish
        };
        let refused = change(&nas, &want, now).expect_err("wanted anywhere");
        assert!(refused.message().contains("no country"));
    });
}

/// The house is the account of `nas`, at 5 000 tokens a terabyte. `anybody`
/// buys tokens meanwhile, for the till to have something to say it after.
fn house_is(directory: &itsanas_coord::directory::Directory, nas: &Node, anybody: &Node) {
    directory
        .file_entry(Entry::Tariff {
            tariff: itsanas_ledger::book::Tariff {
                host: nas.store.owner(),
                bands: vec![itsanas_ledger::book::Band {
                    from: 0,
                    price: 5_000 * TOKEN,
                }],
                year_off_per_mille: 100,
            },
            turn: 0,
        })
        .expect("filed");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while directory
        .book(&directory.chain().expect("read").expect("a chain"))
        .expect("a book")
        .tariff()
        .expect("read")
        .is_none()
    {
        assert!(std::time::Instant::now() < until, "never said");
        // The till says what is filed after a block: any will do.
        let _ = change(
            anybody,
            &Wish {
                action: "buy",
                amount: "1",
                ..Wish::default()
            },
            now_unix(),
        );
    }
}

/// The house offers at its tariff, and somebody subscribes; another asks for
/// room, and the machine that bid keeps it. Sabotage: send a price of its own.
#[test]
fn a_plan_of_the_house_and_a_bid_end_as_leases() {
    with_ledger(|coordinator, directory| {
        let dir = tempfile::tempdir().expect("tempdir");
        let door = PeerServer::bind("127.0.0.1:0").expect("bind");
        let nas = &dir.path().join("nas");
        let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
        nas.config.pledge_bytes = 400 * GB;
        let mut bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
        let house = Wish {
            action: "offer",
            bytes: Some(300 * GB),
            amount: "house",
            ..Wish::default()
        };
        assert!(change(&nas, &house, now_unix()).is_err(), "with no tariff");
        house_is(directory, &nas, &bob);
        change(&nas, &house, now_unix()).unwrap_or_else(|failure| panic!("{}", failure.message()));
        do_it(&bob, "buy", "", None, "20");
        let shown = to_json(&bob, now_unix()).expect("shown");
        assert_eq!(shown["plans"][0]["month"], "500", "{shown}");
        assert_eq!(shown["plans"][0]["year"], "450", "{shown}");
        assert_eq!(shown["others"].as_array().map(Vec::len), Some(1));
        assert!(shown["others"][0]["price"].is_null(), "of one place");
        let subscribe = Wish {
            action: "take",
            amount: "500",
            bytes: Some(100 * GB),
            renews: true,
            ..Wish::default()
        };
        let shown = change(&bob, &subscribe, now_unix())
            .unwrap_or_else(|failure| panic!("{}", failure.message()));
        assert_eq!(shown["rents"][0]["month"], "500", "{shown}");
        assert_eq!(shown["rents"][0]["renews"], true, "{shown}");
        let lease = shown["rents"][0]["id"].as_str().expect("leased");
        let stop = Wish {
            action: "renew",
            id: lease,
            ..Wish::default()
        };
        let shown = change(&bob, &stop, now_unix())
            .unwrap_or_else(|failure| panic!("{}", failure.message()));
        assert_eq!(shown["rents"][0]["renews"], false, "{shown}");

        bob.config.host_tier = HostTier::AtLeast(990);
        let shown = do_it(&bob, "want", "", Some(50 * GB), "4000");
        assert_eq!(shown["wants"][0]["least"], 990, "as the account asks");
        let want = shown["wants"][0]["id"].as_str().expect("wanted");
        let bid = Wish {
            action: "bid",
            id: want,
            amount: "3000",
            sure: true,
            ..Wish::default()
        };
        assert!(change(&nas, &bid, now_unix()).is_err(), "never measured");
        do_it(&bob, "withdraw", want, None, "");
        bob.config.host_tier = HostTier::Cheapest;
        let shown = do_it(&bob, "want", "", Some(50 * GB), "4000");
        assert_eq!(shown["wants"][0]["under"], "4000", "{shown}");
        let want = shown["wants"][0]["id"].as_str().expect("wanted");
        let bid = Wish {
            action: "bid",
            id: want,
            amount: "3000",
            ..Wish::default()
        };
        // Under what a place usually costs, it has to have what it could lose.
        let refused = change(&nas, &bid, now_unix()).expect_err("on its word");
        assert!(refused.message().contains("stand by"));
        do_it(&nas, "buy", "", None, "20");
        let asked = change(&nas, &bid, now_unix());
        let asked = asked.unwrap_or_else(|failure| panic!("{}", failure.message()));
        assert!(
            asked["ask"]["count"].is_string(),
            "bound before it was told"
        );
        assert_eq!(asked["wanted"][0]["bids"], 0, "{asked}");
        let shown = do_it(&nas, "bid", want, None, "3000");
        assert_eq!(shown["wanted"][0]["leading"], true, "{shown}");
        assert_eq!(shown["wanted"][0]["record"]["failed"], 0, "{shown}");
        println!("{}", render(&shown));
        let shown = to_json(&bob, now_unix()).expect("shown");
        assert_eq!(shown["wants"][0]["bids"], 1, "{shown}");
        assert!(shown["wants"][0]["best"].is_null(), "of one place");
        println!("{}", render(&shown));
    });
}
