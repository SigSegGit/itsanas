//! Establishing an encrypted, mutually authenticated connection.
//!
//! # The certificate is deliberately anonymous
//!
//! Each process generates a fresh self-signed certificate at start-up, with a
//! key that has nothing to do with its device identity. That looks alarming and
//! is not, because the certificate is not what authenticates anybody —
//! [`crate::auth`] is, by having each side sign the TLS session's exporter value
//! with its device key.
//!
//! Two things fall out of it. There is no X.509 parsing anywhere in the trusted
//! path, because nothing ever needs to pull a key back out of a certificate.
//! And an observer cannot correlate two connections by their certificates, since
//! a device presents a different one every time it starts.
//!
//! # What TLS is doing here
//!
//! Confidentiality and integrity, nothing else. It is what stops the metadata
//! leak that plain TCP had — chunk identifiers, object sizes and timing visible
//! to anyone on the path. Identity is the layer above.

use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use itsanas_crypto::{DeviceId, DeviceKeys};
use itsanas_wire::Connection;
use rustls::{
    ClientConfig, ClientConnection, ServerConfig, ServerConnection, SignatureScheme, StreamOwned,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, ring},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime},
};

use crate::{
    auth::{self, AuthHello, EXPORTER_LABEL, EXPORTER_LEN},
    error::{Result, TlsError},
};

/// The name presented in the certificate.
///
/// Constant and meaningless: nothing checks it, because nothing about the
/// certificate is checked. It exists because a certificate must contain
/// something.
const CERTIFICATE_NAME: &str = "itsanas.invalid";

/// A process's TLS material.
#[derive(Debug, Clone)]
pub struct Identity {
    certificate: CertificateDer<'static>,
    key: Arc<PrivateKeyDer<'static>>,
}

impl Identity {
    /// Generate a fresh anonymous certificate for this process.
    pub fn generate() -> Result<Self> {
        let certified = rcgen::generate_simple_self_signed(vec![CERTIFICATE_NAME.to_owned()])?;

        Ok(Self {
            certificate: CertificateDer::from(certified.cert.der().to_vec()),
            key: Arc::new(
                PrivateKeyDer::try_from(certified.signing_key.serialize_der()).map_err(
                    |reason| {
                        TlsError::Io(std::io::Error::other(format!(
                            "generated key was not usable: {reason}"
                        )))
                    },
                )?,
            ),
        })
    }

    // rustls 0.23.48 deprecates the ring provider for its lack of a
    // post-quantum key exchange; the one that has it, aws-lc-rs, needs cmake
    // and a C toolchain on every cross target (Cargo.toml). HANDOVER §9.
    #[allow(deprecated)]
    fn provider() -> Arc<CryptoProvider> {
        Arc::new(ring::default_provider())
    }

    /// Configuration for accepting connections.
    pub fn server_config(&self) -> Result<Arc<ServerConfig>> {
        let config = ServerConfig::builder_with_provider(Self::provider())
            .with_safe_default_protocol_versions()?
            // No client certificate is requested. Asking for one would prove
            // nothing that the exporter signature does not prove better, and
            // would put an unnecessary X.509 chain in the path.
            .with_no_client_auth()
            .with_single_cert(vec![self.certificate.clone()], self.key.clone_key())?;

        Ok(Arc::new(config))
    }

    /// Configuration for dialling out.
    pub fn client_config(&self) -> Result<Arc<ClientConfig>> {
        let provider = Self::provider();

        let config = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnonymousServer { provider }))
            .with_no_client_auth();

        Ok(Arc::new(config))
    }
}

