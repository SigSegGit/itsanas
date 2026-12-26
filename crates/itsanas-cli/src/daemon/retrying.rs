//! A session cut part-way is taken up again in seconds, not at the next
//! round: that one is five minutes off, an hour in application mode, and on a
//! poor Wi-Fi every round met a cut. Only the machine that was cut is dialled
//! again, and only a few times: the rounds go on regardless.

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use itsanas_crypto::DeviceId;
use itsanas_folder::{Folder, Watcher};
use itsanas_net::{Refusal, session::PushReport};
use itsanas_policy::Scope as PolicyScope;

use super::{pledge::local, reconciling::reconcile_once, round::sync_once, shutdown::halted};
use crate::{control::paused_on_disk, node::Node};

/// The wait after a first cut; each further one doubles it, up to [`LONGEST`].
const AFTER_CUT: Duration = Duration::from_secs(5);
/// The same after a refusal that time may lift (a coordinator the host could
/// not ask, its disk away): nothing is wrong with the line.
const AFTER_REFUSAL: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(15 * 60);
/// Tries before the machine is left to the rounds: a quarter of an hour of
/// cuts, an hour of refusals. One switched off is not dialled for ever.
const TRIES: u32 = 8;
/// What a session carried that says it did more than greet and ask.
pub(super) const MOVED: u64 = 128 * 1024;
/// Links kept: past it a new one is not. A round dials tens.
const MOST: usize = 256;

/// A machine as a round dials it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Link {
    pub(super) address: String,
    pub(super) through: Option<(DeviceId, String)>,
    pub(super) expect: Option<DeviceId>,
}

/// What to say of a session that did not end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Say {
    /// The first since it last went well: it is tried again soon.
    Again,
    /// Said already.
    Nothing,
    /// Never reached by this process: its own words.
    Unreached,
}

/// The links that went well, and those to dial again.
#[derive(Debug, Default)]
pub(super) struct Retries(BTreeMap<Link, Option<Wait>>);

#[derive(Clone, Copy, Debug)]
struct Wait {
    tried: u32,
    /// `None` once left to the rounds.
    due: Option<Instant>,
}

impl Retries {
    /// A session over `link` ended as it should. Whether it had been cut, and
    /// whether every link was: this machine's own network is back, and the
    /// others are due at once.
    pub(super) fn went_well(&mut self, link: &Link, now: Instant) -> (bool, bool) {
        let all_down = self.0.values().all(Option::is_some) && !self.0.is_empty();
        let was_cut = self.0.get(link).is_some_and(Option::is_some);
        if self.0.contains_key(link) || self.0.len() < MOST {
            self.0.insert(link.clone(), None);
        }
        if was_cut && all_down {
            for wait in self.0.values_mut().flatten() {
                *wait = Wait {
                    tried: 1,
                    due: Some(now),
                };
            }
        }
        (was_cut, was_cut && all_down)
    }

    /// A session over `link` never began (`None`), or was cut, having moved
    /// something or not. One that did starts the back-off again: a large file
    /// over a bad line goes on a piece at a time. A machine that never
    /// answered this process is left to the rounds: most are off.
    pub(super) fn cut(&mut self, link: &Link, moved: Option<bool>, now: Instant) -> Say {
        if moved.is_none() && !self.0.contains_key(link) {
            return Say::Unreached;
        }
        if moved == Some(true)
            && let Some(Some(wait)) = self.0.get_mut(link)
        {
            wait.tried = 0;
        }
        self.wait(link, AFTER_CUT, now)
    }

    /// `link` refused what was offered, for a reason time may lift.
    pub(super) fn refused(&mut self, link: &Link, now: Instant) {
        self.wait(link, AFTER_REFUSAL, now);
    }

    fn wait(&mut self, link: &Link, first: Duration, now: Instant) -> Say {
        if !self.0.contains_key(link) && self.0.len() >= MOST {
            return Say::Unreached;
        }
        let kept = self.0.entry(link.clone()).or_default();
        let tried = kept.map_or(0, |wait| wait.tried) + 1;
        let after = first
            .saturating_mul(1 << tried.min(16).saturating_sub(1))
            .min(LONGEST);
        let said = kept.is_some();
        *kept = Some(Wait {
            tried,
            due: (tried <= TRIES).then(|| now + after),
        });
        if said { Say::Nothing } else { Say::Again }
    }

