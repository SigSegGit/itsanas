//! The dialling side: connecting to a peer directly or through a relay, and
//! what an offer to store came back as.

use std::{
    net::{SocketAddr, ToSocketAddrs},
    time::{Duration, Instant},
};

use itsanas_crypto::{DeviceId, DeviceKeys, UserId};
use itsanas_tls::{Authenticated, Identity, reach::connect_to_one_of};
use itsanas_wire::Connection;

use crate::{
    error::{NetError, Result},
    protocol::{MIN_PROTOCOL_VERSION, PROTOCOL_VERSION, Request, Response},
};

use super::{Budgeted, Limits};

/// What a peer did with something offered for storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// It stored it.
    Taken,
    /// It already had it, which is ordinary: re-offering a log tip is.
    AlreadyHeld,
    /// It said no.
    ///
    /// Kept apart from `AlreadyHeld`, which it used to share a `false` with, so
    /// a host refusing everything read exactly like a round with nothing to do.
    Refused(Refusal),
}

/// Why a peer refused an offer.
///
/// Kinds rather than the peer's sentence, so a report stays `Copy` and a
/// hostile peer's text never reaches a log line through this path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It has no room left under its pledge, or pledged nothing.
    PledgeFull,
    /// It has room, and its machine is overloaded for now (`OVERLOADED`).
    ///
    /// Kept apart from [`Self::PledgeFull`], which it first read as: a machine
    /// busy for an hour was taken for one that lets room it does not have.
    Busy,
    /// A segment that does not verify or does not follow its chain: the one
    /// kind that says what was sent is wrong (`SEGMENT_REJECTED`).
    Rejected,
    /// It has room, but not for this account: the account has stored there
    /// what its pledge earns (§8 1c).
    ///
    /// Kept apart from [`Self::Rejected`], which it used to read as, because
    /// the two call for opposite answers. A rejection says something was
    /// wrong with what was sent. This says the account's share on that host
    /// is spent: the owner can pledge more, or let the host evict copies it
    /// has to spare ([`PeerClient::may_evict`]), and the host is no worse a
    /// place for the account's data than before.
    AccountFull,
    /// The host has not confirmed this device of another account with its
    /// coordinator lately (`UNCONFIRMED`): nothing was wrong with what was
    /// sent. Read as [`Self::Rejected`], it sent a session after segments and
    /// chains when the answer was a coordinator (`tests/route.rs`, 2026-10-30).
    Unconfirmed,
    /// The coordinator says this device was withdrawn by its account.
    Withdrawn,
    /// This account's devices failed the host's storage audits.
    Contradicted,
    /// The host took this account's share for today (`DAILY_SHARE`): nothing
    /// more from it until the UTC day turns, and nothing is wrong with what
    /// was sent or with what the account stores there.
    ///
    /// Kept apart from [`Self::AccountFull`], which it first read as: a full
    /// account answers by letting the host evict spare copies, and evicting
    /// on a spent day dropped copies that could not be put back before
    /// tomorrow.
    DailyShare,
    /// The host lends no more on promises alone (`UNPROVEN_FULL`): this
    /// account earns more there by hosting something for it.
    Unproven,
    /// The host stores only for a device that presents its account's claim
    /// (`UPDATE_REQUIRED`): one of the two runs an older ITSaNAS.
    UpdateRequired,
    /// The host's hosting disk is away (`HOSTING_AWAY`), a USB disk
    /// unplugged: not here for now, nothing lost.
    Away,
    /// The host's own storage failed while storing (`HOST_STORAGE_FAILING`):
    /// nothing was wrong with what was sent.
    HostFailing,
    /// A refusal whose words this version does not know: an older or newer
    /// host, or a reason with no kind of its own. Its log says why.
    Other,
}

impl Offer {
    pub(super) fn from_response(answer: Response) -> Result<Self> {
        match answer {
            Response::Stored { accepted: true } => Ok(Self::Taken),
            Response::Stored { accepted: false } => Ok(Self::AlreadyHeld),
            Response::Refused(reason) => Ok(Self::Refused(Refusal::from_text(&reason))),
            _ => Err(NetError::UnexpectedResponse { expected: "stored" }),
        }
    }
}

