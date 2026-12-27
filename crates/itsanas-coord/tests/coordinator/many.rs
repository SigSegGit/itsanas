//! Three coordinators on loopback, each answering everybody.

use itsanas_coord::claim::Deletion;
use itsanas_coord::directory::{Founding, SETTLED_AFTER};
use itsanas_coord::lands::Lands;
use itsanas_coord::many::fact::What;
use itsanas_coord::many::join;
use itsanas_coord::place::Place;
use itsanas_coord::protocol::PlaceRow;
use itsanas_ledger::book::{Currency, Price, TOKEN};
use itsanas_ledger::{Entry, Hash, Seat, Seats, SignedEntry, Terms, Trust};

use super::*;

const PATIENCE: Duration = Duration::from_secs(40);

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn eventually(what: &str, mut holds: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < until, "not in time: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn loopback_in_portugal() -> Lands {
    let mut lands = Lands::default();
    lands.add("test|PT|ipv4|127.0.0.0|16777216|20200101|allocated");
    lands
}

struct Site {
    keys: DeviceKeys,
    directory: Directory,
    address: std::net::SocketAddr,
    stop: AtomicBool,
    running: AtomicBool,
    /// Holds the port until the coordinator first takes it: given back at once,
    /// another test on a busy machine had it.
    port: std::sync::Mutex<Option<std::net::TcpListener>>,
    _dir: tempfile::TempDir,
}

impl Site {
    fn new(seed: u8) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let directory = Directory::open(dir.path().join("directory.redb")).unwrap();
        // A port of its own for good: it comes back at the same address.
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        Self {
            keys: device(seed),
            directory,
            address: probe.local_addr().unwrap(),
            stop: AtomicBool::new(false),
            running: AtomicBool::new(false),
            port: std::sync::Mutex::new(Some(probe)),
            _dir: dir,
        }
    }

    fn seat(&self) -> Seat {
        Seat {
            device: self.keys.device_id(),
            address: self.address.to_string(),
        }
    }

    fn start<'s>(&'s self, scope: &'s std::thread::Scope<'s, '_>) {
        self.stop.store(false, Ordering::Relaxed);
        self.running.store(true, Ordering::Relaxed);
        drop(self.port.lock().unwrap().take());
        let began = Instant::now();
        let server = loop {
            // Between a stop and a start somebody may pass there.
            match CoordServer::bind(self.address) {
                Ok(server) => break server,
                Err(error) if began.elapsed() > Duration::from_secs(20) => panic!("bind: {error}"),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let server = server
            .with_lands(loopback_in_portugal())
            .with_unasked_probes(None);
        scope.spawn(move || {
            let ended = server.serve_until(&self.directory, &self.keys, &self.stop, |line| {
                eprintln!("{}: {line}", self.address);
            });
            drop(server);
            self.running.store(false, Ordering::Relaxed);
            ended.expect("serve");
        });
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        eventually("the coordinator stops", || {
            !self.running.load(Ordering::Relaxed)
        });
    }

    fn ask(&self, as_device: &DeviceKeys, request: &Request) -> Response {
        CoordClient::connect(self.address, as_device, Some(self.keys.device_id()))
            .expect("dial")
            .ask(request)
            .expect("an answer")
    }

    fn knows(&self, name: &str) -> bool {
        self.directory.account(name).unwrap().is_some()
    }

    fn votes_with(&self) -> usize {
        self.directory
            .chain()
            .unwrap()
            .map_or(0, |chain| chain.seats.all().len())
    }
}

struct StopAll<'a>(&'a [Site]);

impl Drop for StopAll<'_> {
    fn drop(&mut self) {
        for site in self.0 {
            site.stop.store(true, Ordering::Relaxed);
        }
    }
}

fn registration(who: &UserKeys, name: &str) -> Request {
    Request::Register(Box::new(
        Registration {
            username: name.to_owned(),
            user: who.public(),
            issued_unix: clock(),
        }
        .sign(who),
    ))
}

fn enrolment(who: &UserKeys, machine: &DeviceKeys) -> Request {
    Request::Claim(Box::new(
        NodeClaim {
            owner: who.user_id(),
            device: machine.device_id(),
            pledged_bytes: 50_000_000_000,
            issued_unix: clock(),
            revoked: false,
        }
        .sign(who),
    ))
}

