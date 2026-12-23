//! Questions about shared folders, asked by either end of a session: a phone,
//! and a machine behind a router, is dialled by nobody, and gives what it
//! changed over the connection it made ([`Request::SharedTurn`]).

use std::{
    io::{Read, Write},
    time::Instant,
};

use itsanas_crypto::{DeviceId, UserId};
use itsanas_wire::Connection;

use crate::{
    error::{NetError, Result},
    protocol::{PROTOCOL_WITH_SHARED_FOLDERS, Request, Response},
    service::{
        PeerService,
        shared::{NOT_SHARED, Shares, is_shared},
    },
};

use super::client::PeerClient;

/// What the side that gave the turn answers once it waited long enough.
pub const TURN_IS_OVER: &str = "the turn is over; the rest at the next session";

/// Put `request` to the other end. A refusal is an error, as is the answer to
/// something else.
fn asked<S: Read + Write>(connection: &mut Connection<S>, request: &Request) -> Result<Response> {
    let answer: Response = connection.exchange(request)?;
    let expected = match (request, &answer) {
        (_, Response::Refused(reason)) => return Err(NetError::Refused(reason.clone())),
        (Request::SharedOffers, Response::SharedOffers(_))
        | (Request::SharedList { .. }, Response::SharedList { .. })
        | (Request::SharedRead { .. }, Response::SharedPiece { .. })
        | (Request::SharedTurn, Response::SharedTurn) => return Ok(answer),
        (Request::SharedOffers, _) => "the folders shared",
        (Request::SharedList { .. }, _) => "a page of a shared folder",
        (Request::SharedRead { .. }, _) => "a piece of a shared file",
        _ => "a turn to ask",
    };
    Err(NetError::UnexpectedResponse { expected })
}

/// The listening side of [`Request::SharedTurn`], from `peer`: refused unless
/// something may be shared with its account, or the questions asked and the
/// turn given back.
pub(super) fn take_turn<S: Read + Write>(
    connection: &mut Connection<S>,
    peer: DeviceId,
    service: &PeerService<'_>,
) -> Result<()> {
    let Some((shares, account)) = service.sharing_with(peer) else {
        connection.send(&Response::Refused(NOT_SHARED.to_owned()))?;
        return Ok(());
    };
    connection.send(&Response::SharedTurn)?;
    shares.turn(account, &mut |request| asked(connection, request));
    connection.send(&Request::SharedTurn)?;
    Ok(())
}

impl PeerClient {
    /// Whether this peer knows of shared folders.
    #[must_use]
    pub const fn knows_shared_folders(&self) -> bool {
        self.spoken >= PROTOCOL_WITH_SHARED_FOLDERS
    }

    /// Ask one of the questions about shared folders.
    ///
    /// # Errors
    ///
    /// If the peer is too old to be asked, refuses, or the line is lost.
    pub fn ask_shared(&mut self, request: &Request) -> Result<Response> {
        if !self.knows_shared_folders() {
            return Err(NetError::Refused("an older ITSaNAS".to_owned()));
        }
        asked(&mut self.connection, request)
    }

    /// Let the peer ask about what `shares` says is shared with `account`, its
    /// own, until it is done or `until`.
    ///
    /// # Errors
    ///
    /// As [`Self::ask_shared`].
    pub fn give_turn(
        &mut self,
        shares: &dyn Shares,
        account: UserId,
        until: Instant,
    ) -> Result<()> {
        self.ask_shared(&Request::SharedTurn)?;
        loop {
            let answer = match self.connection.receive::<Request>()? {
                Some(Request::SharedTurn) => return Ok(()),
                None => return Err(NetError::Refused("closed during its turn".to_owned())),
                Some(_) if Instant::now() >= until => Response::Refused(TURN_IS_OVER.to_owned()),
                Some(request) if is_shared(&request) && request.is_acceptable() => {
                    shares.answer(account, &request)
                }
                Some(_) => Response::Refused(NOT_SHARED.to_owned()),
            };
            self.connection.send(&answer)?;
        }
    }
}
