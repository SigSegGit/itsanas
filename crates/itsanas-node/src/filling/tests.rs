//! Room rented on a real machine over a real socket: filled, given up to what
//! the account keeps there, and left when it is lost.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use itsanas_crypto::ChunkId;
use itsanas_net::{PeerServer, PeerService, Pledge, Room};
use itsanas_store::{Store, Vault};

use super::*;

const ROOM: u64 = 4 << 20;
const NOW: u64 = 1_800_000_000;

struct Two {
    dir: tempfile::TempDir,
    host: Node,
    buyer: Node,
    /// What the host lets it have.
    room: u64,
    now: u64,
    asked: Asked,
    /// Its machine is overloaded.
    strained: bool,
}

/// What the host was asked, in order: `s` to store a chunk, `h` what it holds.
/// It refuses to say so the `refuses`th time.
#[derive(Default)]
struct Asked {
    all: Mutex<String>,
    refuses: Option<usize>,
}

/// One machine speaks for one account, which rents `room`.
struct Lets<'a> {
    device: DeviceId,
    owner: UserId,
    room: u64,
    asked: &'a Asked,
}

impl itsanas_net::Owners for Lets<'_> {
    fn may_read(&self, _: DeviceId, _: UserId) -> bool {
        true
    }
    fn present(&self, _: DeviceId, _: &[u8], _: &Vault) -> std::result::Result<(), String> {
        Ok(())
    }
    fn admits(
        &self,
        caller: DeviceId,
        owner: UserId,
        incoming: u64,
        _: &Store,
        vault: &Vault,
        _: u64,
    ) -> std::result::Result<(), String> {
        self.asked.all.lock().unwrap().push('s');
        let held = vault.held_bytes_for(owner).unwrap();
        if self.speaks_for(caller, owner) && held + incoming <= self.room {
            return Ok(());
        }
        let mut need = (held + incoming).saturating_sub(self.room);
        if self.speaks_for(caller, owner) {
            need -= need.min(vault.evict_marked(owner, need, NOW).unwrap());
        }
        if need == 0 {
            Ok(())
        } else {
            Err(itsanas_net::ACCOUNT_FULL.to_owned())
        }
    }
    fn speaks_for(&self, caller: DeviceId, owner: UserId) -> bool {
        let times = self.asked.all.lock().unwrap().matches('h').count();
        (caller, owner) == (self.device, self.owner) && self.asked.refuses != Some(times)
    }
    fn room_given(&self, _: DeviceId) -> Room {
        let mut asked = self.asked.all.lock().unwrap();
        asked.push('h');
        Room {
            bytes: self.room,
            ..Room::default()
        }
    }
}

struct Stop<'a>(&'a AtomicBool, std::net::SocketAddr);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.1);
    }
}

