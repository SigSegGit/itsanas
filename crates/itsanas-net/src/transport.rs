//! Moving frames between two machines, encrypted and mutually authenticated.
//!
//! # What changed, and why the warnings are gone
//!
//! This transport used to be plain TCP. Your *data* was never at risk — chunk
//! bodies and log segments are sealed before they reach the wire — but an
//! observer on the path saw chunk identifiers, object sizes and timing. The
//! threat model grants a host all three, because a host stores the chunks; it
//! does not grant them to an arbitrary network between two of your machines.
//! `PeerServer::bind` therefore refused non-loopback addresses.
//!
//! It no longer needs to. Every connection is TLS 1.3, and both ends prove
//! which device they are by signing the session's exporter value with their
//! device key ([`itsanas_tls`]). A man in the middle who terminates TLS gets a
//! different exporter and cannot forge either signature, so the encryption is
//! bound to the identity rather than sitting beside it.
//!
//! The certificates are anonymous and regenerated every start-up. That is not
//! a weakness — see [`itsanas_tls::session`] — and it means an observer cannot
//! correlate two connections by their certificates either.
//!
//! # Serving strangers is still deliberate
//!
//! A node answers any device that authenticates, including one it has never
//! met. That is what lets somebody offer storage to the network at all.
//! Everything it can serve is sealed or signed, so serving it to the wrong
//! person reveals nothing, and how much it will *store* is bounded by the
//! pledge. What is new is that the node now knows *who* it served, which is
//! what any future policy would need.
//!
//! # Why blocking sockets and threads
//!
//! A node talks to a handful of peers, not ten thousand. A thread per
//! connection costs a few megabytes and buys code that can be read top to
//! bottom. Async would buy scalability this design does not need, at the price
//! of an executor in every signature.

use std::{
    cell::Cell,
    io::{Read, Write},
    sync::Arc,
    time::{Duration, Instant},
};

use itsanas_tls::Socket;

/// How long a read or write may stall before the connection is abandoned.
///
/// Without this a single peer that opens a connection and then says nothing
/// holds a thread forever, and enough of them exhaust the node.
pub const IO_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the daemon gives one peer in a round, everything included.
///
/// [`IO_TIMEOUT`] bounds one read or write, not a conversation: a peer that
/// answers a little at a time, or keeps a slow transfer just alive, holds the
/// round for as long as it likes, and with it the folder pass and every other
/// peer. Seen on 2026-10-06: a laptop's daemon spent 45 minutes on one
/// connection to an older-build node reached through a virtual network adapter, and
/// nothing it or its peers wrote moved in that time. Cutting a session loses
/// nothing -- every chunk is acknowledged on its own and the next round goes
/// on from there -- so the budget is one sync interval: a round with `n`
/// peers ends within `n` intervals whatever any of them does.
pub const PEER_SESSION_BUDGET: Duration = Duration::from_secs(300);

/// How long one session sends chunks before it goes on to the rest.
///
/// The peer hangs up at [`PEER_SESSION_BUDGET`]. A library sent over days took
/// all of it every time, so each session ended in an error: the machine was
/// counted as not reached, and what it had for this one was never asked.
pub const SENDING_BUDGET: Duration = Duration::from_secs(240);

/// A socket whose whole conversation, not just each read, has a deadline.
///
/// Every read and write is given the smaller of its timeout ([`IO_TIMEOUT`]
/// unless one was set) and what is left of the budget, and fails once nothing
/// is. Without a budget it behaves as a plain socket, which is what
/// interactive commands want: somebody watching `itsanas sync` can stop it
/// themselves. With a [`Limits::halt`] it ends within a second of it.
pub struct Budgeted {
    stream: Box<dyn Socket>,
    until: Option<Instant>,
    halt: Option<Halt>,
    /// The timeouts last set, [`IO_TIMEOUT`] unless a park wants less.
    read_wait: Cell<Duration>,
    write_wait: Cell<Duration>,
    /// Written since the peer was last heard.
    unanswered: u64,
}

/// Whether to end a session at once: a stop, or a pause.
pub type Halt = Arc<dyn Fn() -> bool + Send + Sync>;

/// What ends a session besides its end and a silent peer.
#[derive(Clone, Default)]
pub struct Limits {
    /// The whole conversation, handshake included ([`PEER_SESSION_BUDGET`]).
    pub budget: Option<Duration>,
    /// Asked every [`HALT_LOOK`]; the session fails once it says yes. Without
    /// it a stop waited for a silent peer, or for the whole of a slow transfer.
    pub halt: Option<Halt>,
}

impl std::fmt::Debug for Limits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Limits")
            .field("budget", &self.budget)
            .field("halt", &self.halt.is_some())
            .finish()
    }
}

impl From<Option<Duration>> for Limits {
    fn from(budget: Option<Duration>) -> Self {
        Self { budget, halt: None }
    }
}

/// How often a session under way asks whether to end.
pub const HALT_LOOK: Duration = Duration::from_millis(500);

/// The slowest line a large message is waited for on.
const SLOWEST: u64 = 16 * 1024;
/// What a line of a few hundred kbit/s carries within [`IO_TIMEOUT`].
const UNHURRIED: u64 = 1024 * 1024;
/// The longest silence allowed, however large the message it follows.
pub const LONGEST_SILENCE: Duration = Duration::from_secs(120);

/// How long a peer may say nothing once `unanswered` bytes were written.
///
/// The system takes a message of megabytes at once and sends it at the line's
/// pace: the peer cannot answer before it has the whole of it, so a long log
/// segment on a slow line was given up at thirty seconds, at every round.
fn silence_allowed(unanswered: u64) -> Duration {
    let more = unanswered.saturating_sub(UNHURRIED) / SLOWEST;
    (IO_TIMEOUT + Duration::from_secs(more)).min(LONGEST_SILENCE)
}