impl Refusal {
    /// Every kind, once.
    pub const ALL: [Self; 13] = [
        Self::PledgeFull,
        Self::Busy,
        Self::Rejected,
        Self::AccountFull,
        Self::Unconfirmed,
        Self::Withdrawn,
        Self::Contradicted,
        Self::DailyShare,
        Self::Unproven,
        Self::UpdateRequired,
        Self::Away,
        Self::HostFailing,
        Self::Other,
    ];

    /// The kind of a host's refusal, from its text.
    ///
    /// Texts, not a wire type, so an older host is still read: one whose
    /// words this version does not know is [`Self::Other`], never
    /// [`Self::Rejected`], which says the sender was at fault.
    fn from_text(reason: &str) -> Self {
        use crate::service::{
            ACCOUNT_FULL, CONTRADICTED, DAILY_SHARE, HOST_STORAGE_FAILING, HOSTING_AWAY,
            OVERLOADED, PLEDGE_EXHAUSTED, SEGMENT_REJECTED, UNCONFIRMED, UNPROVEN_FULL,
            UPDATE_REQUIRED, WITHDRAWN,
        };
        // Prefixes, where a host appends figures or the store's words for
        // the operator's log; equality where the text is the whole answer.
        let prefixed = [
            (ACCOUNT_FULL, Self::AccountFull),
            (DAILY_SHARE, Self::DailyShare),
            (SEGMENT_REJECTED, Self::Rejected),
        ];
        let exact = [
            (PLEDGE_EXHAUSTED, Self::PledgeFull),
            (OVERLOADED, Self::Busy),
            (UNCONFIRMED, Self::Unconfirmed),
            (WITHDRAWN, Self::Withdrawn),
            (CONTRADICTED, Self::Contradicted),
            (UNPROVEN_FULL, Self::Unproven),
            (UPDATE_REQUIRED, Self::UpdateRequired),
            (HOSTING_AWAY, Self::Away),
            (HOST_STORAGE_FAILING, Self::HostFailing),
        ];
        prefixed
            .iter()
            .find(|(text, _)| reason.starts_with(text))
            .or_else(|| exact.iter().find(|(text, _)| reason == *text))
            .map_or(Self::Other, |(_, kind)| *kind)
    }

    /// Whether every further offer to this host this round would be refused
    /// the same way, so offering on only sends bytes to be refused.
    ///
    /// A full pledge, a full account and a spent day are handled where they
    /// are met, each with its own consequence; these say nothing about what
    /// was sent, and nothing the next chunk changes. Before them a host that
    /// lent no more on promises was offered every chunk the account had.
    #[must_use]
    pub const fn is_lasting(self) -> bool {
        matches!(
            self,
            Self::Unproven
                | Self::Unconfirmed
                | Self::Withdrawn
                | Self::Contradicted
                | Self::UpdateRequired
                | Self::Away
                | Self::HostFailing
                | Self::Other
        )
    }

    /// Whether the host's answer changes only as this account hosts more, or
    /// is judged anew, never within minutes: it is offered nothing for
    /// [`FULL_RETRY`](crate::session::FULL_RETRY), as a host with no room is.
    /// One that has not confirmed this device yet, wants an update or has its
    /// disk away may take chunks at the next round.
    #[must_use]
    pub const fn is_slow_to_change(self) -> bool {
        matches!(self, Self::Unproven | Self::Withdrawn | Self::Contradicted)
    }
}

/// A connection to a peer, from the asking side.
pub struct PeerClient {
    pub(super) connection:
        Connection<itsanas_tls::session::ClientStream<itsanas_tls::Bounded<Budgeted>>>,
    peer_device: DeviceId,
    /// The version both sides agreed to speak.
    ///
    /// Not a formality: a verb added after that version does not exist for this
    /// peer, and sending it would fail the connection rather than the feature.
    /// Every caller of a newer request asks this first.
    pub(super) spoken: u16,
    /// The address the socket reached, for a direct session only: over a
    /// splice it would be the relay's, which says nothing about the peer.
    direct: Option<std::net::IpAddr>,
    /// The relay this session went through, when it did.
    via: Option<std::net::IpAddr>,
    /// When a push stops sending chunks ([`super::SENDING_BUDGET`]).
    sends_until: Instant,
    /// It keeps no spare copies for this account: asked once a session.
    pub(super) no_spares: bool,
}