/// Accepts any server certificate, because the certificate proves nothing.
///
/// The handshake signature is still verified properly — the session must be
/// cryptographically sound even though it is anonymous. What is skipped is only
/// the chain-of-trust check, which has nothing to chain to.
#[derive(Debug)]
struct AnonymousServer {
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for AnonymousServer {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A connection whose peer has proved which device it is.
#[derive(Debug)]
pub struct Authenticated<S: Read + Write> {
    pub peer: DeviceId,
    pub connection: Connection<S>,
}

/// Server side of an incoming connection.
pub type ServerStream<S> = StreamOwned<ServerConnection, S>;
/// Client side of an outgoing connection.
pub type ClientStream<S> = StreamOwned<ClientConnection, S>;

/// Accept a connection and find out which device is on the other end.
///
/// The peer speaks first: it proves itself, then this side proves itself back.
/// Fixing the order matters — both sides waiting to receive is a deadlock, and
/// both sending first works only until a message is large enough to fill a
/// socket buffer.
pub fn accept<S: Read + Write>(
    config: &Arc<ServerConfig>,
    device: &DeviceKeys,
    mut stream: S,
) -> Result<Authenticated<ServerStream<S>>> {
    let mut session = ServerConnection::new(config.clone())?;

    // The exporter does not exist until the handshake is finished, and the
    // proof is over the exporter, so the handshake has to be driven to
    // completion before anything can be said.
    session.complete_io(&mut stream)?;
    let exporter = exporter_of(&session)?;

    let mut connection = Connection::new(StreamOwned::new(session, stream));

    let hello: AuthHello = connection.receive()?.ok_or(TlsError::NoProof)?;
    // A caller claiming to be this very device is never one: see `connect`.
    if hello.device == device.device_id() {
        return Err(TlsError::ReflectedProof);
    }
    // A server takes callers as they come, so there is nobody to expect.
    let peer = auth::check(&hello, &exporter, None)?;

    connection.send(&auth::prove(device, &exporter))?;

    Ok(Authenticated { peer, connection })
}

/// A byte stream whose reads and writes can be given a timeout.
///
/// A TCP socket, or a session carried inside another one: a relay hands the
/// two ends a stream spliced through its own TLS, and the end-to-end session
/// runs over that as it would over TCP (8.0v). The timeout goes down to the
/// socket underneath, the only place a stalled read can be cut.
pub trait Socket: Read + Write + Send {
    /// As [`TcpStream::set_read_timeout`].
    ///
    /// # Errors
    ///
    /// The socket's.
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;
    /// As [`TcpStream::set_write_timeout`].
    ///
    /// # Errors
    ///
    /// The socket's.
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()>;
    /// As [`TcpStream::set_nonblocking`].
    ///
    /// # Errors
    ///
    /// The socket's.
    fn set_nonblocking(&self, on: bool) -> std::io::Result<()>;
}

impl Socket for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        Self::set_read_timeout(self, timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        Self::set_write_timeout(self, timeout)
    }
    fn set_nonblocking(&self, on: bool) -> std::io::Result<()> {
        Self::set_nonblocking(self, on)
    }
}

impl<S: Socket + ?Sized> Socket for Box<S> {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        (**self).set_read_timeout(timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        (**self).set_write_timeout(timeout)
    }
    fn set_nonblocking(&self, on: bool) -> std::io::Result<()> {
        (**self).set_nonblocking(on)
    }
}

impl<S: Socket> Socket for ClientStream<S> {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.sock.set_read_timeout(timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.sock.set_write_timeout(timeout)
    }
    fn set_nonblocking(&self, on: bool) -> std::io::Result<()> {
        self.sock.set_nonblocking(on)
    }
}

impl<S: Socket> Socket for ServerStream<S> {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.sock.set_read_timeout(timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.sock.set_write_timeout(timeout)
    }
    fn set_nonblocking(&self, on: bool) -> std::io::Result<()> {
        self.sock.set_nonblocking(on)
    }
}

/// A socket whose opening exchange has to finish by a fixed moment.
///
/// A read timeout alone bounds how long one read may stall, not how long the
/// handshake may take: a caller trickling a byte every twenty-nine seconds
/// never trips a thirty-second timeout and holds the connection for as long as
/// it likes. On a public port that is a free way to occupy every slot a server
/// has. So until [`accept_within`] disarms it, every read and write is given
/// only what is left of the deadline, and nothing at all once it has passed.
///
/// The same after it, for a side that must finish what it began to say
/// ([`accept_timed`]).
#[derive(Debug)]
pub struct Bounded<S = TcpStream> {
    stream: S,
    until: Deadline,
    /// The per-read timeout for after the handshake, put back by the first
    /// read or write once the deadline is lifted.
    ///
    /// Restored through this handle rather than a clone of the socket: on
    /// Windows a duplicated socket handle does not share its timeouts, so
    /// setting them on a clone left the handshake's last few hundred
    /// milliseconds in force and cut off the authenticated peer. Found by
    /// `the_deadline_is_lifted_once_the_caller_has_authenticated`.
    idle: Option<Duration>,
    /// The socket's timeouts are what was left of a deadline.
    short: bool,
    /// A write failed for good: the other side reads nothing more. What it had
    /// sent before is still here to be read, and rustls writes before it
    /// reads, so what it writes from now on is dropped.
    unheard: bool,
}

impl<S: Socket> Bounded<S> {
    fn remaining(&mut self) -> std::io::Result<Option<Duration>> {
        let Some(left) = self.until.left() else {
            if std::mem::take(&mut self.short) && self.idle.is_some() {
                self.stream.set_read_timeout(self.idle)?;
                self.stream.set_write_timeout(self.idle)?;
            }
            return Ok(None);
        };
        self.short = true;
        if left.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the other side took longer than it is given",
            ));
        }
        Ok(Some(left))
    }
}

