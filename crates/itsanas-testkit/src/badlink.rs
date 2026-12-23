//! A poor network between two real nodes: a TCP proxy that is slow, late,
//! cut, silent, refusing or reset on demand. Tests only.
//!
//! What it does to the bytes is drawn from a seed, so a run that fails is run
//! again the same way. Each connection is numbered in the order it came, and
//! the byte at which it is cut depends on the seed and that number alone.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use socket2::{Domain, SockRef, Socket, Type};

/// How long a pump waits before it looks at the weather again.
const LOOK: Duration = Duration::from_millis(10);
/// The kernel is asked for no more than this, or it hides the slow link
/// behind a buffer of megabytes.
const BUFFER: usize = 32 * 1024;
/// Pieces a direction holds between its two ends.
const PIECES: usize = 64;
const PIECE: usize = 4 * 1024;

/// What the link does. The default passes everything at once.
#[derive(Clone, Debug, Default)]
pub struct Weather {
    /// Added to each direction.
    pub latency: Duration,
    /// Bytes a second, each direction of each connection.
    pub rate: Option<u32>,
    /// Each connection is cut after a number of bytes, both directions
    /// together, drawn between these two.
    pub cut: Option<(u64, u64)>,
    /// A cut is a reset, not an end of stream.
    pub reset: bool,
    /// Bytes stop and nothing closes. A connection caught by it stays dead
    /// when the link comes back, as after a change of address.
    pub silent: bool,
    /// Every new connection is reset as soon as it is made.
    pub refuse: bool,
}

#[derive(Debug, Default)]
struct Shared {
    weather: Mutex<Weather>,
    stop: AtomicBool,
    connections: AtomicU64,
    /// Bytes delivered towards the node behind the link, and back.
    up: AtomicU64,
    down: AtomicU64,
}

impl Shared {
    fn weather(&self) -> Weather {
        self.weather
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// One connection's two directions.
#[derive(Debug)]
struct Line {
    a: TcpStream,
    b: TcpStream,
    /// What it still carries before it is cut.
    left: Mutex<u64>,
    dead: AtomicBool,
    over: AtomicBool,
}

impl Line {
    fn cut(&self, reset: bool) {
        self.over.store(true, SeqCst);
        for end in [&self.a, &self.b] {
            if reset {
                let _ = SockRef::from(end).set_linger(Some(Duration::ZERO));
            } else {
                let _ = end.shutdown(Shutdown::Both);
            }
        }
    }
}

/// The proxy. Dial [`Self::address`] in place of the node behind it.
#[derive(Debug)]
pub struct BadLink {
    address: SocketAddr,
    shared: Arc<Shared>,
}

impl BadLink {
    /// A link to `target`, its cuts drawn from `seed`.
    ///
    /// # Errors
    ///
    /// When no loopback port can be had.
    pub fn to(target: SocketAddr, seed: u64, weather: Weather) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        SockRef::from(&listener).set_recv_buffer_size(BUFFER)?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            weather: Mutex::new(weather),
            ..Shared::default()
        });
        let own = Arc::clone(&shared);
        std::thread::spawn(move || accept(&listener, target, seed, &own));
        Ok(Self { address, shared })
    }

    /// Where to dial.
    #[must_use]
    pub const fn address(&self) -> SocketAddr {
        self.address
    }

    /// Change the weather, for the connections already made too.
    pub fn change(&self, how: impl FnOnce(&mut Weather)) {
        how(&mut self
            .shared
            .weather
            .lock()
            .unwrap_or_else(PoisonError::into_inner));
    }

    /// Bytes delivered to the node behind the link, and those it sent back.
    #[must_use]
    pub fn carried(&self) -> (u64, u64) {
        (self.shared.up.load(SeqCst), self.shared.down.load(SeqCst))
    }

    /// Connections made so far, refused ones too.
    #[must_use]
    pub fn connections(&self) -> u64 {
        self.shared.connections.load(SeqCst)
    }
}

impl Drop for BadLink {
    fn drop(&mut self) {
        self.shared.stop.store(true, SeqCst);
    }
}