/// Three coordinators: the first had members before the others came.
fn with_three(body: impl for<'s> FnOnce(&'s [Site], &'s std::thread::Scope<'s, '_>)) {
    let sites = [Site::new(0xC0), Site::new(0xC1), Site::new(0xC2)];
    let first = &sites[0];
    enrol_in(&first.directory, &user(50), &device(50));
    first
        .directory
        .put_escrow(user(50).user_id(), b"sealed before")
        .unwrap();
    first
        .directory
        .set_escrow_enabled(user(50).user_id(), true)
        .unwrap();
    let founding = Founding {
        seats: Seats::new(vec![first.seat()], Trust::OneOperator).unwrap(),
        terms: Terms {
            copies: 1,
            unbacked: u64::MAX,
            ..Terms::rehearsed(first.keys.device_id())
        },
        at_unix: clock(),
        salt: [7; 16],
    };
    first
        .directory
        .found(founding, false, first.keys.device_id())
        .unwrap();
    for site in &sites[1..] {
        first
            .directory
            .file_order(What::Await(site.seat()))
            .unwrap();
    }
    std::thread::scope(|scope| {
        let _stop = StopAll(&sites);
        first.start(scope);
        eventually("the two others are awaited", || {
            first.directory.chain().unwrap().unwrap().awaited.len() == 2
        });
        for site in &sites[1..] {
            join(
                &site.directory,
                &site.keys,
                &first.address.to_string(),
                first.keys.device_id(),
            )
            .unwrap();
            site.start(scope);
        }
        eventually("all three vote", || {
            sites.iter().all(|site| site.votes_with() == 3)
        });
        body(&sites, scope);
    });
}

#[test]
fn what_one_coordinator_is_told_every_one_answers() {
    with_three(|sites, _| {
        let (ana, machine) = (user(1), device(11));
        let answer = sites[1].ask(&machine, &registration(&ana, "ana"));
        assert!(matches!(answer, Response::Account(_)), "{answer:?}");
        let answer = sites[2].ask(&machine, &enrolment(&ana, &machine));
        assert_eq!(answer, Response::Done);
        for site in sites {
            eventually("it knows her machine", || {
                site.directory
                    .claim_for(machine.device_id())
                    .unwrap()
                    .is_some()
            });
        }
        let presence = Presence {
            device: machine.device_id(),
            address: "192.0.2.7:9".to_owned(),
            at_unix: clock(),
            head: 3,
        }
        .sign(&machine);
        let answer = sites[0].ask(&machine, &Request::Announce(Box::new(presence)));
        assert_eq!(answer, Response::Done);
        eventually("another coordinator says where it is", || {
            let peers = sites[2].ask(
                &machine,
                &Request::Peers {
                    user: ana.user_id(),
                },
            );
            matches!(peers, Response::Peers(list) if list.len() == 1)
        });
        // Those of before the others came, and their recovery.
        for site in &sites[1..] {
            let name = format!("member-{}", device(50).device_id().short());
            assert!(site.knows(&name));
            eventually("the sealed blob came along", || {
                site.directory.escrow(&name).unwrap().as_deref()
                    == Some(b"sealed before".as_slice())
            });
        }
    });
}

#[test]
fn one_coordinator_down_stops_nobody_and_it_catches_up() {
    with_three(|sites, scope| {
        sites[0].stop();
        for (seed, name) in [(1, "ana"), (2, "bo"), (3, "cleo")] {
            let site = &sites[1 + usize::from(seed) % 2];
            let answer = site.ask(&device(11), &registration(&user(seed), name));
            assert!(matches!(answer, Response::Account(_)), "{name}: {answer:?}");
        }
        assert!(!sites[0].knows("cleo"));
        sites[0].start(scope);
        eventually("the one that was down caught up", || sites[0].knows("cleo"));
        let answer = sites[0].ask(&device(11), &registration(&user(4), "ana"));
        assert!(matches!(answer, Response::Refused(why) if why.contains("already registered")));
    });
}