impl<S: Socket> Socket for Bounded<S> {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.stream.set_read_timeout(timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.stream.set_write_timeout(timeout)
    }
    fn set_nonblocking(&self, on: bool) -> std::io::Result<()> {
        self.stream.set_nonblocking(on)
    }
}

impl<S: Socket> Read for Bounded<S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(left) = self.remaining()? {
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buf)
    }
}

impl<S: Socket> Write for Bounded<S> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(left) = self.remaining()? {
            self.stream.set_write_timeout(Some(left))?;
        }
        if self.unheard {
            return Ok(buf.len());
        }
        let written = self.stream.write(buf);
        self.unheard = written.as_ref().is_err_and(|error| {
            use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset};
            matches!(
                error.kind(),
                BrokenPipe | ConnectionAborted | ConnectionReset
            )
        });
        written
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// When a session must be done with what it is at, shared with the wrapper of
/// its socket, which rustls owns.
#[derive(Clone, Debug)]
pub struct Deadline {
    base: Instant,
    /// Milliseconds after `base`; none at [`u64::MAX`].
    at: Arc<AtomicU64>,
}

impl Deadline {
    fn of(limit: Duration) -> Self {
        let deadline = Self::none();
        deadline.within(limit);
        deadline
    }

    fn none() -> Self {
        Self {
            base: Instant::now(),
            at: Arc::new(AtomicU64::new(u64::MAX)),
        }
    }

    /// From now, `limit` for all that is read and written, whatever comes of
    /// it meanwhile.
    pub fn within(&self, limit: Duration) {
        let at = (self.base.elapsed() + limit).as_millis();
        let at = u64::try_from(at).unwrap_or(u64::MAX);
        self.at.store(at, Ordering::Relaxed);
    }

    /// Back to a timeout for each read.
    pub fn lift(&self) {
        self.at.store(u64::MAX, Ordering::Relaxed);
    }

    fn left(&self) -> Option<Duration> {
        let at = self.at.load(Ordering::Relaxed);
        let left = || Duration::from_millis(at).saturating_sub(self.base.elapsed());
        (at != u64::MAX).then(left)
    }
}

/// [`accept`], but the caller has `limit` to finish authenticating, in total.
///
/// Afterwards the socket goes back to `idle`, the per-read timeout the rest of
/// the conversation runs under. Only the part before the caller has proved
/// anything is bounded this way: an authenticated peer pushing a large chunk
/// over a slow link is doing what it is for.
pub fn accept_within<S: Socket>(
    config: &Arc<ServerConfig>,
    device: &DeviceKeys,
    stream: S,
    limit: Duration,
    idle: Duration,
) -> Result<Authenticated<ServerStream<Bounded<S>>>> {
    accept_timed(config, device, stream, limit, idle).map(|(authenticated, _)| authenticated)
}

/// An authenticated session, and what bounds what follows in it.
pub type Timed<S> = (Authenticated<ServerStream<Bounded<S>>>, Deadline);