impl Two {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let node = |name: &str| {
            Node::create(&dir.path().join(name), "a passphrase for a test", name)
                .unwrap()
                .0
        };
        let two = Self {
            host: node("host"),
            buyer: node("buyer"),
            dir,
            room: ROOM,
            now: NOW,
            asked: Asked::default(),
            strained: false,
        };
        two.rents(NOW + 90 * DAY, NOW + 90 * DAY);
        two
    }

    /// The lease ends at `until`, as was `known` then.
    fn rents(&self, until: u64, known: u64) {
        let line = format!(
            "at {known}\n{} {} {} {} {ROOM} {NOW} {until} 1\n",
            market::hex(&[1; 32]),
            self.host.store.owner().to_hex(),
            self.host.store.device_id().to_hex(),
            self.me().to_hex(),
        );
        std::fs::write(self.buyer.home.join("leases"), line).unwrap();
    }

    fn me(&self) -> UserId {
        self.buyer.store.owner()
    }

    fn held(&self) -> u64 {
        self.host.vault.held_bytes_for(self.me()).unwrap()
    }

    fn agreed(&self) -> Option<Agreed> {
        let told = self.host.vault.owners_told().unwrap();
        told.into_iter().find_map(|(_, agreed)| agreed)
    }

    fn speak<T>(&self, body: impl FnOnce(&mut PeerClient) -> T) -> T {
        let server = PeerServer::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let lets = Lets {
            device: self.buyer.store.device_id(),
            owner: self.me(),
            room: self.room,
            asked: &self.asked,
        };
        let strained = AtomicBool::new(self.strained);
        let service = PeerService::new(&self.host.store, &self.host.vault, Pledge::gigabytes(1))
            .with_owners(&lets)
            .hosting_when_calm(&strained, || false);
        let shutdown = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let _ = server.serve_until(&service, &self.host.device, &shutdown);
            });
            let _stop = Stop(&shutdown, address);
            let mut client =
                PeerClient::connect(address, &self.buyer.device, self.me(), None).unwrap();
            body(&mut client)
        })
    }

    fn keep_full(&self, push: &PushReport) -> After {
        let now = self.now;
        self.speak(|client| {
            if !begin(&self.buyer, client, now).unwrap() {
                return After::Nothing;
            }
            keep_full(&self.buyer, client, push, &|| true, now).unwrap()
        })
    }

    fn gave_up(&self) -> bool {
        gave_up(&self.buyer.home, self.host.store.device_id())
    }

    /// A quiet session on each of `days`.
    fn days(&mut self, days: std::ops::Range<u64>) {
        for day in days {
            self.now = NOW + day * DAY;
            self.keep_full(&PushReport::default());
        }
    }

    /// The machine is asked on `day`, and says it cannot tell who asks: it
    /// knows of the room.
    fn is_not_known(&mut self, day: u64) {
        let times = self.asked.all.lock().unwrap().matches('h').count();
        self.asked.refuses = Some(times + 1);
        self.now = NOW + day * DAY;
        let (quiet, now) = (PushReport::default(), self.now);
        self.speak(|client| keep_full(&self.buyer, client, &quiet, &|| true, now).unwrap());
    }

    fn kept(&self) -> Kept {
        Kept::read(&self.buyer.home, self.host.store.device_id()).unwrap()
    }

    /// What `body` makes of the state a session starts in.
    fn session<T>(&self, body: impl FnOnce(&mut Session<'_>) -> T) -> T {
        let filler = self.buyer.user.filler(&self.host.store.device_id());
        let kept = Kept::read(&self.buyer.home, self.host.store.device_id());
        let window = kept.and_then(|kept| filler.read(&kept.agreed?.note));
        self.speak(|client| {
            body(&mut Session {
                node: &self.buyer,
                client,
                filler,
                window: window.unwrap_or_default(),
                over: false,
                now: self.now,
            })
        })
    }

    /// Chunks of the account as it seals them, all different.
    fn real(&self, count: u8) -> Vec<(ChunkId, Vec<u8>)> {
        let sealed = |seed| self.buyer.user.seal_chunk(&vec![seed; 32 << 10]).unwrap();
        (0..count).map(sealed).collect()
    }

    /// Have the host store `chunks` for the account.
    fn sends(&self, chunks: &[(ChunkId, Vec<u8>)]) {
        for (name, sealed) in chunks {
            self.host.vault.put_chunk(self.me(), name, sealed).unwrap();
        }
    }

    /// Keep `real` there as a round does, making room as it is refused.
    fn place(&self, real: &[(ChunkId, Vec<u8>)]) {
        let names: Vec<_> = real.iter().map(|(name, _)| *name).collect();
        let host = self.host.store.device_id();
        self.buyer
            .store
            .record_stored_at(&names, &host, NOW)
            .unwrap();
        for _ in 0..40 {
            let mut push = PushReport::default();
            self.speak(|client| {
                let mut to_send = real.iter().cloned();
                let heard = |_, _, offer| {
                    if let Offer::Refused(why) = offer {
                        push.refused += 1;
                        push.refusals.count(why);
                    }
                    Ok(!matches!(offer, Offer::Refused(_)))
                };
                let next = || Ok(to_send.next());
                client.store_chunks(self.me(), next, heard).unwrap();
            });
            assert!(self.held() <= ROOM);
            if push.refused == 0 {
                return;
            }
            assert_eq!(self.keep_full(&push), After::MadeRoom);
        }
        panic!("the filler does not make room");
    }
}