#[test]
fn red_team_a_coordinator_alone_admits_nobody_and_still_answers() {
    with_three(|sites, scope| {
        sites[1].stop();
        sites[2].stop();
        let answer = sites[0].ask(&device(11), &registration(&user(1), "ana"));
        assert!(
            matches!(&answer, Response::Refused(why) if why.contains("have not agreed yet")),
            "{answer:?}"
        );
        assert!(!sites[0].knows("ana"));
        let name = format!("member-{}", device(50).device_id().short());
        let answer = sites[0].ask(&device(50), &Request::Lookup { username: name });
        assert!(matches!(answer, Response::Account(_)));
        sites[1].start(scope);
        eventually("with a second one it goes through", || {
            let answer = sites[0].ask(&device(11), &registration(&user(1), "ana"));
            matches!(answer, Response::Account(_))
        });
    });
}

#[test]
fn red_team_one_name_asked_of_two_coordinators_at_once_has_one_owner() {
    with_three(|sites, _| {
        for round in 0..4u8 {
            let name = format!("wanted-{round}");
            let answers: Vec<Response> = std::thread::scope(|asking| {
                let asked: Vec<_> = (0..3u8)
                    .map(|i| {
                        let (name, site) = (&name, &sites[usize::from(i)]);
                        let who = user(100 + round * 3 + i);
                        asking.spawn(move || site.ask(&device(20 + i), &registration(&who, name)))
                    })
                    .collect();
                asked.into_iter().map(|one| one.join().unwrap()).collect()
            });
            let won = answers
                .iter()
                .filter(|answer| matches!(answer, Response::Account(_)))
                .count();
            assert_eq!(won, 1, "{answers:?}");
            eventually("all name the same owner", || {
                let owners: Vec<_> = sites
                    .iter()
                    .map(|site| site.directory.account(&name).unwrap().map(|a| a.user.id))
                    .collect();
                owners[0].is_some() && owners.iter().all(|owner| *owner == owners[0])
            });
        }
    });
}

#[test]
fn an_account_deleted_at_one_is_deleted_at_all() {
    with_three(|sites, _| {
        let ana = user(1);
        let answer = sites[0].ask(&device(11), &registration(&ana, "ana"));
        assert!(matches!(answer, Response::Account(_)));
        let gone = Deletion {
            user: ana.user_id(),
            username: "ana".to_owned(),
            at_unix: clock(),
        }
        .sign(&ana);
        let answer = sites[1].ask(&device(11), &Request::DeleteAccount(Box::new(gone)));
        assert_eq!(answer, Response::Done);
        for site in sites {
            eventually("it is gone", || !site.knows("ana"));
            let users = vec![ana.user_id()];
            let answer = site.ask(&device(11), &Request::Deleted { users });
            assert!(matches!(answer, Response::Deleted(list) if list.len() == 1));
        }
    });
}

#[test]
fn red_team_a_stranger_is_no_coordinator() {
    with_three(|sites, _| {
        let answer = sites[0].ask(&device(99), &Request::State { part: 0 });
        assert!(matches!(answer, Response::Refused(_)), "{answer:?}");
        let answer = sites[0].ask(&device(99), &Request::Seats);
        assert!(matches!(answer, Response::Seats(list) if list.len() == 3));
        assert!(
            join(
                &Site::new(0x99).directory,
                &device(99),
                &sites[0].address.to_string(),
                sites[0].keys.device_id(),
            )
            .is_err()
        );
    });
}

