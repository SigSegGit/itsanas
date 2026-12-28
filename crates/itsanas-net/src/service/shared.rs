//! Folders two accounts share, on the serving side: which caller is asked
//! about which account, and the turn the other way round.

use itsanas_crypto::{DeviceId, UserId};

use crate::{
    error::Result,
    protocol::{Request, Response},
    service::PeerService,
};

/// How a side of a session puts questions to the other ([`Shares::turn`]). A
/// refusal is an error.
pub trait Asks {
    /// Ask one.
    ///
    /// # Errors
    ///
    /// If the other side refuses, or the line is lost.
    fn ask(&mut self, request: &Request) -> Result<Response>;

    /// Ask all of `requests` before the first answer is read, and hand each to
    /// `heard` as it comes: one question a round trip is a crawl on a phone's
    /// line. A few dozen at most.
    ///
    /// # Errors
    ///
    /// If the line is lost; what was heard before stays heard.
    fn ask_each(
        &mut self,
        requests: &[Request],
        heard: &mut dyn FnMut(Result<Response>),
    ) -> Result<()> {
        for request in requests {
            heard(self.ask(request));
        }
        Ok(())
    }
}

impl<F: FnMut(&Request) -> Result<Response>> Asks for F {
    fn ask(&mut self, request: &Request) -> Result<Response> {
        self(request)
    }
}

/// What this node's account shares with others: a trait for the reason
/// [`crate::service::Owners`] is one.
pub trait Shares: Sync {
    /// Answer one of the requests about shared folders ([`is_shared`]), or an
    /// invitation shown ([`Request::Invited`]), from a confirmed device of
    /// `account`.
    fn answer(&self, account: UserId, request: &Request) -> Response;

    /// The peer, a confirmed device of `account`, answers questions for a
    /// moment ([`Request::SharedTurn`]): take from it what it shares.
    fn turn(&self, account: UserId, ask: &mut dyn Asks);
}

/// Whether `request` is about shared folders.
#[must_use]
pub const fn is_shared(request: &Request) -> bool {
    matches!(
        request,
        Request::SharedOffers | Request::SharedList { .. } | Request::SharedRead { .. }
    )
}

/// What a node answers about folders when it shares none with the caller, or
/// cannot tell whose the caller is: the same words, whatever was asked.
pub const NOT_SHARED: &str = "nothing here is shared with this device's account";

impl<'a> PeerService<'a> {
    /// Answer about shared folders from `shares`. Without it, nothing is.
    #[must_use]
    pub fn with_shares(mut self, shares: &'a dyn Shares) -> Self {
        self.shares = Some(shares);
        self
    }

    /// The shares, and the account they are asked about: the one a claim
    /// `caller` presented names, confirmed lately and not withdrawn.
    pub(crate) fn sharing_with(&self, caller: DeviceId) -> Option<(&'a dyn Shares, UserId)> {
        let shares = self.shares?;
        let account = self.owners?.confirmed_again(caller)?;
        (account != self.store.owner()).then_some((shares, account))
    }

    pub(super) fn shared(&self, caller: DeviceId, request: &Request) -> Response {
        match self.sharing_with(caller) {
            Some((shares, account)) => shares.answer(account, request),
            None => Response::Refused(NOT_SHARED.to_owned()),
        }
    }
}