impl std::fmt::Debug for Budgeted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Budgeted")
            .field("until", &self.until)
            .finish_non_exhaustive()
    }
}

/// A read that ran out of time.
fn timed_out(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

impl Budgeted {
    /// Over `stream`, which waits [`IO_TIMEOUT`] at most each way until told
    /// otherwise.
    fn new(stream: Box<dyn Socket>, limits: Limits) -> Self {
        Self {
            stream,
            until: limits.budget.map(|budget| Instant::now() + budget),
            halt: limits.halt,
            read_wait: Cell::new(IO_TIMEOUT),
            write_wait: Cell::new(IO_TIMEOUT),
            unanswered: 0,
        }
    }

    /// `longest`, or what is left of the budget if that is less.
    fn within_budget(&self, longest: Duration) -> std::io::Result<Duration> {
        let Some(until) = self.until else {
            return Ok(longest);
        };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "this peer used up its time for this round; the rest waits for the next",
            ));
        }
        Ok(left.min(longest))
    }

    fn check_halt(&self) -> std::io::Result<()> {
        if self.halt.as_ref().is_some_and(|halt| halt()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                "stopped here before the end",
            ));
        }
        Ok(())
    }

    /// One write that asks [`Limits::halt`] while the line takes nothing.
    ///
    /// Not in short waits, as a read is: a write that timed out leaves a
    /// Windows socket in no known state, and closing it from another thread
    /// does not wake it.
    fn write_unless_halted(&mut self, buf: &[u8], longest: Duration) -> std::io::Result<usize> {
        let began = Instant::now();
        let mut asked = began;
        let mut pause = Duration::from_millis(1);
        loop {
            match self.stream.write(buf) {
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                ended => return ended,
            }
            if began.elapsed() >= longest {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            if asked.elapsed() >= HALT_LOOK {
                self.check_halt()?;
                asked = Instant::now();
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(16));
        }
    }
}

impl Socket for Budgeted {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.read_wait.set(timeout.unwrap_or(IO_TIMEOUT));
        Ok(())
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.write_wait.set(timeout.unwrap_or(IO_TIMEOUT));
        Ok(())
    }
    fn set_nonblocking(&self, on: bool) -> std::io::Result<()> {
        self.stream.set_nonblocking(on)
    }
}

impl Read for Budgeted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let wait = match self.read_wait.get() {
            IO_TIMEOUT => silence_allowed(self.unanswered),
            shorter => shorter,
        };
        let end = Instant::now() + self.within_budget(wait)?;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let look = if self.halt.is_some() {
                HALT_LOOK
            } else {
                LONGEST_SILENCE
            };
            self.stream
                .set_read_timeout(Some(left.clamp(Duration::from_millis(1), look)))?;
            match self.stream.read(buf) {
                Err(error) if timed_out(&error) && Instant::now() < end => self.check_halt()?,
                Ok(read) => {
                    self.unanswered = 0;
                    return Ok(read);
                }
                failed => return failed,
            }
        }
    }
}

impl Write for Budgeted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let limit = self.within_budget(self.write_wait.get())?;
        let written = if self.halt.is_some() {
            self.stream.set_nonblocking(true)?;
            let written = self.write_unless_halted(buf, limit);
            self.stream.set_nonblocking(false)?;
            written?
        } else {
            self.stream.set_write_timeout(Some(limit))?;
            self.stream.write(buf)?
        };
        self.unanswered = self.unanswered.saturating_add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

mod ahead;
mod asking;
pub use asking::{CHUNKS_ON_THE_WAY, Compared, MOST_ON_THE_WAY, PossessionTest};
mod client;
mod server;
mod shared;

pub use client::{Offer, PeerClient, Refusal};
pub use server::{
    HANDSHAKE_DEADLINE, MAX_CONNECTIONS, MAX_CONNECTIONS_PER_ADDRESS, MAX_CONNECTIONS_PER_DEVICE,
    PeerServer, TOO_MANY_FROM_DEVICE, Witness,
};
pub use shared::TURN_IS_OVER;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Takes everything at once, as a system's buffer does, and notes the
    /// read timeouts it is given.
    struct Buffer(Arc<Mutex<Vec<Duration>>>);

    impl Read for Buffer {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
    }
    impl Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Socket for Buffer {
        fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
            self.0.lock().unwrap().extend(timeout);
            Ok(())
        }
        fn set_write_timeout(&self, _: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
        fn set_nonblocking(&self, _: bool) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Sabotage: allow `IO_TIMEOUT` whatever was written, or go on allowing
    /// more once the peer answered.
    #[test]
    fn red_team_a_large_message_on_a_slow_line_is_waited_for_and_no_longer_after() {
        let given = Arc::new(Mutex::new(Vec::new()));
        let mut stream = Budgeted::new(Box::new(Buffer(Arc::clone(&given))), Limits::default());
        // Two and a half megabytes of log at 300 kbit/s.
        stream.write_all(&vec![0; 2_500_000]).unwrap();
        stream.read_exact(&mut [0]).unwrap();
        stream.read_exact(&mut [0]).unwrap();
        // To the second: the clock moves between two looks.
        let given: Vec<f64> = given
            .lock()
            .unwrap()
            .iter()
            .map(|wait| wait.as_secs_f64().round())
            .collect();
        assert!(given[0] > f64::from(2_500_000 * 8 / 300_000), "{given:?}");
        assert_eq!(given[1..], [IO_TIMEOUT.as_secs_f64()]);
        assert_eq!(silence_allowed(u64::MAX), LONGEST_SILENCE);
        assert_eq!(silence_allowed(UNHURRIED), IO_TIMEOUT);
    }
}