/// What a machine says, and where its address is, wherever it is asked; and a
/// machine that says another country every hour is refused. Sabotages: forget
/// the last country once it is taken back; do not note the address.
#[test]
fn red_team_a_machine_says_one_country_and_its_address_is_seen_beside_it() {
    with_three(|sites, _| {
        let (host, asker) = (device(11), device(12));
        for (who, machine, name) in [(user(1), &host, "ana"), (user(2), &asker, "bo")] {
            sites[0].ask(machine, &registration(&who, name));
            let enrolled = sites[0].ask(machine, &enrolment(&who, machine));
            assert_eq!(enrolled, Response::Done);
        }
        let row = |site: &Site| {
            let devices = vec![host.device_id()];
            match site.ask(&asker, &Request::Places { devices }) {
                Response::Places(rows) => rows.first().copied(),
                other => panic!("unexpected: {other:?}"),
            }
        };
        assert_eq!(row(&sites[0]), None, "nothing is known yet");
        // Its address was there yesterday already.
        sites[0]
            .directory
            .note_seen_in(host.device_id(), "PT".parse().ok(), clock() - SETTLED_AFTER)
            .unwrap();
        let presence = Presence {
            device: host.device_id(),
            address: "192.0.2.7:9".to_owned(),
            at_unix: clock(),
            head: 0,
        }
        .sign(&host);
        sites[0].ask(&host, &Request::Announce(Box::new(presence)));

        let began = clock();
        let say = |country: Option<&str>, after: u64| {
            let place = Place {
                device: host.device_id(),
                country: country.map(|code| code.parse().unwrap()),
                at_unix: began + after,
            };
            sites[0].ask(&host, &Request::Place(Box::new(place.sign(&host))))
        };
        assert_eq!(say(Some("FR"), 0), Response::Done);
        assert_eq!(say(None, 1), Response::Done);
        assert!(matches!(say(Some("ES"), 2), Response::Refused(_)), "moved");
        assert_eq!(say(Some("FR"), 3), Response::Done, "its own again");
        let country = |row: PlaceRow| {
            let said = row.country(clock() + 3).map(|at| at.to_string());
            (said, row.seen.map(|at| at.to_string()))
        };
        eventually("every coordinator knows both", || {
            let known = row(&sites[2]).map(country);
            known == Some((Some("FR".to_owned()), Some("PT".to_owned())))
        });
    });
}

/// Sabotages: take a word said again for the one before; refuse what is asked
/// again and was done.
#[test]
fn room_offered_at_one_is_rented_at_another() {
    with_three(|sites, _| {
        let (host, buyer) = (user(1), user(2));
        for (who, machine, name) in [(&host, 11, "ana"), (&buyer, 12, "bo")] {
            let machine = device(machine);
            sites[0].ask(&machine, &registration(who, name));
            assert_eq!(
                sites[0].ask(&machine, &enrolment(who, &machine)),
                Response::Done
            );
        }
        let chain = sites[0].directory.chain().unwrap().unwrap().id;
        let paid_in = SignedEntry::cashier(
            &chain,
            &sites[0].keys,
            Entry::Deposit {
                to: buyer.user_id(),
                currency: Currency::Eur,
                cents: 2_000,
                reference: "test-1".to_owned(),
            },
        );
        let offer = SignedEntry::member(
            &chain,
            &host,
            Entry::Offer {
                device: device(11).device_id(),
                bytes: 10_000_000_000,
                price: Price::Asked(5_000 * TOKEN),
                until_unix: clock() + 40 * 86_400,
                nonce: 1,
            },
        );
        let id = offer.id(&chain);
        let presence = Presence {
            device: device(11).device_id(),
            address: "192.0.2.7:9".to_owned(),
            at_unix: clock(),
            head: 0,
        }
        .sign(&device(11));
        for (site, machine, request) in [
            (0, 11, Request::Announce(Box::new(presence))),
            (0, 12, Request::Book(Box::new(paid_in))),
            (1, 11, Request::Book(Box::new(offer))),
        ] {
            assert_eq!(sites[site].ask(&device(machine), &request), Response::Done);
        }
        eventually("the offer is listed", || {
            let answer = sites[2].ask(&device(12), &Request::Offers);
            matches!(answer, Response::Offers { offers, .. } if offers.len() == 1 && offers[0].id == id)
        });
        let take = Entry::Take {
            offers: vec![id],
            bytes: 2_000_000_000,
            periods: 1,
            most: 10_000 * TOKEN,
            renews: false,
            nonce: 1,
            fit: itsanas_ledger::book::Fit::default(),
        };
        let take = SignedEntry::member(&chain, &buyer, take);
        assert_eq!(
            sites[2].ask(&device(12), &Request::Book(Box::new(take))),
            Response::Done
        );
        let seen =
            |site: usize, machine: u8| match sites[site].ask(&device(machine), &Request::Ledger) {
                Response::Ledger(Some(view)) => view.leases.first().cloned(),
                other => panic!("{other:?}"),
            };
        eventually("both see the lease, wherever they ask", || {
            seen(0, 11).is_some() && seen(1, 12).is_some()
        });
        // The buyer changes its mind, and again: each word is another.
        let (lease, _) = seen(1, 12).unwrap();
        for (turn, on) in (0..).zip([true, false, true]) {
            let entry = Entry::Renew {
                lease,
                on,
                agreed: 0,
                turn,
            };
            let entry = Box::new(SignedEntry::member(&chain, &buyer, entry));
            // Asked twice, as when no answer came.
            for _ in 0..2 {
                let answer = sites[2].ask(&device(12), &Request::Book(entry.clone()));
                assert_eq!(answer, Response::Done, "{turn}");
            }
        }
        eventually("the last word holds", || {
            seen(0, 11).is_some_and(|(_, lease)| lease.renews && lease.turns == (0, 3))
        });
        host_shows_what_it_holds(&sites[1], &buyer);
    });
}