/// Sabotages: fill with nothing; keep the filler when real chunks are refused;
/// let the host drop more than that.
#[test]
fn red_team_rented_room_is_full_from_the_first_and_makes_way_for_what_is_real() {
    let two = Two::new();
    let quiet = PushReport::default();
    assert_eq!(two.keep_full(&quiet), After::Nothing);
    let full = ROOM - slack(ROOM);
    let near = |bytes: u64| (full - slack(ROOM) / 4..=ROOM).contains(&bytes);
    assert!(near(two.held()), "{}", two.held());
    let first = two.agreed().expect("both signed");
    assert_eq!(first.held().bytes, two.held());

    two.keep_full(&quiet);
    assert_eq!(two.agreed().unwrap(), first, "signed again for nothing");

    // Three quarters of it is now the account's.
    let real = two.real(96);
    two.place(&real);
    let here = |id: &ChunkId| two.host.vault.has_chunk(two.me(), id).unwrap();
    assert!(real.iter().all(|(id, _)| here(id)), "a real chunk went");
    two.keep_full(&quiet);
    two.keep_full(&quiet);
    assert!(near(two.held()), "{}", two.held());
    assert_eq!(two.agreed().unwrap().held().bytes, two.held());
    assert!(!two.gave_up());

    // Another machine of the account knows it from the host's own word.
    let host = two.host.store.device_id();
    let known = Kept::read(&two.buyer.home, host).unwrap();
    std::fs::remove_file(path(&two.buyer.home, host)).unwrap();
    two.keep_full(&quiet);
    let again = Kept::read(&two.buyer.home, host).unwrap();
    assert_eq!(again.agreed, known.agreed);

    // Once the lease is over, only what is the account's is left.
    two.rents(NOW, NOW);
    for _ in 0..3 {
        two.keep_full(&quiet);
    }
    let sealed: usize = real.iter().map(|(_, sealed)| sealed.len()).sum();
    assert_eq!(two.held(), sealed as u64);
    // The host may forget what was said, and hold what is left as anybody's.
    assert!(is_closed(two.agreed().as_ref()));
    assert!(!path(&two.buyer.home, host).exists());
}

/// THE ATTACK: a host signs for the room and keeps other things in it.
/// Sabotages: never look; leave it on one bad answer; count one day twice.
#[test]
fn red_team_a_host_that_lost_what_filled_its_room_is_left() {
    let mut two = Two::new();
    two.days(0..1);
    let held = two.host.vault.chunks_for(two.me()).unwrap();
    for (index, address) in held.iter().enumerate() {
        if index % 8 != 0 {
            two.host.vault.remove_chunk(two.me(), address).unwrap();
        }
    }
    let signed = two.agreed();
    two.days(1..3);
    two.keep_full(&PushReport::default());
    assert!(!two.gave_up(), "on two bad days");
    two.days(3..4);
    assert!(two.gave_up());
    assert_eq!(two.agreed(), signed, "signed for less");
}

/// THE ATTACK: a host keeps nothing, and proves a tree of chunks it makes up.
/// Sabotage: take a proof for what it proves alone.
#[test]
fn red_team_a_tree_of_invented_chunks_is_not_signed() {
    let mut two = Two::new();
    two.days(0..1);
    let signed = two.agreed();
    let held = two.host.vault.chunks_for(two.me()).unwrap();
    for address in &held {
        let bytes = two.host.vault.get_chunk(two.me(), address).unwrap();
        let bytes = bytes.unwrap();
        two.host.vault.remove_chunk(two.me(), address).unwrap();
        // As much as before, or the weight alone would tell.
        let name = ChunkId::from_bytes(itsanas_crypto::message_digest("made up", &bytes));
        let made_up = vec![1; bytes.len()];
        two.host.vault.put_chunk(two.me(), &name, &made_up).unwrap();
    }
    two.days(1..4);
    assert_eq!(two.agreed(), signed);
    assert!(two.gave_up());
}

