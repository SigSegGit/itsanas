//! A machine that cannot keep up: the daemon backs off, and stops if it never
//! eases.
//!
//! A Raspberry Pi running four nodes in containers read 40 to 65 MB/s for
//! minutes after a boot, with 50 to 80 % of its time waiting on the disk, and
//! stopped answering SSH. Nothing in the loop knew: every node went on with
//! its rounds, its audits and its hourly re-hash at the same pace.
//!
//! After each full round the daemon reads what the kernel says of the whole
//! machine (`/proc/pressure/io`, `/proc/loadavg`: host-wide, even inside a
//! container) and how long the round took; a slow round counts only when the
//! kernel says the machine is busy too. Strained, the wait before the next
//! scheduled round doubles, up to an hour, and the round leaves out what reads
//! the disk for others: audits and repairs, the deep re-hash, and new hosting.
//! The machine's own new files still go out. Calm again, all of it comes back
//! at once; neither calm nor strained for [`EASE_AFTER`] rounds, the wait
//! comes down one step. Still at the cap after [`GIVE_UP_AFTER`] rounds, the daemon stops
//! the way Ctrl-C stops it, so the store needs no repair, and asks its service
//! manager for a fresh start; the level is kept in the home, so that start
//! begins backed off.

use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use super::{DEEP_SCAN_EVERY, pledge::local, shutdown::ask_restart};
use crate::{control::Next, node::Node};

/// The most the wait is doubled: 2^4 times the interval, and never past
/// [`LONGEST`].
pub(super) const CAP: u8 = 4;

/// The longest wait between two scheduled rounds of a strained machine.
const LONGEST: Duration = Duration::from_secs(3600);

/// Rounds at [`CAP`] after which the daemon stops and is started again.
pub(super) const GIVE_UP_AFTER: u8 = 6;

/// The file in the home that keeps the level across a restart.
const FILE: &str = "strain";

/// Share of time some task waited on the disk (`some avg10`) that counts as
/// overloaded, and the share under which the machine is calm again.
const IO_STRAINED: f32 = 25.0;
const IO_CALM: f32 = 10.0;

/// Rounds neither strained nor calm after which the level comes down one.
pub(super) const EASE_AFTER: u8 = 3;

/// What one look at the machine found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sample {
    /// `some avg10` of `/proc/pressure/io`, in percent; `None` where there is
    /// none (not Linux, or a kernel without PSI).
    pub(super) io_some_avg10: Option<f32>,
    /// The one-minute load average.
    pub(super) load1: Option<f32>,
    /// The machine's processors, as the load average counts them.
    pub(super) cores: usize,
    /// How long the round just finished took.
    pub(super) round_took: Duration,
}

impl Sample {
    /// A slow round alone is no overload: a first upload over a slow link, or
    /// a peer that never answers, makes it long on an idle machine. It counts
    /// only when the kernel says the machine is busy too; where the kernel
    /// says nothing (Windows, macOS), it never does.
    ///
    /// Where the kernel tells the disk's pressure, that alone says: the load
    /// average counts every program's processes, and a machine busy computing
    /// for another program (a fleet VM, 2026-12-17: load 8 on 2 cores,
    /// the disk idle) is not one whose disk this daemon starves. Backed off an
    /// hour and restarted fourteen times in three days, its account's new
    /// files took an hour to arrive. The load average is the fallback.
    fn strained(&self, interval: Duration) -> bool {
        let busy = match self.io_some_avg10 {
            Some(io) => io >= IO_STRAINED,
            None => self
                .load1
                .is_some_and(|load| load > 2.0 * cores(self.cores)),
        };
        busy || (self.round_took > interval && !self.calm())
    }

    fn calm(&self) -> bool {
        match self.io_some_avg10 {
            Some(io) => io < IO_CALM,
            None => self.load1.is_none_or(|load| load < cores(self.cores)),
        }
    }

