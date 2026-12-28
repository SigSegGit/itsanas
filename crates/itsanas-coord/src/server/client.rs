//! The client that talks to a coordinator, and the socket deadline it runs
//! under.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use itsanas_crypto::{DeviceId, DeviceKeys};
use itsanas_tls::session::connect_within;
use itsanas_tls::{Authenticated, Bounded, Identity};
use itsanas_wire::Connection;
use rustls::ClientConfig;

use super::{COORD_SESSION_BUDGET, IO_TIMEOUT};
use crate::error::{CoordError, Result};
use crate::protocol::{COORD_VERSION, Request, Response};

/// A socket with a deadline on the whole conversation ([`COORD_SESSION_BUDGET`]).
///
/// Each read and write gets the smaller of [`IO_TIMEOUT`] and what is left,
/// and fails once nothing is.
#[derive(Debug)]
pub struct Deadline {
    stream: TcpStream,
    until: Instant,
    /// The timeout last set: less than [`IO_TIMEOUT`] during the handshake.
    wait: Cell<Duration>,
    /// Whose request this is ([`stopping`]).
    device: DeviceId,
}

/// The devices of this process whose daemon is stopping, and how long their
/// coordinator has said nothing since.
static STOPPING: Mutex<BTreeMap<DeviceId, Duration>> = Mutex::new(BTreeMap::new());

/// Whether the daemon of `device` is stopping: from then on, a coordinator
/// that says nothing for two seconds, all requests together, is no longer
/// waited for. One that answers still is. Per device, because a process may run several.
pub fn stopping(device: DeviceId, yes: bool) {
    let mut devices = STOPPING.lock().unwrap_or_else(PoisonError::into_inner);
    if yes {
        devices.insert(device, Duration::ZERO);
    } else {
        devices.remove(&device);
    }
}

/// How long a silent coordinator is waited for once stopping.
const LAST_WAIT: Duration = Duration::from_secs(2);

impl Deadline {
    fn left(&self) -> io::Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the coordinator took longer than this client gives it; the path to it may be throttled",
            ));
        }
        Ok(left.min(self.wait.get()))
    }
}

impl itsanas_tls::Socket for Deadline {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.wait.set(timeout.unwrap_or(IO_TIMEOUT));
        Ok(())
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        itsanas_tls::Socket::set_read_timeout(self, timeout)
    }
    fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.stream.set_nonblocking(on)
    }
}

impl Read for Deadline {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let end = Instant::now() + self.left()?;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let look = left.clamp(Duration::from_millis(1), LAST_WAIT / 4);
            self.stream.set_read_timeout(Some(look))?;
            match self.stream.read(buf) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) && Instant::now() < end =>
                {
                    let mut stopping = STOPPING.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(silent) = stopping.get_mut(&self.device) {
                        *silent += look;
                        if *silent >= LAST_WAIT {
                            return Err(error);
                        }
                    }
                }
                ended => return ended,
            }
        }
    }
}

impl Write for Deadline {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        self.stream.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// A client for one coordinator.
#[derive(Debug)]
pub struct CoordClient {
    connection: Connection<itsanas_tls::session::ClientStream<Bounded<Deadline>>>,
    /// The local end of the socket, kept because the TLS wrapper consumes the
    /// `TcpStream` and a caller cannot ask it afterwards.
    ///
    /// It answers "which of this machine's addresses reaches the coordinator",
    /// which is the only sensible thing to announce when a node is configured
    /// to listen on every interface. See `itsanas-cli`'s `reachable_address`.
    local: SocketAddr,
    /// The device that answered, as the handshake proved.
    peer: DeviceId,
    /// The version agreed with this coordinator ([`crate::protocol::agreed`]).
    version: u16,
}

impl CoordClient {
    /// `expect` pins which device must answer where one is known. A coordinator
    /// address is configuration, and configuration is not a promise about who
    /// lives there.
    ///
    ///
    /// Takes no user id, deliberately, unlike `PeerClient::connect`. A
    /// coordinator connection is authenticated by *device*, and every request
    /// that concerns an account carries its own signature — so an owner
    /// parameter here would be decoration, and a parameter that decorates is
    /// one a reader assumes is checked.
    pub fn connect(
        address: impl ToSocketAddrs,
        device: &DeviceKeys,
        expect: Option<DeviceId>,
    ) -> Result<Self> {
        Self::connect_within(address, device, expect, COORD_SESSION_BUDGET)
    }