fn accept(listener: &TcpListener, target: SocketAddr, seed: u64, shared: &Arc<Shared>) {
    while !shared.stop.load(SeqCst) {
        let Ok((caller, _)) = listener.accept() else {
            std::thread::sleep(LOOK);
            continue;
        };
        let number = shared.connections.fetch_add(1, SeqCst);
        let weather = shared.weather();
        if weather.refuse {
            let _ = SockRef::from(&caller).set_linger(Some(Duration::ZERO));
            continue;
        }
        let Ok(node) = dial(target) else { continue };
        let left = weather.cut.map_or(u64::MAX, |(least, most)| {
            let drawn = blake3::hash(&[seed.to_le_bytes(), number.to_le_bytes()].concat());
            let drawn = u64::from_le_bytes(drawn.as_bytes()[..8].try_into().unwrap_or_default());
            least + drawn % (most - least + 1)
        });
        let _ = caller.set_nonblocking(false);
        // Or megabytes that never left this side count as carried, and a cut
        // throws them away (Linux).
        for end in [&caller, &node] {
            let _ = SockRef::from(end).set_send_buffer_size(BUFFER);
        }
        let line = Arc::new(Line {
            a: caller,
            b: node,
            left: Mutex::new(left),
            dead: AtomicBool::new(false),
            over: AtomicBool::new(false),
        });
        for up in [true, false] {
            let (line, shared) = (Arc::clone(&line), Arc::clone(shared));
            std::thread::spawn(move || carry(&line, &shared, up));
        }
    }
}

fn dial(target: SocketAddr) -> io::Result<TcpStream> {
    let socket = Socket::new(Domain::for_address(target), Type::STREAM, None)?;
    socket.set_recv_buffer_size(BUFFER)?;
    socket.connect(&target.into())?;
    Ok(socket.into())
}