    /// The first reason it is strained, for the line that says so.
    fn why(&self, interval: Duration) -> String {
        match (self.io_some_avg10, self.load1) {
            (Some(io), _) if io >= IO_STRAINED => format!("io pressure {io:.0}%"),
            (None, Some(load)) if load > 2.0 * cores(self.cores) => {
                format!("load {load:.1} on {} cores", self.cores)
            }
            _ => format!(
                "a round took {} s of a {} s interval",
                self.round_took.as_secs(),
                interval.as_secs()
            ),
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn cores(count: usize) -> f32 {
    count.max(1) as f32
}

/// How strained this machine has been, round after round.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Strain {
    level: u8,
    at_cap: u8,
    /// Rounds in a row neither strained nor calm.
    between: u8,
}

impl Strain {
    /// Count the round just finished; a line only when the machine goes from
    /// calm to strained or back.
    pub(super) fn after_round(&mut self, sample: &Sample, interval: Duration) -> Option<String> {
        let was = self.holding();
        if sample.strained(interval) {
            if self.level == CAP {
                self.at_cap = self.at_cap.saturating_add(1);
            }
            self.level = (self.level + 1).min(CAP);
            self.between = 0;
        } else if sample.calm() {
            *self = Self::default();
        } else if self.holding() {
            self.between += 1;
            if self.between >= EASE_AFTER {
                self.level -= 1;
                self.at_cap = 0;
                self.between = 0;
            }
        }
        match (was, self.holding()) {
            (false, true) => Some(format!(
                "machine overloaded ({}); next round in {} s, no audits, deep scan or hosting until it eases",
                sample.why(interval),
                self.stretch(interval).as_secs()
            )),
            (true, false) => Some("load back to normal".to_owned()),
            _ => None,
        }
    }

    /// The wait before the next scheduled round.
    pub(super) fn stretch(self, base: Duration) -> Duration {
        base.saturating_mul(1 << self.level).min(LONGEST.max(base))
    }

    /// Whether the round leaves out the work done for others.
    pub(super) const fn holding(self) -> bool {
        self.level > 0
    }

    /// Whether it has stayed at the cap long enough to stop.
    pub(super) const fn gives_up(self) -> bool {
        self.at_cap >= GIVE_UP_AFTER
    }

    /// The level a previous run left; none if it left nothing readable.
    pub(super) fn load(home: &Path) -> Self {
        let level = std::fs::read_to_string(home.join(FILE))
            .ok()
            .and_then(|text| text.trim().parse::<u8>().ok())
            .unwrap_or(0);
        Self {
            level: level.min(CAP),
            ..Self::default()
        }
    }

    /// Keep the level for the next start. The count at the cap is not kept:
    /// a restart gets its own rounds before it gives up again.
    pub(super) fn save(self, home: &Path) -> std::io::Result<()> {
        std::fs::write(home.join(FILE), format!("{}\n", self.level))
    }

    /// Whether a round the schedule made due waits for the stretched
    /// interval. A round brought forward by this machine's own change still
    /// goes: its new files are what must not wait.
    pub(super) fn defers(
        self,
        next: Next,
        own_change: bool,
        since: Instant,
        (interval, now): (Duration, Instant),
    ) -> bool {
        self.holding() && next == Next::Round && !own_change && now < since + self.stretch(interval)
    }
}

/// Look at the machine now.
pub(super) fn sample(round_took: Duration) -> Sample {
    let read = |path: &str| std::fs::read_to_string(path).ok();
    let cores = read("/proc/stat")
        .map(|stat| processors(&stat))
        .filter(|count| *count > 0)
        .or_else(|| std::thread::available_parallelism().ok().map(Into::into))
        .unwrap_or(1);
    Sample {
        io_some_avg10: read("/proc/pressure/io").and_then(|text| io_pressure(&text)),
        load1: read("/proc/loadavg").and_then(|text| load1(&text)),
        cores,
        round_took,
    }
}

/// Whether the kernel says the machine is calm at this instant.
pub(super) fn calm_now() -> bool {
    sample(Duration::ZERO).calm()
}

/// `some avg10=` of a `/proc/pressure/*` file.
fn io_pressure(text: &str) -> Option<f32> {
    let some = text.lines().find(|line| line.starts_with("some "))?;
    some.split_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))?
        .parse()
        .ok()
}

/// The first field of `/proc/loadavg`.
fn load1(text: &str) -> Option<f32> {
    text.split_whitespace().next()?.parse().ok()
}