/// Machine 11 holds a chunk for `buyer`, and shows `site` what it asks of it.
/// Sabotages: let anybody say what a host holds; take a proof twice for two
/// places; say where to look before the day comes; leave the host to find out
/// alone what its buyer signed last.
fn host_shows_what_it_holds(site: &Site, buyer: &UserKeys) {
    use itsanas_crypto::ChunkId;
    use itsanas_crypto::held::{Held, Proof, Span, pieces_of};

    let chunk = vec![7; 100_000];
    let address = ChunkId::from_bytes([3; 32]);
    let whole = Span::chunk(&address, chunk.len() as u64, &pieces_of(&chunk));
    let held = |owner: &UserKeys, host: u8, epoch: u32| {
        let held = Held {
            owner: owner.user_id(),
            device: device(host).device_id(),
            epoch,
            root: whole.hash,
            bytes: whole.bytes,
            begun_unix: 1,
        };
        Request::Held(Box::new(held.sign(&device(host)).agree(owner, Vec::new())))
    };
    let tell = |machine: u8, what: &Request| match site.ask(&device(machine), what) {
        Response::Look { epoch, offsets } => Some((epoch, offsets)),
        Response::Refused(_) => None,
        other => panic!("{other:?}"),
    };
    let what = held(buyer, 11, 1);
    assert_eq!(tell(13, &what), None, "a stranger says it");
    assert_eq!(tell(12, &held(buyer, 12, 1)), None, "no room is let there");
    let (_, places) = tell(12, &what).expect("its buyer says it");
    assert_eq!(places.len(), 4);
    let same = Some((1, places));
    assert_eq!(tell(11, &what), same, "the same all day");
    // The buyer signs what comes next, and never tells the host: it is told
    // here what to prove.
    let (epoch, places) = tell(12, &held(buyer, 11, 2)).expect("its buyer says it");
    assert_eq!((epoch, places.len()), (2, 4));
    assert_eq!(tell(11, &what), Some((2, places.clone())));

    let show = |machine: u8, places: &[u64]| {
        let proof = |at: &u64| Proof::new(address, &chunk, *at, Vec::new()).unwrap();
        let proofs = places.iter().map(proof).collect();
        let owner = buyer.user_id();
        site.ask(&device(machine), &Request::Proved { owner, proofs })
    };
    let one = vec![places[0]; 4];
    assert!(matches!(show(11, &one), Response::Refused(_)));
    assert!(matches!(show(12, &places), Response::Refused(_)));
    assert!(matches!(show(11, &places[..3]), Response::Refused(_)));
    assert_eq!(show(11, &places), Response::Done);
    assert_eq!(tell(11, &what), Some((2, Vec::new())), "nothing more today");
}