    /// `peers`, those whose last session went well first and in their order:
    /// one that takes the connection and says nothing holds a round for the
    /// whole handshake, and the machines that answer do not wait behind it.
    pub(super) fn answering_first(&self, peers: &mut [String]) {
        let well = |peer: &String| {
            let link = Link {
                address: peer.clone(),
                through: None,
                expect: None,
            };
            self.0.get(&link).is_some_and(Option::is_none)
        };
        peers.sort_by_cached_key(|peer| !well(peer));
    }

    /// Forget a stranger's link: a device key is free, and one that answers
    /// and hangs up would be dialled again for it.
    pub(super) fn forget(&mut self, address: &str) {
        self.0.retain(|link, _| link.address != address);
    }

    /// The links to dial at `now`.
    pub(super) fn due(&self, now: Instant) -> Vec<Link> {
        self.0
            .iter()
            .filter(|(_, wait)| wait.and_then(|wait| wait.due).is_some_and(|due| due <= now))
            .map(|(link, _)| link.clone())
            .collect()
    }
}

/// The retries of `node`'s loop.
pub(super) fn retries(node: &Node) -> std::sync::MutexGuard<'static, Retries> {
    local(node)
        .retries
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether time alone may lift the refusals of `push`.
pub(super) fn may_pass(push: &PushReport) -> bool {
    matches!(
        push.refusal,
        Some(Refusal::Unconfirmed | Refusal::Away | Refusal::HostFailing)
    )
}