/// [`accept_within`], with the deadline, lifted, for a server that gives each
/// request one: a timeout for each read is met for ever by a byte at a time.
///
/// # Errors
///
/// As [`accept`], or the time is up.
pub fn accept_timed<S: Socket>(
    config: &Arc<ServerConfig>,
    device: &DeviceKeys,
    stream: S,
    limit: Duration,
    idle: Duration,
) -> Result<Timed<S>> {
    let until = Deadline::of(limit);
    let bounded = Bounded {
        stream,
        until: until.clone(),
        idle: Some(idle),
        short: true,
        unheard: false,
    };
    let authenticated = accept(config, device, bounded)?;
    // The wrapper now belongs to rustls: it puts the idle timeout back itself.
    until.lift();
    Ok((authenticated, until))
}

/// How long the opening exchange may take, on either side.
///
/// Generous for a phone on a bad link -- the handshake is a few kilobytes and
/// two signatures -- and short enough that holding a slot costs an attacker a
/// fresh connection every quarter of a minute, and that a machine that takes
/// the connection and says nothing holds the dialler no longer.
pub const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(15);

/// [`connect`], within [`HANDSHAKE_DEADLINE`]; the socket then goes back to
/// `idle`, as [`accept_within`]'s does.
pub fn connect_within<S: Socket>(
    config: &Arc<ClientConfig>,
    device: &DeviceKeys,
    stream: S,
    expected: Option<DeviceId>,
    idle: Duration,
) -> Result<Authenticated<ClientStream<Bounded<S>>>> {
    let until = Deadline::of(HANDSHAKE_DEADLINE);
    let bounded = Bounded {
        stream,
        until: until.clone(),
        idle: Some(idle),
        short: true,
        unheard: false,
    };
    let authenticated = connect(config, device, bounded, expected)?;
    until.lift();
    Ok(authenticated)
}

/// Dial a peer and prove who each of you is.
///
/// `expected` pins the answer. Pass it whenever the identity is already known —
/// which is almost always, because addresses come from the coordinator and the
/// coordinator is not trusted to say who lives at one.
pub fn connect<S: Read + Write>(
    config: &Arc<ClientConfig>,
    device: &DeviceKeys,
    mut stream: S,
    expected: Option<DeviceId>,
) -> Result<Authenticated<ClientStream<S>>> {
    // An address, not a name, so the hello carries no server name at all
    // (rustls sends none for an address). Nothing checks it: verifying a
    // hostname against an anonymous certificate would be theatre. A fixed
    // name went out in clear in every hello this project sent, which a
    // censor's filter needs one rule to block, on any port (HANDOVER §8 19).
    let name = ServerName::from(std::net::IpAddr::from(std::net::Ipv4Addr::UNSPECIFIED));

    let mut session = ClientConnection::new(config.clone(), name)?;
    session.complete_io(&mut stream)?;
    let exporter = exporter_of(&session)?;

    let mut connection = Connection::new(StreamOwned::new(session, stream));

    connection.send(&auth::prove(device, &exporter))?;

    let hello: AuthHello = connection.receive()?.ok_or(TlsError::NoProof)?;
    // Both sides sign the same exporter under the same domain, and this side
    // spoke first: a listener can send this very proof back, and it verifies.
    // No honest peer is this device.
    if hello.device == device.device_id() {
        return Err(TlsError::ReflectedProof);
    }
    let peer = auth::check(&hello, &exporter, expected)?;

    Ok(Authenticated { peer, connection })
}

/// Whether `expected` answers on `stream`, as itself, within `limit` in
/// total: [`connect`] for a probe, which keeps nothing of the session.
///
/// [`connect`] alone waits as long as the peer likes, so a machine that takes
/// the connection and says nothing would hold its caller for ever.
///
/// # Errors
///
/// As [`connect`], or the time is up.
pub fn answers_within<S: Socket>(
    config: &Arc<ClientConfig>,
    device: &DeviceKeys,
    stream: S,
    expected: DeviceId,
    limit: Duration,
) -> Result<()> {
    let bounded = Bounded {
        stream,
        until: Deadline::of(limit),
        idle: None,
        short: true,
        unheard: false,
    };
    connect(config, device, bounded, Some(expected)).map(|_| ())
}

