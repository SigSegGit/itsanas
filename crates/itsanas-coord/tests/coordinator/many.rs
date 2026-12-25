//! Three coordinators on loopback, each answering everybody.

use itsanas_coord::claim::Deletion;
use itsanas_coord::directory::Founding;
use itsanas_coord::many::fact::What;
use itsanas_coord::many::join;
use itsanas_ledger::{Entry, Seat, Seats, SignedEntry, Terms, Trust};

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

struct Site {
    keys: DeviceKeys,
    directory: Directory,
    address: std::net::SocketAddr,
    stop: AtomicBool,
    running: AtomicBool,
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
        let server = CoordServer::bind(self.address)
            .expect("bind")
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
            cashier: first.keys.device_id(),
            commission_per_mille: 100,
            least_payout: 25_000_000,
            rehearsal: true,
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
                amount: 20_000_000,
                reference: "test-1".to_owned(),
            },
        );
        let offer = SignedEntry::member(
            &chain,
            &host,
            Entry::Offer {
                device: device(11).device_id(),
                bytes: 10_000_000_000,
                price: 5_000_000,
                until_unix: clock() + 40 * 86_400,
                country: None,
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
            matches!(answer, Response::Offers(rows) if rows.len() == 1 && rows[0].id == id)
        });
        let take = Entry::Take {
            offer: id,
            bytes: 2_000_000_000,
            periods: 1,
            price: 5_000_000,
            nonce: 1,
        };
        let take = SignedEntry::member(&chain, &buyer, take);
        assert_eq!(
            sites[2].ask(&device(12), &Request::Book(Box::new(take))),
            Response::Done
        );
        eventually("both see the lease, wherever they ask", || {
            [(0, 11), (1, 12)].iter().all(|(site, machine)| {
                let answer = sites[*site].ask(&device(*machine), &Request::Ledger);
                matches!(answer, Response::Ledger(Some(view)) if view.leases.len() == 1)
            })
        });
    });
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
            amount: count * itsanas_ledger::book::EURO,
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
            wallet(&sites[2]).1.free == 60 * itsanas_ledger::book::EURO
        });
        let cash = SignedEntry::member(
            &wallet(&sites[2]).0,
            &ana,
            Entry::Cash {
                amount: 40 * itsanas_ledger::book::EURO,
                nonce: 1,
            },
        );
        let asked = Request::Book(Box::new(cash));
        assert_eq!(sites[2].ask(&machine, &asked), Response::Done);
        eventually("it is paid out", || {
            let wallet = wallet(&sites[1]).1;
            wallet.leaving == 0 && wallet.free == 20 * itsanas_ledger::book::EURO
        });
    });
}