/// The processors `/proc/stat` lists. Not `available_parallelism`: in a
/// container limited to one CPU it says one, while the load average counts
/// the whole machine's.
fn processors(stat: &str) -> usize {
    stat.lines()
        .filter(|line| {
            line.strip_prefix("cpu")
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        })
        .count()
}

/// Where a home keeps when its folder was last read whole.
const LAST_DEEP: &str = "last-deep";

/// The folder was read whole. Noted after, not before: one a stop cut short is
/// done again.
pub(super) fn deep_done(home: &std::path::Path, now: u64) {
    let _ = crate::home_files::replace_quick(home, LAST_DEEP, format!("{now}\n"));
}

/// The hour a due re-hash is spread over ([`first_deep`]).
const SPREAD: Duration = Duration::from_secs(3600);

/// How long after a start the re-hash waits, for one last done at `last`: what
/// is left of [`DEEP_SCAN_EVERY`], and this machine's own point of the hour at
/// least. Counted from the start alone, each restart read the folder again.
fn deep_after(last: Option<u64>, now: u64, offset: Duration) -> Duration {
    last.and_then(|at| now.checked_sub(at))
        .map_or(offset, |ago| {
            DEEP_SCAN_EVERY
                .saturating_sub(Duration::from_secs(ago))
                .max(offset)
        })
}

/// When this machine's first deep re-hash falls after a start: a fixed point
/// of the hour, from its device id. Four containers started together used to
/// re-hash all at once at boot, and then every hour in step.
pub(super) fn first_deep(device: &itsanas_crypto::DeviceId, every: Duration) -> Duration {
    let [high, low, ..] = *device.as_bytes();
    Duration::from_secs(u64::from(u16::from_be_bytes([high, low])) % every.as_secs().max(1))
}

/// Whether a deep re-hash runs now, and when the next one is due. One left
/// out while overloaded moves to this machine's own point after now
/// (`offset`, from [`first_deep`]): machines that ease together would
/// otherwise all re-hash on the same pass, the storm that strained them.
fn deep_plan(
    due_at: Instant,
    now: Instant,
    (paused, holding): (bool, bool),
    offset: Duration,
) -> (bool, Instant) {
    if paused || now < due_at {
        (false, due_at)
    } else if holding {
        (false, now + offset)
    } else {
        (true, now + DEEP_SCAN_EVERY)
    }
}

/// What the loop keeps of the machine's strain.
#[derive(Debug)]
pub(super) struct Watch {
    strain: Strain,
    /// Off for a shell that is not a daemon: a phone's load is its system's.
    on: bool,
    /// Since when the schedule counts when no full round ran yet.
    started: Instant,
    /// When the next deep re-hash is due.
    next_deep: Instant,
    /// This machine's point of the hour for a deep re-hash.
    deep_offset: Duration,
    /// This machine's files changed since the last full round.
    own_change: bool,
}

impl Watch {
    /// The level the last run kept, said if it starts backed off. Off with
    /// `ITSANAS_NO_STRAIN`, for a test rig whose machine is busy with others.
    pub(super) fn start(node: &Node, on: bool, base: Duration) -> Self {
        let on = on && std::env::var_os("ITSANAS_NO_STRAIN").is_none();
        let strain = if on {
            Strain::load(&node.home)
        } else {
            Strain::default()
        };
        if strain.holding() {
            println!(
                "machine was overloaded at the last stop; first round in {} s",
                strain.stretch(base).as_secs()
            );
        }
        local(node)
            .strained
            .store(strain.holding(), Ordering::Relaxed);
        let started = Instant::now();
        let deep_offset = first_deep(&node.store.device_id(), SPREAD);
        let last_deep = std::fs::read_to_string(node.home.join(LAST_DEEP))
            .ok()
            .and_then(|text| text.trim().parse().ok());
        Self {
            strain,
            on,
            started,
            // Not at once: machines started together would re-hash together.
            next_deep: started + deep_after(last_deep, itsanas_discover::now_unix(), deep_offset),
            deep_offset,
            own_change: false,
        }
    }

    /// Whether this pass re-hashes every file. Not while paused, and not
    /// while overloaded: it reads every file.
    pub(super) fn deep_due(&mut self, paused: bool) -> bool {
        let (due, next) = deep_plan(
            self.next_deep,
            Instant::now(),
            (paused, self.strain.holding()),
            self.deep_offset,
        );
        self.next_deep = next;
        due
    }