    /// [`Self::connect`], with `budget` for everything this client will do,
    /// in place of [`COORD_SESSION_BUDGET`].
    pub fn connect_within(
        address: impl ToSocketAddrs,
        device: &DeviceKeys,
        expect: Option<DeviceId>,
        budget: Duration,
    ) -> Result<Self> {
        let until = Instant::now() + budget;
        // Every resolved address, not the first: `coordinator = ngas.fr:9898`
        // is how a member away from home finds one, and a name resolves to an
        // IPv6 record as well as an IPv4 one. On a network that drops IPv6,
        // stopping at the first meant the coordinator was unreachable while the
        // address beside it would have answered.
        let targets: Vec<SocketAddr> = address
            .to_socket_addrs()
            .map_err(CoordError::from)?
            .collect();

        let stream = itsanas_tls::reach::connect_to_one_of(&targets).map_err(CoordError::from)?;
        let local = stream.local_addr().map_err(CoordError::from)?;
        let stream = Deadline {
            stream,
            until,
            wait: Cell::new(IO_TIMEOUT),
            device: device.device_id(),
        };

        // A fresh identity per client process, same as a peer connection: the
        // certificate is a key transport for the handshake and nothing else, so
        // an observer cannot correlate two connections by it.
        let identity = Identity::generate()
            .map_err(|error| CoordError::Transport(format!("no TLS identity: {error}")))?;
        let config: Arc<ClientConfig> = identity
            .client_config()
            .map_err(|error| CoordError::Transport(format!("no TLS config: {error}")))?;

        let Authenticated { peer, connection } =
            connect_within(&config, device, stream, expect, IO_TIMEOUT)
                .map_err(|error| CoordError::Transport(format!("handshake failed: {error}")))?;

        let mut client = Self {
            connection,
            local,
            peer,
            version: COORD_VERSION,
        };
        client.version = agree(|request| client.ask(request))?;
        Ok(client)
    }

    /// The version this coordinator and this build agreed to speak: a
    /// message newer than it is not sent, since the coordinator would hang up.
    #[must_use]
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// The device that answered.
    #[must_use]
    pub const fn peer_device(&self) -> DeviceId {
        self.peer
    }

    /// Which of this machine's addresses reached the coordinator.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// Send one request and read one answer.
    pub fn ask(&mut self, request: &Request) -> Result<Response> {
        self.connection
            .exchange(request)
            .map_err(|error| CoordError::Transport(format!("coordinator: {error}")))
    }
}

/// The version this build and a coordinator speak, asked through `ask`.
///
/// A coordinator built after the version window (#452) answers a newer
/// client at its own version. One built before it refuses any version but
/// its own, and that build was still the live coordinator when 0.1.23 raised
/// `COORD_VERSION` to 2: every updated client lost registration, lookup and
/// presence until the coordinator was rebuilt. So a refused hello is asked
/// again at [`crate::protocol::MIN_COORD_VERSION`], which such a coordinator
/// speaks; what needs a newer version (an email address) is gated on
/// [`CoordClient::version`] and says so.
fn agree(mut ask: impl FnMut(&Request) -> Result<Response>) -> Result<u16> {
    let welcomed = |answer: Response| match answer {
        // A coordinator older than this build answers at its own version,
        // which this build still speaks when it is in the window.
        Response::Welcome { version } if crate::protocol::agreed(version) == Some(version) => {
            Ok(Ok(version))
        }
        Response::Refused(why) => Ok(Err(why)),
        other => Err(CoordError::Transport(format!(
            "expected a version agreement, got {other:?}"
        ))),
    };
    let refused = match welcomed(ask(&Request::Hello {
        version: COORD_VERSION,
    })?)? {
        Ok(version) => return Ok(version),
        Err(why) => why,
    };
    if COORD_VERSION == crate::protocol::MIN_COORD_VERSION {
        return Err(CoordError::Transport(refused));
    }
    match welcomed(ask(&Request::Hello {
        version: crate::protocol::MIN_COORD_VERSION,
    })?)? {
        Ok(version) => Ok(version),
        Err(_) => Err(CoordError::Transport(refused)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a coordinator built before the version window answers: its own
    /// version, or a refusal.
    fn exact(own: u16) -> impl FnMut(&Request) -> Result<Response> {
        move |request| match request {
            Request::Hello { version } if *version == own => Ok(Response::Welcome { version: own }),
            Request::Hello { .. } => Ok(Response::Refused(format!(
                "this coordinator speaks version {own}; upgrade one side"
            ))),
            other => panic!("asked {other:?} before agreeing"),
        }
    }

    #[test]
    fn red_team_a_coordinator_from_before_the_window_still_answers_an_updated_client() {
        // The live coordinator refused every 0.1.23 client for days
        // (fleet runs of 2026-11-28 and 29): it speaks version 1 only.
        // Sabotage: drop the second hello in `agree`.
        assert_eq!(
            agree(exact(crate::protocol::MIN_COORD_VERSION)).unwrap(),
            crate::protocol::MIN_COORD_VERSION,
            "an updated client was cut off by a coordinator one release behind"
        );
        assert_eq!(agree(exact(COORD_VERSION)).unwrap(), COORD_VERSION);
    }

    #[test]
    fn a_coordinator_that_speaks_nothing_this_build_does_is_refused_with_its_own_words() {
        let refused = agree(exact(COORD_VERSION + 7)).unwrap_err().to_string();
        assert!(refused.contains("upgrade one side"), "{refused}");
    }
}