/// Dial again the machines whose last session was cut, once due. Whether one
/// answered; what it sent is then written out.
pub(super) fn dial_again(
    node: &Node,
    shutdown: &AtomicBool,
    folder: Option<&(Folder, Option<Watcher>)>,
    scope: PolicyScope,
) -> bool {
    if !scope.connects() || local(node).strained.load(Ordering::Relaxed) {
        return false;
    }
    let due = retries(node).due(Instant::now());
    let mut answered = false;
    for link in due {
        if halted(node, shutdown) {
            break;
        }
        let through = link.through.as_ref();
        answered |= sync_once(
            node,
            &link.address,
            through,
            link.expect,
            true,
            false,
            scope,
        )
        .is_some();
    }
    if answered && let Some((folder, _)) = folder.filter(|_| !paused_on_disk(&node.home)) {
        reconcile_once(node, folder, false);
    }
    answered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(address: &str) -> Link {
        Link {
            address: address.to_owned(),
            through: None,
            expect: None,
        }
    }

    /// The moments `link` is dialled again after a cut at `start`, all cut.
    fn tries(retries: &mut Retries, link: &Link, start: Instant) -> Vec<u64> {
        let mut at = Vec::new();
        for second in 0..7200 {
            let now = start + Duration::from_secs(second);
            if retries.due(now).contains(link) {
                at.push(second);
                retries.cut(link, None, now);
            }
        }
        at
    }

    /// Sabotage: wait for the next round, never double, or never give up.
    #[test]
    fn red_team_a_cut_is_retried_in_seconds_then_less_and_less_and_not_for_ever() {
        let start = Instant::now();
        let mut retries = Retries::default();
        let home = link("home:1");
        retries.went_well(&home, start);
        assert_eq!(retries.cut(&home, Some(false), start), Say::Again);
        let at = tries(&mut retries, &home, start);
        assert_eq!(at[..4], [5, 15, 35, 75], "{at:?}");
        assert_eq!(at.len(), TRIES as usize, "{at:?}");
        // A large file, a piece at a time: never given up while it moves.
        for _ in 0..3 * TRIES {
            retries.cut(&home, Some(true), start);
            assert_eq!(retries.due(start + AFTER_CUT), std::slice::from_ref(&home));
        }
    }

    /// Sabotage: keep the back-off of before the line came back.
    #[test]
    fn red_team_the_back_off_starts_again_once_the_line_is_back() {
        let start = Instant::now();
        let mut retries = Retries::default();
        let (home, attic) = (link("home:1"), link("attic:1"));
        for known in [&home, &attic] {
            retries.went_well(known, start);
        }
        for _ in 0..6 {
            retries.cut(&home, Some(false), start);
            assert_ne!(retries.cut(&attic, None, start), Say::Unreached);
        }
        assert_eq!(retries.due(start + Duration::from_secs(60)), []);
        // Every link was down: it was this machine's network.
        assert_eq!(retries.went_well(&home, start), (true, true));
        assert_eq!(retries.due(start), std::slice::from_ref(&attic));
        // One machine back while another works says nothing of the third.
        retries.went_well(&attic, start);
        retries.cut(&home, Some(false), start);
        assert_eq!(retries.due(start + AFTER_CUT), std::slice::from_ref(&home));
        assert_eq!(retries.went_well(&home, start), (true, false));
        assert_eq!(retries.went_well(&home, start), (false, false));
    }

    /// A machine that takes the connection and says nothing holds a round for
    /// the whole handshake. Sabotage: dial in the order they were typed.
    #[test]
    fn red_team_a_silent_machine_is_dialled_after_those_that_answer() {
        let start = Instant::now();
        let mut retries = Retries::default();
        for known in ["attic:1", "home:1", "work:1"] {
            retries.went_well(&link(known), start);
        }
        retries.cut(&link("attic:1"), None, start);
        let mut peers = ["attic:1", "never:1", "work:1", "home:1"].map(str::to_owned);
        retries.answering_first(&mut peers);
        assert_eq!(peers, ["work:1", "home:1", "attic:1", "never:1"]);
        // Back, it has its place again.
        retries.went_well(&link("attic:1"), start);
        retries.answering_first(&mut peers);
        assert_eq!(peers, ["work:1", "home:1", "attic:1", "never:1"]);
        let mut typed = ["never:1", "attic:1", "home:1"].map(str::to_owned);
        retries.answering_first(&mut typed);
        assert_eq!(typed, ["attic:1", "home:1", "never:1"]);
    }

    /// Sabotage: retry whoever does not answer, or keep every link met.
    #[test]
    fn red_team_a_machine_that_is_off_and_a_stranger_are_left_to_the_rounds() {
        let start = Instant::now();
        let mut retries = Retries::default();
        assert_eq!(retries.cut(&link("off:1"), None, start), Say::Unreached);
        retries.cut(&link("stranger:1"), Some(false), start);
        retries.forget("stranger:1");
        assert_eq!(retries.due(start + LONGEST), []);
        for port in 0..2 * MOST {
            retries.cut(&link(&format!("many:{port}")), Some(false), start);
        }
        assert_eq!(retries.0.len(), MOST);
    }

    use itsanas_testkit::badlink::{BadLink, Weather};

    use super::super::{Hosting, host_until};
    use crate::testing::{noise, phone, serving};

    /// A machine whose files go to `peers`, run as a phone's daemon with an
    /// interval of an hour until `done` or a minute went by; how long `done`
    /// took, and how long it took to stop.
    fn run_until(me: &Node, done: impl Fn() -> bool) -> (Duration, Duration) {
        let shutdown = AtomicBool::new(false);
        let hour = Duration::from_secs(3600);
        let began = Instant::now();
        let (took, asked) = std::thread::scope(|scope| {
            scope.spawn(|| {
                let hosting = Hosting {
                    every: hour,
                    floor: Duration::ZERO,
                    scope: PolicyScope::Everything,
                    answers_only: false,
                    local_network: false,
                    shutdown: &shutdown,
                };
                host_until(me, &hosting).expect("daemon");
            });
            while !done() && began.elapsed() < Duration::from_secs(50) {
                std::thread::sleep(Duration::from_millis(50));
            }
            shutdown.store(true, Ordering::SeqCst);
            (began.elapsed(), Instant::now())
        });
        (took, asked.elapsed())
    }

    fn machine(dir: &std::path::Path, phrase: Option<&str>) -> (Node, String) {
        let nobody = "127.0.0.1:1".parse().expect("address");
        let (mut node, phrase) = phone(dir, nobody, "camille", phrase);
        node.config.coordinator = None;
        node.config.listen = "127.0.0.1:0".to_owned();
        (node, phrase)
    }

    /// Whether `host` holds every chunk of what `me` wrote.
    fn holds_all(host: &Node, me: &Node) -> bool {
        me.store
            .blobs()
            .addresses()
            .expect("chunks")
            .iter()
            .all(|chunk| {
                host.vault
                    .has_chunk(me.store.owner(), chunk)
                    .unwrap_or(false)
            })
    }

    /// Sabotage: leave a cut session to the next round.
    #[test]
    fn red_team_a_transfer_cut_again_and_again_goes_on_before_the_next_round() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut me, phrase) = machine(&dir.path().join("me"), None);
        let (host, _) = machine(&dir.path().join("host"), Some(&phrase));
        me.store
            .write_file("film.bin", &noise(1_500_000))
            .expect("write");
        me.store.flush_segment().expect("flush");
        serving(&host, |at| {
            let weather = Weather {
                cut: Some((400_000, 700_000)),
                ..Weather::default()
            };
            let link = BadLink::to(at, 21, weather).expect("link");
            me.config.peers = vec![link.address().to_string()];
            let (took, _) = run_until(&me, || holds_all(&host, &me));
            assert!(holds_all(&host, &me), "left to the round of the next hour");
            assert!(link.connections() >= 3, "the line was hardly cut");
            assert!(took < Duration::from_secs(45), "{took:?}");
        });
    }

    /// Sabotage: let a session run on after a stop, or dial one machine only.
    #[test]
    fn red_team_a_silent_machine_holds_up_neither_the_others_nor_a_stop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut me, phrase) = machine(&dir.path().join("me"), None);
        let (silent, _) = machine(&dir.path().join("silent"), Some(&phrase));
        let (other, _) = machine(&dir.path().join("other"), Some(&phrase));
        me.store.write_file("a.txt", b"a").expect("write");
        me.store.flush_segment().expect("flush");
        serving(&silent, |silent_at| {
            serving(&other, |other_at| {
                let mute = Weather {
                    silent: true,
                    ..Weather::default()
                };
                let link = BadLink::to(silent_at, 22, mute).expect("link");
                me.config.peers = vec![link.address().to_string(), other_at.to_string()];
                let (took, _) = run_until(&me, || holds_all(&other, &me));
                assert!(holds_all(&other, &me), "the others waited for a silent one");
                assert!(took < Duration::from_secs(40), "{took:?}");

                // And stopped while it waits for the silent one.
                let before = link.connections();
                let (_, stopping) = run_until(&me, || link.connections() > before);
                assert!(stopping < Duration::from_secs(6), "stop took {stopping:?}");
            });
        });
    }

    fn known_to(directory: &itsanas_coord::Directory, me: &Node) -> bool {
        directory
            .presence_of(me.store.device_id())
            .is_ok_and(|row| row.is_some())
    }

    /// Sabotage: give the coordinator's handshake as long as any silence.
    #[test]
    fn red_team_a_silent_coordinator_holds_up_no_known_machine_for_long() {
        crate::testing::with_directory(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (mut me, phrase) = machine(&dir.path().join("me"), None);
            let (host, _) = machine(&dir.path().join("host"), Some(&phrase));
            let mute = Weather {
                silent: true,
                ..Weather::default()
            };
            let link = BadLink::to(coordinator, 23, mute).expect("link");
            me.config.coordinator = Some(link.address().to_string());
            me.store.write_file("a.txt", b"a").expect("write");
            me.store.flush_segment().expect("flush");
            serving(&host, |at| {
                me.config.peers = vec![at.to_string()];
                let (synced, stopping) = run_until(&me, || holds_all(&host, &me));
                assert!(synced < Duration::from_secs(25), "{synced:?}");
                assert!(stopping < Duration::from_secs(12), "stop took {stopping:?}");
            });
        });
    }

    /// Back after a round without it, the coordinator hears of this machine
    /// soon, not in an hour, and a new host is asked for at the next round.
    /// Sabotage: leave the coordinator to the next round, or keep an answer
    /// that never came for an hour.
    #[test]
    fn red_team_a_coordinator_back_from_a_cut_is_asked_before_the_next_round() {
        crate::testing::with_directory(|coordinator, directory| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (mut me, phrase) = machine(&dir.path().join("me"), None);
            let (host, _) = machine(&dir.path().join("host"), Some(&phrase));
            me.config.coordinator = Some(coordinator.to_string());
            let now = itsanas_discover::now_unix();
            itsanas_node::coordinator::register_with(&me, None, now).expect("register");
            let away = Weather {
                refuse: true,
                ..Weather::default()
            };
            let link = BadLink::to(coordinator, 24, away).expect("link");
            me.config.coordinator = Some(link.address().to_string());
            // Enrolled: the thread that enrols would announce it as well.
            std::fs::write(me.home.join(crate::REGISTERED), link.address().to_string())
                .expect("marker");
            assert_eq!(super::super::dialling::introduced(&me), []);
            assert!(
                local(&me).introduced.lock().expect("lock").is_none(),
                "a question that met a cut counts as answered for an hour"
            );
            me.store.write_file("a.txt", b"a").expect("write");
            me.store.flush_segment().expect("flush");
            assert!(!known_to(directory, &me), "known before it was asked");
            serving(&host, |at| {
                me.config.peers = vec![at.to_string()];
                // The files are there: the round without it went by.
                run_until(&me, || {
                    if holds_all(&host, &me) {
                        link.change(|weather| weather.refuse = false);
                    }
                    known_to(directory, &me)
                });
            });
            assert!(known_to(directory, &me), "back, and not asked");
        });
    }
}