impl std::fmt::Debug for PeerClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PeerClient")
            .field("peer_device", &self.peer_device)
            .finish_non_exhaustive()
    }
}

impl PeerClient {
    /// Connect, authenticate, and complete the opening exchange.
    ///
    /// `expect` pins which device must answer. Pass it whenever the identity is
    /// known — addresses come from the coordinator, and the coordinator is not
    /// trusted to say who lives at one.
    pub fn connect(
        address: impl ToSocketAddrs,
        device: &DeviceKeys,
        owner: UserId,
        expect: Option<DeviceId>,
    ) -> Result<Self> {
        Self::connect_within(address, device, owner, expect, None)
    }

    /// [`Self::connect`], with the whole conversation bounded by `limits`,
    /// handshake included: once its budget is spent every read and write fails, so a
    /// peer that stalls cannot hold the caller past it. The daemon passes
    /// [`PEER_SESSION_BUDGET`](super::PEER_SESSION_BUDGET).
    pub fn connect_within(
        address: impl ToSocketAddrs,
        device: &DeviceKeys,
        owner: UserId,
        expect: Option<DeviceId>,
        limits: impl Into<Limits>,
    ) -> Result<Self> {
        Self::dial(
            address,
            device,
            owner,
            expect,
            limits.into(),
            PROTOCOL_VERSION,
        )
    }

    /// [`Self::connect`] as a node of an older release would: offering
    /// `offering` and speaking no verb added after it. For the tests that keep
    /// every gate working against the oldest version in the window (HANDOVER
    /// §8 18); a real node always offers [`PROTOCOL_VERSION`].
    #[doc(hidden)]
    pub fn connect_offering(
        address: impl ToSocketAddrs,
        device: &DeviceKeys,
        owner: UserId,
        expect: Option<DeviceId>,
        offering: u16,
    ) -> Result<Self> {
        Self::dial(address, device, owner, expect, None.into(), offering)
    }

    fn dial(
        address: impl ToSocketAddrs,
        device: &DeviceKeys,
        owner: UserId,
        expect: Option<DeviceId>,
        limits: Limits,
        offering: u16,
    ) -> Result<Self> {
        let addresses: Vec<SocketAddr> = address.to_socket_addrs()?.collect();

        let stream = connect_to_one_of(&addresses)?;
        stream.set_nodelay(true)?;
        let direct = stream.peer_addr().ok().map(|address| address.ip());
        Self::establish(
            Budgeted::new(Box::new(stream), limits),
            device,
            owner,
            expect,
            direct,
            offering,
        )
    }

    /// Reach `target` through `relay`, a peer it has parked on (§8 0v).
    ///
    /// The relay is dialled and proven like any peer, asked to splice, and
    /// then a second, end-to-end session is run over the splice, with
    /// `target` pinned: the relay passes ciphertext it cannot read, and a
    /// relay answering in `target`'s place fails that session's proof.
    ///
    /// # Errors
    ///
    /// The relay's refusal, a relay older than
    /// [`crate::protocol::PROTOCOL_WITH_RELAY`], or anything `connect` fails on.
    pub fn connect_relayed(
        relay: impl ToSocketAddrs,
        relay_device: DeviceId,
        target: DeviceId,
        device: &DeviceKeys,
        owner: UserId,
        limits: impl Into<Limits>,
    ) -> Result<Self> {
        let limits = limits.into();
        let budget = limits.budget;
        let mut outer = Self::connect_within(relay, device, owner, Some(relay_device), limits)?;
        if outer.spoken < crate::protocol::PROTOCOL_WITH_RELAY {
            return Err(NetError::Refused(crate::relay::RELAY_TOO_OLD.to_owned()));
        }
        match outer.request(&Request::Splice { to: target })? {
            Response::Spliced => {}
            Response::Refused(reason) => return Err(NetError::Refused(reason)),
            _ => {
                return Err(NetError::UnexpectedResponse {
                    expected: "spliced",
                });
            }
        }
        let via = outer.direct;
        let (stream, rest) = outer.connection.into_parts();
        // What halts the outer session is inside `stream` and halts this one.
        let spliced = Box::new(crate::relay::Prefixed::new(rest, stream));
        let mut spliced = Self::establish(
            Budgeted::new(spliced, budget.into()),
            device,
            owner,
            Some(target),
            None,
            PROTOCOL_VERSION,
        )?;
        spliced.via = via;
        Ok(spliced)
    }