/// This session's channel binding material.
fn exporter_of<T>(session: &rustls::ConnectionCommon<T>) -> Result<[u8; EXPORTER_LEN]> {
    session
        .export_keying_material([0u8; EXPORTER_LEN], EXPORTER_LABEL, None)
        .map_err(|error| TlsError::NoExporter(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::SecretBytes;
    use std::net::TcpListener;

    /// A socket whose other side is gone, with what it sent still to be read.
    struct Gone(&'static [u8], std::io::ErrorKind);

    impl Read for Gone {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(self.1.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Socket for Gone {
        fn set_read_timeout(&self, _: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
        fn set_write_timeout(&self, _: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
        fn set_nonblocking(&self, _: bool) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// rustls writes what it still has before it reads: a write that failed is
    /// said once, then no longer stands before what had come. One that only
    /// waited too long is said each time.
    #[test]
    fn red_team_a_side_that_is_gone_is_said_once_and_what_it_sent_is_read() {
        use std::io::ErrorKind::{ConnectionReset, WouldBlock};
        let bounded = |error| Bounded {
            stream: Gone(b"came", error),
            until: Deadline::none(),
            idle: None,
            short: false,
            unheard: false,
        };
        let mut gone = bounded(ConnectionReset);
        assert_eq!(gone.write(b"ask").unwrap_err().kind(), ConnectionReset);
        assert_eq!(gone.write(b"left").expect("said already"), 4);
        let mut came = Vec::new();
        gone.read_to_end(&mut came).expect("read");
        assert_eq!(came, b"came");

        let mut slow = bounded(WouldBlock);
        for _ in 0..2 {
            assert_eq!(slow.write(b"ask").unwrap_err().kind(), WouldBlock);
        }
    }

    /// THE ATTACK, by a censor: its filter reads the clear part of every TLS
    /// hello and blocks those that name a server it dislikes, on any port. A
    /// fixed name went out in each hello this project sent, so one rule
    /// blocked every member in the country.
    #[test]
    fn red_team_a_hello_names_no_server_a_filter_could_match() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        let reader = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .expect("timeout");
            let mut hello = vec![0u8; 4096];
            let read = stream.read(&mut hello).unwrap_or(0);
            hello.truncate(read);
            hello
        });
        let stream = std::net::TcpStream::connect(address).expect("dial");
        let identity = Identity::generate().expect("identity");
        let config = identity.client_config().expect("config");
        let device = DeviceKeys::from_seed(&SecretBytes::new([5; 32]));
        let _ = connect(&config, &device, stream, None);
        let hello = reader.join().expect("reader");
        let extensions = hello_extensions(&hello);
        assert!(
            extensions.contains(&0x002b),
            "no supported_versions extension: this did not parse a TLS 1.3 hello ({extensions:?})"
        );
        assert!(
            !extensions.contains(&0x0000),
            "the hello carries a server_name extension, readable by any filter on the path"
        );
        assert!(
            !hello
                .windows(7)
                .any(|seen| seen.eq_ignore_ascii_case(b"itsanas")),
            "the hello carries the project's name in clear, for any filter to block"
        );
    }

    /// The extension types of the first TLS record of `bytes`, a client hello:
    /// record header (5), handshake header (4), version (2), random (32),
    /// session id, cipher suites, compression, then the extensions.
    fn hello_extensions(bytes: &[u8]) -> Vec<u16> {
        let length = |at: usize, width: usize| -> usize {
            bytes[at..at + width]
                .iter()
                .fold(0, |sum, byte| (sum << 8) | usize::from(*byte))
        };
        assert_eq!(bytes.first(), Some(&0x16), "not a handshake record");
        assert_eq!(bytes.get(5), Some(&0x01), "not a client hello");
        let mut at = 5 + 4 + 2 + 32;
        at += 1 + length(at, 1);
        at += 2 + length(at, 2);
        at += 1 + length(at, 1);
        let end = at + 2 + length(at, 2);
        at += 2;
        let mut types = Vec::new();
        while at + 4 <= end {
            types.push(u16::try_from(length(at, 2)).expect("two bytes"));
            at += 4 + length(at + 2, 2);
        }
        types
    }

    /// THE ATTACK: open a connection and feed the handshake one byte at a time,
    /// each a little inside the read timeout. No single read ever stalls long
    /// enough to trip it, so a per-read timeout never fires and the caller
    /// holds a server slot for as long as it keeps trickling. On a public port
    /// that is a way to fill every slot with nothing.
    #[test]
    fn red_team_a_handshake_trickled_a_byte_at_a_time_is_cut_off_at_the_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let config = Identity::generate().unwrap().server_config().unwrap();
        let device = DeviceKeys::from_seed(&SecretBytes::new([3; 32]));

        let trickler = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            // A TLS record header promising a full-sized record, so the server
            // keeps waiting for the rest rather than rejecting it on sight.
            let _ = stream.write_all(&[0x16, 0x03, 0x01, 0x40, 0x00]);
            for _ in 0..40 {
                if stream.write_all(&[0]).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });

        let (stream, _) = listener.accept().unwrap();
        let started = Instant::now();
        let outcome = accept_within(
            &config,
            &device,
            stream,
            Duration::from_millis(500),
            Duration::from_secs(30),
        );
        let took = started.elapsed();

        assert!(outcome.is_err(), "a trickled handshake was accepted");
        assert!(
            took < Duration::from_secs(2),
            "a caller trickling bytes held the handshake for {took:?} against a \
             500 ms deadline; every slot on a public listener can be held this way"
        );
        let _ = trickler.join();
    }

    /// THE ATTACK, by a listener on an address dialled without a pinned id:
    /// both sides sign the same exporter under the same domain and the
    /// dialler speaks first, so the listener sends the dialler's own proof
    /// back. It verified, and the dialler took the stranger for itself:
    /// placement was skipped and every chunk offered to it. Sabotage: drop
    /// the `ReflectedProof` check in `connect`.
    #[test]
    fn red_team_a_listener_that_echoes_the_callers_proof_is_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server_config = Identity::generate().unwrap().server_config().unwrap();

        let mirror = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut session = ServerConnection::new(server_config).unwrap();
            session.complete_io(&mut stream).unwrap();
            let mut connection = Connection::new(StreamOwned::new(session, stream));
            let hello: Option<AuthHello> = connection.receive().unwrap_or(None);
            if let Some(hello) = hello {
                let _ = connection.send(&hello);
            }
            // Held open until the dialler has decided.
            let _: Option<u32> = connection.receive().unwrap_or(None);
        });

        let stream = TcpStream::connect(address).unwrap();
        let client_config = Identity::generate().unwrap().client_config().unwrap();
        let device = DeviceKeys::from_seed(&SecretBytes::new([6; 32]));
        let outcome = connect(&client_config, &device, stream, None);
        assert!(
            matches!(outcome, Err(TlsError::ReflectedProof)),
            "a listener echoing the dialler's own proof was taken for the dialler itself: {:?}",
            outcome.map(|authenticated| authenticated.peer.short())
        );
        mirror.join().unwrap();
    }

    /// The deadline is for proving who you are, not for the conversation after.
    /// Left armed, it would cut off an honest peer pushing a large chunk over
    /// a slow link fifteen seconds into its session.
    #[test]
    fn the_deadline_is_lifted_once_the_caller_has_authenticated() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server_config = Identity::generate().unwrap().server_config().unwrap();
        let client_config = Identity::generate().unwrap().client_config().unwrap();
        let server_device = DeviceKeys::from_seed(&SecretBytes::new([4; 32]));
        let client_device = DeviceKeys::from_seed(&SecretBytes::new([5; 32]));

        let client = std::thread::spawn(move || {
            let stream = TcpStream::connect(address).unwrap();
            let Authenticated { mut connection, .. } =
                connect(&client_config, &client_device, stream, None).unwrap();
            // Longer than the deadline, after authenticating.
            std::thread::sleep(Duration::from_millis(800));
            connection.send(&7u32).unwrap();
        });

        let (stream, _) = listener.accept().unwrap();
        let Authenticated { mut connection, .. } = accept_within(
            &server_config,
            &server_device,
            stream,
            Duration::from_millis(400),
            Duration::from_secs(30),
        )
        .unwrap();
        let received: Option<u32> = connection.receive().unwrap_or(None);
        assert_eq!(
            received,
            Some(7),
            "an authenticated peer was cut off by the handshake deadline"
        );
        client.join().unwrap();
    }
}