    /// What `decide` chose, unless the stretched interval defers it.
    pub(super) fn gate(
        &mut self,
        next: Next,
        changed_here: bool,
        last_full: Option<Instant>,
        interval: Duration,
    ) -> Next {
        self.own_change |= changed_here;
        let since = last_full.unwrap_or(self.started);
        if self
            .strain
            .defers(next, self.own_change, since, (interval, Instant::now()))
        {
            return Next::Wait;
        }
        next
    }

    /// When the loop next wakes for a round. Backed off since the start, the
    /// wait counts from the start, not from now.
    pub(super) fn next_sync(&self, last_round: Option<Instant>, interval: Duration) -> Instant {
        last_round
            .or(self.strain.holding().then_some(self.started))
            .map_or_else(Instant::now, |last| last + self.strain.stretch(interval))
    }

    /// After a full round: look, say, keep; stop if it never eased.
    pub(super) fn after_round(
        &mut self,
        node: &Node,
        (took, interval): (Duration, Duration),
        shutdown: &AtomicBool,
    ) {
        self.own_change = false;
        if !self.on {
            return;
        }
        let before = self.strain;
        if let Some(line) = self.strain.after_round(&sample(took), interval) {
            println!("{line}");
        }
        local(node)
            .strained
            .store(self.strain.holding(), Ordering::Relaxed);
        if self.strain.gives_up() {
            println!(
                "machine still overloaded after {GIVE_UP_AFTER} rounds at the longest wait; stopping, to start again backed off"
            );
            ask_restart();
            shutdown.store(true, Ordering::SeqCst);
        }
        if (before.level != self.strain.level || self.strain.gives_up())
            && let Err(error) = self.strain.save(&node.home)
        {
            eprintln!("itsanas: could not keep the machine's strain: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIVE_MIN: Duration = Duration::from_secs(300);

    fn sample(io: f32, load: f32) -> Sample {
        Sample {
            io_some_avg10: Some(io),
            load1: Some(load),
            cores: 4,
            round_took: Duration::from_secs(20),
        }
    }

    #[test]
    fn red_team_a_machine_under_io_pressure_backs_off_then_returns() {
        let mut strain = Strain::default();
        assert_eq!(strain.stretch(FIVE_MIN), FIVE_MIN);

        let line = strain.after_round(&sample(52.0, 1.0), FIVE_MIN).unwrap();
        assert!(line.contains("io pressure 52%"), "{line}");
        assert!(line.contains("next round in 600 s"), "{line}");
        assert!(strain.holding());
        assert_eq!(strain.stretch(FIVE_MIN), 2 * FIVE_MIN);

        // Still strained: longer each round, quietly, never past an hour.
        assert_eq!(strain.after_round(&sample(60.0, 1.0), FIVE_MIN), None);
        assert_eq!(strain.stretch(FIVE_MIN), 4 * FIVE_MIN);
        for _ in 0..3 {
            strain.after_round(&sample(60.0, 1.0), FIVE_MIN);
        }
        assert_eq!(strain.stretch(FIVE_MIN), LONGEST);

        // A scheduled round waits for the stretched interval; this machine's
        // own change does not.
        let now = Instant::now();
        assert!(strain.defers(Next::Round, false, now, (FIVE_MIN, now + FIVE_MIN)));
        assert!(!strain.defers(Next::Round, true, now, (FIVE_MIN, now + FIVE_MIN)));
        assert!(!strain.defers(Next::Round, false, now, (FIVE_MIN, now + LONGEST)));

        // Between the thresholds nothing changes; calm, all of it comes back.
        assert_eq!(strain.after_round(&sample(15.0, 1.0), FIVE_MIN), None);
        assert!(strain.holding());
        let back = strain.after_round(&sample(2.0, 1.0), FIVE_MIN).unwrap();
        assert_eq!(back, "load back to normal");
        assert!(!strain.holding());
        assert_eq!(strain.stretch(FIVE_MIN), FIVE_MIN);
        assert!(!strain.defers(Next::Round, false, now, (FIVE_MIN, now)));
    }

    #[test]
    fn a_load_twice_the_cores_or_a_slow_round_on_a_busy_machine_strains_too() {
        // A kernel without pressure files: the load average says.
        let mut by_load = Strain::default();
        let no_psi = Sample {
            io_some_avg10: None,
            ..sample(0.0, 9.0)
        };
        let line = by_load.after_round(&no_psi, FIVE_MIN).unwrap();
        assert!(line.contains("load 9.0 on 4 cores"), "{line}");

        let mut by_round = Strain::default();
        let slow_and_busy = Sample {
            round_took: Duration::from_secs(400),
            ..sample(15.0, 1.0)
        };
        let line = by_round.after_round(&slow_and_busy, FIVE_MIN).unwrap();
        assert!(line.contains("a round took 400 s"), "{line}");
    }

    /// A fleet VM, 2026-12-17: another program held the load at 8 on 2 cores,
    /// the disk idle (io pressure 2%). Sabotage: let the load average count
    /// where the disk's pressure is known.
    #[test]
    fn red_team_a_machine_busy_computing_for_another_program_is_not_backed_off() {
        let computing = Sample {
            cores: 2,
            round_took: Duration::from_secs(400),
            ..sample(2.0, 8.6)
        };
        let mut strain = Strain::default();
        for _ in 0..usize::from(CAP + GIVE_UP_AFTER) + 2 {
            assert_eq!(strain.after_round(&computing, FIVE_MIN), None);
        }
        assert!(!strain.holding() && !strain.gives_up());
        let now = Instant::now();
        assert!(!strain.defers(Next::Round, false, now, (FIVE_MIN, now + FIVE_MIN)));
    }

    #[test]
    fn red_team_a_slow_round_on_an_idle_machine_is_no_overload() {
        // A first upload over a slow link, or peers that never answer: every
        // round outlasts the interval while the disk and processors idle.
        let idle_slow = Sample {
            round_took: Duration::from_secs(290),
            ..sample(1.0, 0.5)
        };
        let no_kernel_slow = Sample {
            io_some_avg10: None,
            load1: None,
            cores: 4,
            round_took: Duration::from_secs(290),
        };
        let interval = Duration::from_secs(60);
        for slow in [idle_slow, no_kernel_slow] {
            let mut strain = Strain::default();
            for _ in 0..usize::from(CAP + GIVE_UP_AFTER) + 2 {
                assert_eq!(strain.after_round(&slow, interval), None);
            }
            assert!(!strain.holding(), "{slow:?}");
            assert!(!strain.gives_up(), "{slow:?}");
        }
    }

    #[test]
    fn red_team_a_machine_neither_strained_nor_calm_comes_down_step_by_step() {
        let mut strain = Strain::default();
        for _ in 0..CAP {
            strain.after_round(&sample(70.0, 1.0), FIVE_MIN);
        }
        assert_eq!(strain.stretch(FIVE_MIN), LONGEST);
        // io pressure 15%: under the strained mark, over the calm one.
        for _ in 0..EASE_AFTER - 1 {
            strain.after_round(&sample(15.0, 1.0), FIVE_MIN);
        }
        assert_eq!(strain.stretch(FIVE_MIN), LONGEST);
        strain.after_round(&sample(15.0, 1.0), FIVE_MIN);
        assert_eq!(strain.stretch(FIVE_MIN), 8 * FIVE_MIN);
        for _ in 0..3 * EASE_AFTER {
            strain.after_round(&sample(15.0, 1.0), FIVE_MIN);
        }
        assert!(!strain.holding());
        // A strained round in between starts the count again.
        strain.after_round(&sample(70.0, 1.0), FIVE_MIN);
        strain.after_round(&sample(15.0, 1.0), FIVE_MIN);
        strain.after_round(&sample(70.0, 1.0), FIVE_MIN);
        for _ in 0..EASE_AFTER - 1 {
            strain.after_round(&sample(15.0, 1.0), FIVE_MIN);
        }
        assert_eq!(strain.stretch(FIVE_MIN), 4 * FIVE_MIN);
    }

    #[test]
    fn red_team_a_deep_re_hash_left_out_while_overloaded_does_not_run_in_step() {
        let hour = SPREAD;
        let due_at = Instant::now();
        let eased = due_at + Duration::from_secs(1);
        let offsets = [17u8, 200].map(|byte| first_deep(&super::super::tests::id(byte), hour));
        assert_ne!(offsets[0], offsets[1]);

        let next = offsets.map(|offset| {
            let (due, next) = deep_plan(due_at, due_at, (false, true), offset);
            assert!(!due, "not while overloaded");
            next
        });
        assert_ne!(next[0], next[1], "each machine to its own point");
        // Eased one second later, neither re-hashes on that pass unless its
        // own point has come; each does when it has.
        for (offset, at) in offsets.iter().zip(next) {
            let (due, _) = deep_plan(at, eased, (false, false), *offset);
            assert_eq!(due, eased >= at);
            let (due, then) = deep_plan(at, at.max(eased), (false, false), *offset);
            assert!(due);
            assert_eq!(then, at.max(eased) + DEEP_SCAN_EVERY);
        }
        // Paused, nothing moves.
        assert_eq!(
            deep_plan(due_at, eased, (true, false), offsets[0]),
            (false, due_at)
        );
    }

    /// The folder read whole every hour was 5.7 GB an hour on a small machine's
    /// disk, for a change of same size and same date nobody made. Sabotage:
    /// count from the start alone.
    #[test]
    fn red_team_the_folder_is_read_whole_once_a_day_whatever_the_restarts() {
        let day = 24 * 3600;
        let now = 100 * day;
        let offset = Duration::from_secs(600);
        let after = |last| deep_after(last, now, offset).as_secs();
        assert_eq!(after(None), 600, "never read whole");
        assert_eq!(
            after(Some(now - 2 * 3600)),
            22 * 3600,
            "a restart reads the whole folder again"
        );
        assert_eq!(after(Some(now - day + 60)), 600, "due within the hour");
        assert_eq!(after(Some(now - 9 * day)), 600, "off for a week");
        assert_eq!(
            after(Some(now + day)),
            600,
            "a clock set back waits for ever"
        );
    }

    #[test]
    fn a_machine_that_stays_overloaded_stops_cleanly_and_restarts_backed_off() {
        let home = tempfile::tempdir().unwrap();
        let mut strain = Strain::default();
        for _ in 0..CAP {
            strain.after_round(&sample(70.0, 1.0), FIVE_MIN);
        }
        for _ in 0..GIVE_UP_AFTER - 1 {
            strain.after_round(&sample(70.0, 1.0), FIVE_MIN);
            assert!(!strain.gives_up());
        }
        strain.after_round(&sample(70.0, 1.0), FIVE_MIN);
        assert!(strain.gives_up());

        strain.save(home.path()).unwrap();
        let restarted = Strain::load(home.path());
        assert!(restarted.holding());
        assert_eq!(restarted.stretch(FIVE_MIN), LONGEST);
        assert!(!restarted.gives_up(), "a restart gets its own rounds");

        // Nothing kept, or nothing readable: a start at full pace.
        assert_eq!(Strain::load(&home.path().join("none")), Strain::default());
        std::fs::write(home.path().join(FILE), "lots").unwrap();
        assert_eq!(Strain::load(home.path()), Strain::default());
    }

    #[test]
    fn the_kernel_s_files_are_read_as_they_are_written() {
        let psi = "some avg10=52.31 avg60=40.00 avg300=12.00 total=123\n\
                   full avg10=30.00 avg60=1.00 avg300=0.00 total=9\n";
        assert_eq!(io_pressure(psi), Some(52.31));
        assert_eq!(io_pressure("garbage"), None);
        assert_eq!(load1("3.52 2.10 1.00 2/389 12345\n"), Some(3.52));
        let stat = "cpu  1 2 3\ncpu0 1 2\ncpu1 1 2\ncpu2 1\ncpu3 1\nintr 5\nctxt 9\n";
        assert_eq!(processors(stat), 4);
    }

    #[test]
    fn four_machines_started_together_re_hash_at_different_times() {
        let hour = Duration::from_secs(3600);
        let offsets: std::collections::BTreeSet<Duration> = (1..=4u8)
            .map(|byte| first_deep(&super::super::tests::id(byte * 37), hour))
            .collect();
        assert_eq!(offsets.len(), 4);
        assert!(offsets.iter().all(|offset| *offset < hour));
        let same = super::super::tests::id(9);
        assert_eq!(first_deep(&same, hour), first_deep(&same, hour));
    }
}