    /// Send chunks for `time` from now at most, instead of
    /// [`SENDING_BUDGET`](super::SENDING_BUDGET) from the start.
    pub fn send_for(&mut self, time: Duration) {
        self.sends_until = Instant::now() + time;
    }

    /// When a push stops sending chunks.
    pub(crate) const fn sends_until(&self) -> Instant {
        self.sends_until
    }

    /// The stream back, and what was read past the last message: a park
    /// becomes a splice (§8 0v).
    pub(crate) fn into_parts(
        self,
    ) -> (
        itsanas_tls::session::ClientStream<itsanas_tls::Bounded<Budgeted>>,
        Vec<u8>,
    ) {
        self.connection.into_parts()
    }

    fn establish(
        stream: Budgeted,
        device: &DeviceKeys,
        owner: UserId,
        expect: Option<DeviceId>,
        direct: Option<std::net::IpAddr>,
        offering: u16,
    ) -> Result<Self> {
        let identity = Identity::generate()?;
        let Authenticated { peer, connection } = itsanas_tls::session::connect_within(
            &identity.client_config()?,
            device,
            stream,
            expect,
            super::IO_TIMEOUT,
        )?;

        let mut client = Self {
            connection,
            peer_device: peer,
            spoken: MIN_PROTOCOL_VERSION,
            direct,
            via: None,
            sends_until: Instant::now() + super::SENDING_BUDGET,
            no_spares: false,
        };

        // Version negotiation after authentication, so an incompatible peer
        // fails legibly rather than on some later message.
        match client.request(&Request::Hello {
            protocol: offering,
            device: device.device_id(),
            owner,
        })? {
            Response::Hello { protocol, .. } => {
                if protocol < MIN_PROTOCOL_VERSION {
                    return Err(NetError::UnsupportedProtocolVersion {
                        found: protocol,
                        supported: PROTOCOL_VERSION,
                    });
                }
                // Capped at what this node knows how to speak. A peer answering
                // with something higher is newer than us and has agreed to come
                // down; believing its number would have us using verbs we do
                // not have.
                client.spoken = protocol.min(offering);
            }
            Response::Refused(reason) => return Err(NetError::Refused(reason)),
            _ => {
                return Err(NetError::UnexpectedResponse { expected: "hello" });
            }
        }

        Ok(client)
    }

    /// The device on the other end, as it *proved* itself — not as it claimed.
    #[must_use]
    pub const fn peer_device(&self) -> DeviceId {
        self.peer_device
    }

    /// The address this session reached the peer at, if it reached it
    /// directly; `None` through a relay.
    #[must_use]
    pub const fn direct_address(&self) -> Option<std::net::IpAddr> {
        self.direct
    }

    /// The address that says which network this peer counts under: its own
    /// when dialled directly, its relay's otherwise. Parked machines in one
    /// house are one household, and ten emulators behind one relay must not
    /// read as ten networks.
    #[must_use]
    pub const fn network_address(&self) -> Option<std::net::IpAddr> {
        match self.direct {
            Some(address) => Some(address),
            None => self.via,
        }
    }

    /// Bytes that went through, both ways, up to the last answer.
    #[must_use]
    pub const fn carried(&self) -> u64 {
        self.connection.carried()
    }

    /// Whether the line was lost: every further request fails at once.
    #[must_use]
    pub const fn is_broken(&self) -> bool {
        self.connection.is_broken()
    }