/// Sabotages: wait for ever; leave on the first refusal; never forgive.
#[test]
fn red_team_a_host_that_lets_room_and_gives_none_is_left() {
    let mut two = Two::new();
    two.room = 0;
    two.days(0..3);
    assert!(!two.gave_up());
    two.days(3..4);
    assert!(two.gave_up());
    two.room = ROOM;
    two.days(4..5);
    assert!(!two.gave_up(), "it does now");
    assert!(two.dir.path().exists());
}

/// THE ATTACK: a host takes a little, signs for that, and refuses the rest.
/// Sabotage: be content with what it signs.
#[test]
fn red_team_a_host_that_takes_little_of_its_room_is_left() {
    let mut two = Two::new();
    two.room = ROOM / 4;
    two.days(0..3);
    assert!(two.agreed().is_some_and(|it| it.held().bytes <= ROOM / 4));
    assert!(two.gave_up());
}

/// Overloaded for some days, a host has the room and takes nothing for now: it
/// is not one that lets room it does not have. For ever, it is. Sabotages:
/// take it for one with no room; believe it for ever.
#[test]
fn red_team_a_host_busy_for_some_days_is_not_left() {
    let mut two = Two::new();
    two.strained = true;
    two.days(0..5);
    assert_eq!(two.kept().failed, (0, 0), "busy is taken for full");
    two.strained = false;
    two.days(5..6);
    assert!(two.held() >= ROOM / 4 * 3);
    let mut two = Two::new();
    two.strained = true;
    two.days(0..8);
    assert!(two.gave_up(), "paid for ever for room it never gives");
}

/// THE ATTACK: a host says it still reads what it had, and is paid meanwhile.
/// Sabotage: wait for it as long as it says so.
#[test]
fn red_team_a_host_that_reads_for_ever_is_left() {
    let mut two = Two::new();
    let had = vec![7; 8 << 20];
    for seed in 0..20 {
        let name = ChunkId::from_bytes([seed; 32]);
        two.host.vault.put_chunk(two.me(), &name, &had).unwrap();
    }
    two.days(0..2);
    assert!(!two.gave_up());
    two.days(2..3);
    assert!(two.gave_up());
    assert_eq!(two.agreed(), None);
}

/// THE ATTACK: a host takes the filler and answers that it holds nothing, or
/// what was never signed. Sabotage: nothing to sign, nothing wrong.
#[test]
fn red_team_a_host_that_says_it_holds_nothing_is_left() {
    let two = Two::new();
    two.keep_full(&PushReport::default());
    let nothing = Stated {
        agreed: None,
        said: None,
        reading: false,
    };
    let mut kept = two.kept();
    let good = two.session(|session| session.sign(&mut kept, &nothing).unwrap());
    assert!(!good && kept.failed.0 == FAILED);
    let mut kept = Kept {
        sent: 1,
        ..Kept::default()
    };
    two.session(|session| session.sign(&mut kept, &nothing).unwrap());
    assert_eq!(kept.failed.0, FAILED);
    // Nothing was sent: nothing is missed.
    let mut kept = Kept::default();
    two.session(|session| session.sign(&mut kept, &nothing).unwrap());
    assert_eq!(kept.failed.0, 0);
}