/// Money comes in at the cashier alone, every coordinator then says who has
/// it, and what a member asks out at another is paid out by the cashier.
#[test]
fn red_team_rehearsed_money_comes_in_and_goes_out_at_the_cashier_alone() {
    with_three(|sites, _| {
        let (ana, machine) = (user(1), device(11));
        let answer = sites[1].ask(&machine, &registration(&ana, "ana"));
        assert!(matches!(answer, Response::Account(_)), "{answer:?}");
        assert_eq!(
            sites[1].ask(&machine, &enrolment(&ana, &machine)),
            Response::Done
        );
        let euros = |count: u64| Request::PayIn {
            currency: Currency::Eur,
            cents: count * 100,
        };
        let refusals = std::cell::RefCell::new(Vec::new());
        let paid = |site: &Site, count| match site.ask(&machine, &euros(count)) {
            Response::PayIn(None) => true,
            Response::Refused(why) => {
                refusals.borrow_mut().push(why);
                false
            }
            other => panic!("{other:?}"),
        };
        eventually("the cashier knows her", || paid(&sites[0], 60));
        assert!(!paid(&sites[1], 60), "paid in elsewhere");
        let why = refusals.borrow().last().cloned().unwrap();
        assert!(why.contains("another coordinator takes"), "{why}");
        assert!(!paid(&sites[0], 101), "more than one payment may bring");

        let wallet = |site: &Site| match site.ask(&machine, &Request::Ledger) {
            Response::Ledger(Some(view)) => (view.chain, view.wallet),
            other => panic!("{other:?}"),
        };
        eventually("another says what she has", || {
            wallet(&sites[2]).1.free == 60_000 * TOKEN
        });
        let cash = SignedEntry::member(
            &wallet(&sites[2]).0,
            &ana,
            Entry::Cash {
                amount: 40_000 * TOKEN,
                currency: Currency::Eur,
                nonce: 1,
            },
        );
        let asked = Request::Book(Box::new(cash));
        assert_eq!(sites[2].ask(&machine, &asked), Response::Done);
        eventually("it is paid out", || {
            let wallet = wallet(&sites[1]).1;
            wallet.leaving == 0 && wallet.free == 20_000 * TOKEN
        });
    });
}

/// The operator moves the till to another coordinator; from then on that one
/// alone takes payments. Sabotage: leave the cashier the founding named.
#[test]
fn red_team_the_till_moves_to_the_coordinator_the_operator_names() {
    with_three(|sites, scope| {
        three_people(&sites[0]);
        let cashier = |site: &Site| {
            let chain = site.directory.chain().unwrap().unwrap();
            chain.terms.cashier
        };
        let (first, second) = (&sites[0], &sites[1]);
        first.stop();
        first
            .directory
            .file_order(What::Cashier(second.keys.device_id()))
            .unwrap();
        first.start(scope);
        eventually("every one knows the new cashier", || {
            sites
                .iter()
                .all(|site| cashier(site) == second.keys.device_id())
        });
        let pay = |site: &Site| {
            let request = Request::PayIn {
                currency: Currency::Usd,
                cents: 11_600,
            };
            let small = Request::PayIn {
                currency: Currency::Usd,
                cents: 5_800,
            };
            let most = site.ask(&device(12), &request);
            assert!(matches!(most, Response::Refused(_)), "over the most");
            site.ask(&device(12), &small)
        };
        let old = pay(first);
        assert!(matches!(old, Response::Refused(_)), "{old:?}");
        eventually("the new one knows bo", || {
            pay(second) == Response::PayIn(None)
        });
    });
}