/// One direction: read here, delivered there by a second thread once due.
fn carry(line: &Arc<Line>, shared: &Arc<Shared>, up: bool) {
    let mut from = if up { &line.a } else { &line.b };
    let _ = from.set_read_timeout(Some(LOOK));
    let (give, take) = mpsc::sync_channel::<(Instant, Vec<u8>)>(PIECES);
    let deliverer = {
        let (line, shared) = (Arc::clone(line), Arc::clone(shared));
        std::thread::spawn(move || deliver(&line, &shared, &take, up))
    };
    let mut piece = [0; PIECE];
    while !line.over.load(SeqCst) && !shared.stop.load(SeqCst) {
        let weather = shared.weather();
        if weather.silent {
            line.dead.store(true, SeqCst);
        }
        if line.dead.load(SeqCst) {
            std::thread::sleep(LOOK);
            continue;
        }
        match from.read(&mut piece) {
            Ok(0) => break,
            Ok(read) => {
                let due = Instant::now() + weather.latency;
                if give.send((due, piece[..read].to_vec())).is_err() {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => {
                line.cut(true);
                break;
            }
        }
    }
    drop(give);
    let _ = deliverer.join();
}

fn deliver(line: &Line, shared: &Shared, take: &mpsc::Receiver<(Instant, Vec<u8>)>, up: bool) {
    let (mut to, carried) = if up {
        (&line.b, &shared.up)
    } else {
        (&line.a, &shared.down)
    };
    while let Ok((due, mut piece)) = take.recv() {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        while line.dead.load(SeqCst) || shared.weather().silent {
            line.dead.store(true, SeqCst);
            if line.over.load(SeqCst) || shared.stop.load(SeqCst) {
                return;
            }
            std::thread::sleep(LOOK);
        }
        let weather = shared.weather();
        if let Some(rate) = weather.rate {
            std::thread::sleep(Duration::from_secs_f64(
                f64::from(u32::try_from(piece.len()).unwrap_or(u32::MAX)) / f64::from(rate.max(1)),
            ));
        }
        let wanted = piece.len() as u64;
        let left = {
            let mut kept = line.left.lock().unwrap_or_else(PoisonError::into_inner);
            let left = *kept;
            *kept = left.saturating_sub(wanted);
            left
        };
        let last = left < wanted;
        if last {
            piece.truncate(usize::try_from(left).unwrap_or(0));
        }
        if to.write_all(&piece).is_err() {
            line.cut(true);
            return;
        }
        carried.fetch_add(piece.len() as u64, SeqCst);
        if last {
            line.cut(weather.reset);
            return;
        }
    }
    if line.over.load(SeqCst) || shared.stop.load(SeqCst) {
        line.cut(false);
    } else {
        let _ = to.shutdown(Shutdown::Write);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A node that sends back what it is sent.
    fn echo() -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || io::copy(&mut &stream, &mut &stream));
            }
        });
        address
    }

    fn dialled(link: &BadLink) -> TcpStream {
        let stream = TcpStream::connect(link.address()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(400)))
            .unwrap();
        stream
    }

    /// What comes back of `sent` before the line ends.
    fn back(stream: &TcpStream, sent: &[u8]) -> (Vec<u8>, Option<io::ErrorKind>) {
        let mut writer = stream.try_clone().unwrap();
        let sent = sent.to_vec();
        let writing = std::thread::spawn(move || {
            let _ = writer.write_all(&sent);
            let _ = writer.shutdown(Shutdown::Write);
        });
        let mut got = Vec::new();
        let ended = (&mut &*stream).read_to_end(&mut got).err();
        writing.join().unwrap();
        (got, ended.map(|error| error.kind()))
    }

    #[test]
    fn a_fair_link_carries_every_byte_and_counts_them() {
        let link = BadLink::to(echo(), 1, Weather::default()).unwrap();
        let sent = crate::filler("badlink", 300_000);
        assert_eq!(back(&dialled(&link), &sent), (sent, None));
        assert_eq!(link.carried(), (300_000, 300_000));
    }

    #[test]
    fn a_slow_link_takes_the_time_its_rate_and_latency_say() {
        let weather = Weather {
            latency: Duration::from_millis(100),
            rate: Some(100_000),
            ..Weather::default()
        };
        let link = BadLink::to(echo(), 1, weather).unwrap();
        let began = Instant::now();
        let sent = crate::filler("slow", 50_000);
        // A busy machine sleeps longer than asked: the first bytes came after
        // 400 ms on a Mac runner.
        let stream = dialled(&link);
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        assert_eq!(back(&stream, &sent).0, sent);
        assert!(began.elapsed() >= Duration::from_millis(600), "{began:?}");
    }

    #[test]
    fn cuts_fall_at_the_same_bytes_for_the_same_seed() {
        let cuts = |seed| {
            let weather = Weather {
                cut: Some((1_000, 90_000)),
                ..Weather::default()
            };
            // One way only, so what is carried does not depend on the echo.
            let sink = TcpListener::bind("127.0.0.1:0").unwrap();
            let link = BadLink::to(sink.local_addr().unwrap(), seed, weather).unwrap();
            let mut carried = Vec::new();
            for _ in 0..4 {
                back(&dialled(&link), &vec![7; 200_000]);
                carried.push(link.carried().0);
            }
            carried
        };
        assert_eq!(cuts(5), cuts(5));
        assert_ne!(cuts(5), cuts(6));
    }

    #[test]
    fn silence_closes_nothing_and_kills_the_lines_it_caught() {
        let link = BadLink::to(echo(), 1, Weather::default()).unwrap();
        let caught = dialled(&link);
        (&caught).write_all(b"x").unwrap();
        (&caught).read_exact(&mut [0]).unwrap();
        link.change(|weather| weather.silent = true);
        std::thread::sleep(3 * LOOK);
        let ended = back(&caught, b"lost").1;
        assert!(
            matches!(
                ended,
                Some(io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock)
            ),
            "{ended:?}"
        );
        link.change(|weather| weather.silent = false);
        assert_eq!(back(&caught, b"").0, b"", "a dead line came back");
        assert_eq!(back(&dialled(&link), b"again").0, b"again");
    }

    #[test]
    fn a_refusing_link_answers_nothing_until_it_stops() {
        let weather = Weather {
            refuse: true,
            ..Weather::default()
        };
        let link = BadLink::to(echo(), 1, weather).unwrap();
        assert!(
            TcpStream::connect(link.address()).is_err() || back(&dialled(&link), b"x").0 == b""
        );
        link.change(|weather| weather.refuse = false);
        assert_eq!(back(&dialled(&link), b"x").0, b"x");
    }
}