/// THE ATTACK: a host answers that it has whatever it is asked about.
/// Sabotage: go on until it says no.
#[test]
fn red_team_a_host_that_has_everything_does_not_hold_the_session() {
    let two = Two::new();
    let filler = two.buyer.user.filler(&two.host.store.device_id());
    // Without an agreement, the session of this test begins at zero.
    for blank in filler.next(Window::default()).take(MAX_HAVE_BATCH * 3) {
        let (name, bytes) = (filler.address(blank.index), vec![0; 1]);
        two.host.vault.put_chunk(two.me(), &name, &bytes).unwrap();
    }
    two.session(|session| {
        session.fill(1 << 20, &|| true).unwrap();
        assert_eq!(session.window.to, MAX_HAVE_BATCH as u64);
        session.fill(1 << 20, &|| false).unwrap();
        assert_eq!(session.window.to, MAX_HAVE_BATCH as u64, "out of time");
    });
}

/// THE ATTACK: the host notes what comes before it is asked what it holds, and
/// what after: the account's, then the filler. Sabotage: ask in between.
#[test]
fn red_team_a_host_is_asked_nothing_between_real_chunks_and_filler() {
    let two = Two::new();
    let mut push = PushReport::default();
    two.speak(|client| {
        begin(&two.buyer, client, NOW).unwrap();
        let mut to_send = two.real(8).into_iter();
        let next = || Ok(to_send.next());
        let heard = |_, len, _| {
            push.chunks_accepted += 1;
            push.bytes_sent += len;
            Ok(true)
        };
        client.store_chunks(two.me(), next, heard).unwrap();
        keep_full(&two.buyer, client, &push, &|| true, NOW).unwrap();
    });
    let asked = two.asked.all.lock().unwrap().clone();
    // Those that came together were asked for once.
    assert!(asked.contains("ss"), "{asked}");
    assert_eq!(
        asked.trim_end_matches('h').matches('h').count(),
        1,
        "{asked}"
    );
    assert!(asked.starts_with('h'), "{asked}");
    assert!(two.held() <= ROOM - slack(ROOM) + (256 << 10));
}

/// A push went first, and nobody knows what of it was there before.
/// Sabotage: fill all the same.
#[test]
fn red_team_a_room_nobody_looked_at_is_not_filled_yet() {
    let two = Two::new();
    let quiet = PushReport::default();
    two.speak(|client| keep_full(&two.buyer, client, &quiet, &|| true, NOW).unwrap());
    assert_eq!(two.held(), 0);
    two.keep_full(&quiet);
    assert!(two.held() >= ROOM / 4 * 3);
}

/// The machine of a lease hears of it from the ledger, minutes later.
/// Sabotages: count that against it; wait for it for ever; send it the
/// account's own chunks meanwhile, which says how many there are.
#[test]
fn red_team_a_host_that_has_not_heard_of_the_lease_is_not_at_fault_yet() {
    let mut two = Two::new();
    let begins = |two: &mut Two, now, heard: bool| {
        let times = two.asked.all.lock().unwrap().matches('h').count();
        two.asked.refuses = (!heard).then_some(times + 1);
        two.speak(|client| begin(&two.buyer, client, now).unwrap())
    };
    assert!(!begins(&mut two, NOW, false), "nothing goes there yet");
    assert!(!two.gave_up());
    assert!(!path(&two.buyer.home, two.host.store.device_id()).exists());
    assert!(!begins(&mut two, NOW + HEARD_WITHIN - 1, false));
    assert!(
        begins(&mut two, NOW + HEARD_WITHIN, false),
        "it had its time"
    );
    assert_eq!(looked(&two.buyer.home, two.host.store.device_id()), None);
    // Rented once the session had begun: `begin` did not see it.
    two.asked.refuses = Some(two.asked.all.lock().unwrap().matches('h').count() + 1);
    let push = PushReport::default();
    two.speak(|client| keep_full(&two.buyer, client, &push, &|| true, NOW).unwrap());
    assert!(!path(&two.buyer.home, two.host.store.device_id()).exists());
    assert!(begins(&mut two, NOW, true));
    two.days(0..1);
    assert!(two.held() >= ROOM / 4 * 3);
    // More went there an hour later: what is said to be there was looked at then.
    let shown = |two: &Two| looked(&two.buyer.home, two.host.store.device_id()).unwrap();
    let before = shown(&two);
    two.now = NOW + 3600;
    let more = PushReport::default();
    two.speak(|client| {
        let mut real = two.real(3).into_iter();
        let next = || Ok(real.next());
        client
            .store_chunks(two.me(), next, |_, _, _| Ok(true))
            .unwrap();
        keep_full(&two.buyer, client, &more, &|| true, two.now).unwrap()
    });
    let after = shown(&two);
    assert!(
        // More or less: past the room rented, some of what filled it goes.
        after.held != before.held && after.passed == Some(two.now),
        "{after:?}"
    );
}