type Person = (UserKeys, u8, &'static str);

/// Three accounts of a machine each.
fn three_people(site: &Site) -> [Person; 3] {
    let people = [
        (user(1), 11, "ana"),
        (user(2), 12, "bo"),
        (user(3), 13, "cy"),
    ];
    for (who, machine, name) in &people {
        let machine = device(*machine);
        site.ask(&machine, &registration(who, name));
        let enrolled = site.ask(&machine, &enrolment(who, &machine));
        assert_eq!(enrolled, Response::Done);
    }
    people
}

/// Two gigabytes of the machine of `person`, for two months.
fn offer_of(site: &Site, (who, machine, _): &Person, price: u64, nonce: u64) -> Hash {
    let chain = site.directory.chain().unwrap().unwrap().id;
    let entry = Entry::Offer {
        device: device(*machine).device_id(),
        bytes: 2_000_000_000,
        price: Price::Asked(price),
        until_unix: clock() + 60 * 86_400,
        nonce,
    };
    let entry = SignedEntry::member(&chain, who, entry);
    let id = entry.id(&chain);
    let answer = site.ask(&device(*machine), &Request::Book(Box::new(entry)));
    assert_eq!(answer, Response::Done);
    id
}

/// THE ATTACK: one person, two accounts, two machines in one home, and both
/// copies of somebody. An address of theirs in common says so, whichever it is
/// said with; one of an overlay or a carrier says nothing. Sabotage: read an
/// address as one, when a machine says several.
#[test]
fn red_team_two_machines_of_one_home_are_known_for_it() {
    with_three(|sites, _| {
        let site = &sites[0];
        let people = three_people(site);
        let said = [
            "203.0.113.7:9797,[2a01:db8:1:2::1]:9797",
            "100.70.1.1:9797,[2a01:db8:1:2::2]:9797",
            "100.70.1.2:9797,203.0.113.8:9797",
        ];
        for ((_, machine, _), address) in people.iter().zip(said) {
            let machine = device(*machine);
            let presence = Presence {
                device: machine.device_id(),
                address: address.to_owned(),
                at_unix: clock(),
                head: 0,
            };
            let said = Request::Announce(Box::new(presence.sign(&machine)));
            assert_eq!(site.ask(&machine, &said), Response::Done);
        }
        let on = |at: usize| {
            let machine = device(people[at].1).device_id();
            site.directory.networks_of(machine).unwrap()
        };
        let alike = |one: usize, other: usize| on(one).iter().any(|it| on(other).contains(it));
        assert_eq!([0, 1, 2].map(|at| on(at).len()), [2, 1, 1]);
        assert!(alike(0, 1), "one IPv6 of theirs is of one home");
        assert!(!alike(0, 2) && !alike(1, 2), "an overlay is no home");
    });
}

/// Room asked for in one country is bid for by a machine that says it is
/// there, and by no other. Sabotages: take a bid from anywhere; from one seen
/// elsewhere.
#[test]
fn red_team_a_bid_comes_from_the_country_wanted() {
    with_three(|sites, _| {
        let second = &sites[1];
        let people = three_people(second);
        let chain = second.directory.chain().unwrap().unwrap().id;
        let paid_in = Request::PayIn {
            currency: Currency::Usd,
            cents: 5_800,
        };
        eventually("the cashier knows bo", || {
            sites[0].ask(&device(12), &paid_in) == Response::PayIn(None)
        });
        let in_portugal = |machine: u8| {
            let machine = device(machine);
            let place = Place {
                device: machine.device_id(),
                country: Some("PT".parse().unwrap()),
                at_unix: clock(),
            };
            let said = Request::Place(Box::new(place.sign(&machine)));
            assert_eq!(second.ask(&machine, &said), Response::Done);
        };
        in_portugal(11);
        let offers = [0, 2].map(|who| offer_of(second, &people[who], 5_000 * TOKEN, 1));
        let want = SignedEntry::member(
            &chain,
            &people[1].0,
            Entry::Want {
                copies: 1,
                bytes: 2_000_000_000,
                periods: 1,
                ceiling: 5_000 * TOKEN,
                fit: itsanas_ledger::book::Fit {
                    countries: ["PT".parse().unwrap()].into(),
                    ..itsanas_ledger::book::Fit::default()
                },
                closes_unix: clock() + 7_200,
                renews: false,
                nonce: 1,
            },
        );
        let id = want.id(&chain);
        let asked = Request::Book(Box::new(want));
        assert_eq!(second.ask(&device(12), &asked), Response::Done);
        let bid = |(who, machine, _): &Person, offer| {
            let entry = Entry::Bid {
                want: id,
                offer,
                price: 4_000 * TOKEN,
                instead: None,
            };
            let entry = SignedEntry::member(&chain, who, entry);
            second.ask(&device(*machine), &Request::Book(Box::new(entry)))
        };
        let elsewhere = |answer| match answer {
            Response::Refused(why) => why.contains("countries wanted"),
            _ => false,
        };
        assert!(elsewhere(bid(&people[2], offers[1])), "it says nothing");
        in_portugal(13);
        for ago in [SETTLED_AFTER, 0] {
            let liar = device(13).device_id();
            second
                .directory
                .note_seen_in(liar, "RU".parse().ok(), clock() - ago)
                .unwrap();
        }
        assert!(elsewhere(bid(&people[2], offers[1])), "seen elsewhere");
        assert_eq!(bid(&people[0], offers[0]), Response::Done);
        eventually("another lists it with the best bid", || {
            let answer = sites[2].ask(&device(13), &Request::Offers);
            matches!(answer, Response::Offers { wants, .. }
                if wants.len() == 1
                    && wants[0].0 == id
                    && wants[0].1.best.iter().any(|best| best.price == 4_000 * TOKEN))
        });
    });
}

/// Room asked for on a machine that is there nine tenths of the time is not
/// for one nobody looked for, nor for one found there half the time.
/// Sabotage: take the bid of a machine whatever the probes found.
#[test]
fn red_team_a_bid_comes_from_a_machine_that_was_there_as_wanted() {
    with_three(|sites, _| {
        let site = &sites[0];
        let people = three_people(site);
        announce_all(site, &people);
        let chain = site.directory.chain().unwrap().unwrap().id;
        let paid_in = Request::PayIn {
            currency: Currency::Eur,
            cents: 5_800,
        };
        assert_eq!(site.ask(&device(12), &paid_in), Response::PayIn(None));
        let offers = [0, 2].map(|who| offer_of(site, &people[who], 5_000 * TOKEN, 1));
        let want = SignedEntry::member(
            &chain,
            &people[1].0,
            Entry::Want {
                copies: 1,
                bytes: 1_000_000_000,
                periods: 1,
                ceiling: 5_000 * TOKEN,
                fit: itsanas_ledger::book::Fit {
                    least_there: 900,
                    ..itsanas_ledger::book::Fit::default()
                },
                closes_unix: clock() + 7_200,
                renews: false,
                nonce: 1,
            },
        );
        let id = want.id(&chain);
        let asked = Request::Book(Box::new(want));
        assert_eq!(site.ask(&device(12), &asked), Response::Done);
        let bid = |(who, machine, _): &Person, offer| {
            let entry = Entry::Bid {
                want: id,
                offer,
                price: 4_000 * TOKEN,
                instead: None,
            };
            let entry = SignedEntry::member(&chain, who, entry);
            site.ask(&device(*machine), &Request::Book(Box::new(entry)))
        };
        let refused = |answer| match answer {
            Response::Refused(why) => why.contains("as much as is wanted"),
            _ => false,
        };
        assert!(refused(bid(&people[0], offers[0])), "never looked for");
        let day = u32::try_from(clock() / 86_400).unwrap();
        for probe in 0..200 {
            for (machine, seen) in [(11, true), (13, probe % 2 == 0)] {
                let machine = device(machine).device_id();
                site.directory.record_probe(machine, day, seen).unwrap();
            }
        }
        assert!(refused(bid(&people[2], offers[1])), "half the time");
        assert_eq!(bid(&people[0], offers[0]), Response::Done);
        let Response::Offers { offers, wants } = site.ask(&device(12), &Request::Offers) else {
            panic!("no list");
        };
        assert_eq!(wants[0].1.fit.least_there, 900);
        let there = |machine| {
            let machine = device(machine).device_id();
            let mut rows = offers.iter();
            let row = rows.find(|row| row.offer.device == machine);
            row.and_then(|row| row.there)
        };
        assert!(there(11).is_some_and(|there| there > 950));
        assert!(there(13).is_some_and(|there| (400..500).contains(&there)));
    });
}

fn announce_all(site: &Site, people: &[Person]) {
    for (_, machine, _) in people {
        let at = format!("192.0.2.{machine}:9");
        let machine = device(*machine);
        let presence = Presence {
            device: machine.device_id(),
            address: at,
            at_unix: clock(),
            head: 0,
        };
        let presence = Request::Announce(Box::new(presence.sign(&machine)));
        assert_eq!(site.ask(&machine, &presence), Response::Done);
    }
}

/// THE ATTACK: an account fills the list with the cheapest offers there are,
/// and nobody sees the others. Sabotage: list all of one account.
#[test]
fn red_team_one_account_does_not_fill_the_list_of_offers() {
    with_three(|sites, _| {
        let site = &sites[0];
        let people = three_people(site);
        announce_all(site, &people);
        for nonce in 0..12 {
            offer_of(site, &people[0], TOKEN, nonce);
        }
        offer_of(site, &people[1], 5_000 * TOKEN, 0);
        let Response::Offers { offers, .. } = site.ask(&device(12), &Request::Offers) else {
            panic!("no list");
        };
        let of = |who: &UserKeys| {
            let who = who.user_id();
            offers.iter().filter(|row| row.offer.host == who).count()
        };
        assert_eq!((of(&people[0].0), of(&people[1].0)), (8, 1));
    });
}