    /// The protocol version both sides settled on.
    #[must_use]
    pub const fn spoken(&self) -> u16 {
        self.spoken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_that_had_this_accounts_share_for_today_takes_nothing_more_this_round() {
        // Its own refusal, not a full account: the sender stops offering to
        // this host this round, and lets it evict nothing.
        // Sabotage: drop the `DAILY_SHARE` arm in `Offer::from_response`.
        let spent = format!(
            "{}: 2147483648 of 2147483648 bytes",
            crate::service::DAILY_SHARE
        );
        assert_eq!(
            Offer::from_response(Response::Refused(spent)).unwrap(),
            Offer::Refused(Refusal::DailyShare)
        );
    }

    #[test]
    fn a_host_that_has_no_room_for_this_account_is_not_reported_as_rejecting_it() {
        // The two refusals call for opposite answers: a rejection means what
        // was sent is wrong, a full account means its share there is spent,
        // and only the second is answered by letting the host evict spares.
        // Sabotage: drop the `ACCOUNT_FULL` arm in `Offer::from_response`.
        let full = format!(
            "{}: 300 of 300 bytes (pledged 700, proved 0)",
            crate::service::ACCOUNT_FULL
        );
        assert_eq!(
            Offer::from_response(Response::Refused(full)).unwrap(),
            Offer::Refused(Refusal::AccountFull),
            "a full account read as a host that rejects what it is sent"
        );
        assert_eq!(
            Offer::from_response(Response::Refused(
                crate::service::PLEDGE_EXHAUSTED.to_owned()
            ))
            .unwrap(),
            Offer::Refused(Refusal::PledgeFull)
        );
        assert_eq!(
            Offer::from_response(Response::Refused(
                crate::service::UPDATE_REQUIRED.to_owned()
            ))
            .unwrap(),
            Offer::Refused(Refusal::UpdateRequired),
            "a refusal that is not about room read as one that is"
        );
    }

    #[test]
    fn red_team_a_host_waiting_on_its_coordinator_is_not_reported_as_rejecting_the_segments() {
        // tests/route.rs, 2026-10-30: a host of another account refused every
        // offer because no coordinator had confirmed the owner's device, and
        // the owner's log said "a segment that does not verify, or does not
        // follow its chain" -- an investigation went after segments and chains
        // when the answer was `itsanas coordinator --device`. Sabotage: drop
        // any one of the three arms in `Offer::from_response`.
        for (text, want) in [
            (crate::service::UNCONFIRMED, Refusal::Unconfirmed),
            (crate::service::WITHDRAWN, Refusal::Withdrawn),
            (crate::service::CONTRADICTED, Refusal::Contradicted),
        ] {
            assert_eq!(
                Offer::from_response(Response::Refused(text.to_owned())).unwrap(),
                Offer::Refused(want),
                "the owner was told its segments were bad when the host said: {text}"
            );
        }
    }

    /// Every refusal a host words has its own kind, and only a segment the
    /// host found wrong reads as [`Refusal::Rejected`]: the owner was told
    /// "a segment that does not verify" for a host that lent no more on
    /// promises, one that wanted an update, one whose disk was away or
    /// failing, and every reason this version had no word for. Sabotage:
    /// drop any arm of `Refusal::from_text`, or read an unknown text as
    /// `Rejected`.
    #[test]
    fn every_host_refusal_has_its_own_kind() {
        let kind = |text: &str| Refusal::from_text(text);
        assert_eq!(kind(crate::service::UNPROVEN_FULL), Refusal::Unproven);
        assert_eq!(
            kind(crate::service::UPDATE_REQUIRED),
            Refusal::UpdateRequired
        );
        assert_eq!(kind(crate::service::HOSTING_AWAY), Refusal::Away);
        assert_eq!(kind(crate::service::OVERLOADED), Refusal::Busy);
        assert_eq!(
            kind(crate::service::HOST_STORAGE_FAILING),
            Refusal::HostFailing
        );
        let chain = format!(
            "{}: segment ab12 claims to follow cd34, but the previous segment on this chain is ef56",
            crate::service::SEGMENT_REJECTED
        );
        assert_eq!(kind(&chain), Refusal::Rejected);
        for unknown in [
            "this device's claim is for another account",
            "index database: the disk is full",
            "segment ab12 claims to follow cd34",
        ] {
            assert_eq!(
                kind(unknown),
                Refusal::Other,
                "a refusal this version cannot name was blamed on what was sent: {unknown}"
            );
        }
        for lasting in [
            Refusal::Unproven,
            Refusal::UpdateRequired,
            Refusal::Away,
            Refusal::HostFailing,
            Refusal::Other,
        ] {
            assert!(lasting.is_lasting(), "{lasting:?}");
        }
        assert!(!Refusal::Rejected.is_lasting());
    }
}