/// Sabotage: count the days it was away.
#[test]
fn red_team_a_silence_is_of_answers_not_of_time_away() {
    let mut two = Two::new();
    two.room = 0;
    two.days(0..1);
    two.now = NOW + 30 * DAY;
    assert!(!two.gave_up());
    two.keep_full(&PushReport::default());
    assert!(!two.gave_up());
}

/// The coordinator did not answer for days: the lease may have gone on.
/// Sabotage: believe what was read long ago.
#[test]
fn red_team_an_old_leases_file_empties_nothing() {
    let mut two = Two::new();
    two.days(0..1);
    let held = two.held();
    two.rents(NOW + DAY, NOW + DAY);
    two.days(3..4);
    assert_eq!(two.held(), held);
    std::fs::remove_file(two.buyer.home.join("leases")).unwrap();
    two.days(4..5);
    assert_eq!(two.held(), held);
    for day in 5..8 {
        two.rents(NOW + DAY, NOW + day * DAY);
        two.days(day..day + 1);
    }
    assert_eq!(two.held(), 0);
}

/// Sabotage: forget what the host was asked to let go of.
#[test]
fn red_team_a_session_cut_between_release_and_signature_is_not_a_short_host() {
    let mut two = Two::new();
    two.days(0..1);
    let signed = two.agreed().unwrap();
    let mut push = PushReport {
        refused: 1,
        ..PushReport::default()
    };
    push.refusals.count(Refusal::AccountFull);
    // Once what it holds, then what is left, which it does not say.
    let times = two.asked.all.lock().unwrap().matches('h').count();
    two.asked.refuses = Some(times + 2);
    two.keep_full(&push);
    assert_eq!(two.agreed().unwrap(), signed);
    two.asked.refuses = None;
    two.days(1..2);
    assert_eq!(two.kept().failed, (0, 0));
    assert!(two.agreed().unwrap().held().follows(signed.held()));
}

/// Two machines of the account fill the same room, each from what it knew.
/// Sabotage: forget what this one sent past the other's.
#[test]
fn red_team_two_machines_that_fill_one_room_lose_track_of_nothing() {
    let two = Two::new();
    two.keep_full(&PushReport::default());
    let later = two.agreed().unwrap();
    let mut kept = Kept::default();
    two.session(|session| {
        let known = session.window;
        let next: Vec<_> = session.filler.next(known).take(5).collect();
        session.window.to = next[4].index + 1;
        session.adopt(&mut kept, Some(&later));
        let more: u64 = next.iter().map(|blank| blank.bytes).sum();
        assert_eq!(session.window.bytes, known.bytes + more);
        assert_eq!(session.window.to, next[4].index + 1);
    });
    assert_eq!(kept.agreed, Some(later));
}

/// THE ATTACK: a host keeps one chunk of nothing as large as the room, under
/// the name of one the account really has there. Sabotage: take the name for
/// the bytes.
#[test]
fn red_team_a_real_name_over_other_bytes_is_not_signed() {
    let mut two = Two::new();
    two.days(0..1);
    let signed = two.agreed();
    let names: Vec<_> = two.real(4).into_iter().map(|(name, _)| name).collect();
    let host = two.host.store.device_id();
    let recorded = two.buyer.store.record_stored_at(&names, &host, NOW);
    recorded.unwrap();
    for address in &two.host.vault.chunks_for(two.me()).unwrap() {
        two.host.vault.remove_chunk(two.me(), address).unwrap();
    }
    let nothing = vec![0; usize::try_from(ROOM / 4).unwrap()];
    let made_up: Vec<_> = names.iter().map(|name| (*name, nothing.clone())).collect();
    two.sends(&made_up);
    two.days(1..4);
    assert_eq!(two.agreed(), signed);
    assert!(two.gave_up());
}

/// What another machine of the account sent there, this one may never have
/// heard of. Sabotage: count the names it does not know as made up.
#[test]
fn red_team_chunks_another_machine_sent_do_not_fail_the_host() {
    let mut two = Two::new();
    two.sends(&two.real(100));
    two.days(0..4);
    assert!(two.agreed().is_some(), "never signed");
    assert_eq!(two.kept().failed, (0, 0));
}

/// The host could not have the account's claim confirmed for days.
/// Sabotage: count that as any refusal.
#[test]
fn red_team_a_host_no_coordinator_answers_is_not_left() {
    let mut two = Two::new();
    two.days(0..1);
    for day in 1..5 {
        two.is_not_known(day);
    }
    assert_eq!(two.kept().failed, (0, 0));
    two.asked.refuses = None;
    two.days(5..6);
    for day in 6..11 {
        two.is_not_known(day);
    }
    assert_eq!(two.kept().failed, (0, 0), "days long past were counted");
}

/// THE ATTACK: a host paid for room it does not have answers every question
/// with the words of one no coordinator reaches. Sabotage: believe it for ever.
#[test]
fn red_team_a_host_that_never_knows_who_asks_is_left() {
    let mut two = Two::new();
    let host = two.host.store.device_id();
    // The first day the lease is news to it.
    for day in 0..8 {
        two.is_not_known(day);
        assert!(!gave_up(&two.buyer.home, host), "left on day {day}");
    }
    two.is_not_known(8);
    assert!(gave_up(&two.buyer.home, host));
}

/// The lease ended, and the host lets no room any more: what filled it is let
/// go of all the same, and only then is it forgotten which that was.
/// Sabotages: forget it at the first refusal; say nothing of the end when
/// nothing else changed.
#[test]
fn red_team_what_filled_a_room_goes_once_the_lease_is_over() {
    let mut two = Two::new();
    two.days(0..1);
    assert!(!is_closed(two.agreed().as_ref()));
    let host = two.host.store.device_id();
    two.room = 0;
    two.now = NOW + 40 * DAY;
    two.rents(NOW + DAY, two.now);
    // First it cannot tell who asks.
    let times = two.asked.all.lock().unwrap().matches('h').count();
    two.asked.refuses = Some(times + 1);
    let quiet = PushReport::default();
    let now = two.now;
    two.speak(|client| keep_full(&two.buyer, client, &quiet, &|| true, now).unwrap());
    assert!(path(&two.buyer.home, host).exists(), "nobody knows which");
    assert!(two.held() > 0);
    two.asked.refuses = None;
    two.keep_full(&quiet);
    assert_eq!(two.held(), 0);
    assert!(is_closed(two.agreed().as_ref()));
    assert!(!path(&two.buyer.home, host).exists());
}

/// Sabotage: say it is all gone when some is left.
#[test]
fn red_team_the_end_of_a_lease_is_told_once_nothing_fills_it() {
    let mut two = Two::new();
    two.days(0..1);
    two.session(|session| {
        let before = session.window.bytes;
        session.over = true;
        assert!(session.let_go(before / 2).unwrap());
        let left = session.filler.read(&session.note().unwrap()).unwrap();
        assert!(left.bytes > 0 && left.bytes < before);
        session.let_go(u64::MAX).unwrap();
        assert_eq!(session.note().unwrap(), Vec::<u8>::new());
        session.over = false;
        assert!(!session.note().unwrap().is_empty(), "the host may read it");
    });
}
