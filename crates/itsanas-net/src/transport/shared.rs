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
    protocol::{PROTOCOL_WITH_INVITED, PROTOCOL_WITH_SHARED_FOLDERS, Request, Response},
    service::{
        PeerService,
        shared::{Asks, NOT_SHARED, Shares, is_shared},
    },
};

use super::client::PeerClient;

/// What the side that gave the turn answers once it waited long enough.
pub const TURN_IS_OVER: &str = "the turn is over; the rest at the next session";

/// The other end of a connection, asked about shared folders.
#[derive(Debug)]
pub struct Line<'a, S>(&'a mut Connection<S>);

impl<S: Read + Write> Asks for Line<'_, S> {
    fn ask(&mut self, request: &Request) -> Result<Response> {
        checked(request, self.0.exchange(request)?)
    }

    fn ask_each(
        &mut self,
        requests: &[Request],
        heard: &mut dyn FnMut(Result<Response>),
    ) -> Result<()> {
        let mut sent = 0;
        let mut broken = Ok(());
        while sent < requests.len() && broken.is_ok() {
            broken = self.0.ask(&requests[sent]);
            sent += usize::from(broken.is_ok());
        }
        // A line that breaks has often brought answers not read yet.
        for request in &requests[..sent] {
            match self.0.answer() {
                Ok(answer) => heard(checked(request, answer)),
                Err(error) => {
                    broken?;
                    return Err(error.into());
                }
            }
        }
        Ok(broken?)
    }
}

/// `answer` when it is one to `request`. A refusal is an error, as is the
/// answer to something else.
fn checked(request: &Request, answer: Response) -> Result<Response> {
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
    shares.turn(account, &mut Line(connection));
    connection.send(&Request::SharedTurn)?;
    Ok(())
}

impl PeerClient {
    /// Show the secret of an invitation this peer's account made: whether this
    /// account, which goes by `name`, has the room it promises. `None` from a
    /// peer too old to be asked.
    ///
    /// # Errors
    ///
    /// If the peer refuses to say, or the line is lost.
    pub fn show_invitation(&mut self, secret: [u8; 32], name: &str) -> Result<Option<bool>> {
        if self.spoken < PROTOCOL_WITH_INVITED {
            return Ok(None);
        }
        let name = name.to_owned();
        match self.request(&Request::Invited { secret, name })? {
            Response::Stored { accepted } => Ok(Some(accepted)),
            Response::Refused(reason) => Err(NetError::Refused(reason)),
            _ => Err(NetError::UnexpectedResponse {
                expected: "whether the invitation is taken",
            }),
        }
    }

    /// Whether this peer knows of shared folders.
    #[must_use]
    pub const fn knows_shared_folders(&self) -> bool {
        self.spoken >= PROTOCOL_WITH_SHARED_FOLDERS
    }

    /// This peer, to be asked about shared folders.
    ///
    /// # Errors
    ///
    /// If it is too old to be.
    pub fn about_shared(&mut self) -> Result<impl Asks + '_> {
        if !self.knows_shared_folders() {
            return Err(NetError::Refused("an older ITSaNAS".to_owned()));
        }
        Ok(Line(&mut self.connection))
    }

    /// Let the peer ask about what `shares` says is shared with `account`, its
    /// own, until it is done or `until`.
    ///
    /// # Errors
    ///
    /// If the peer is too old, refuses the turn, or the line is lost.
    pub fn give_turn(
        &mut self,
        shares: &dyn Shares,
        account: UserId,
        until: Instant,
    ) -> Result<()> {
        self.about_shared()?.ask(&Request::SharedTurn)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What came is there to be read, and the line takes `left` writes more.
    struct Breaking {
        came: std::io::Cursor<Vec<u8>>,
        left: usize,
    }

    impl Read for Breaking {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.came.read(out)
        }
    }

    impl Write for Breaking {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            if self.left == 0 {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            self.left -= 1;
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Three pieces asked for over a line that takes `left` requests, with `came`
    /// answers on their way: those heard, and how it ended.
    fn asked(came: usize, left: usize) -> (usize, Result<()>) {
        let piece = Response::SharedPiece { bytes: vec![7; 9] };
        let answer = itsanas_wire::encode(&piece).expect("encode");
        let came = std::io::Cursor::new(answer.repeat(came));
        let mut connection = Connection::new(Breaking { came, left });
        let request = |chunk| Request::SharedRead {
            share: [1; 16],
            path: "a".to_owned(),
            content_hash: [2; 32],
            chunk,
        };
        let mut heard = 0;
        let ended = Line(&mut connection).ask_each(&[0, 1, 2].map(request), &mut |answer| {
            assert!(matches!(answer, Ok(Response::SharedPiece { .. })));
            heard += 1;
        });
        (heard, ended)
    }

    /// Every answer that came is read after a request that cannot go, and it
    /// ends with why that one could not, even when an answer is missing too;
    /// one unanswered on a line that holds ends it after those that came.
    #[test]
    fn red_team_a_line_that_breaks_while_asked_says_so_and_loses_no_answer_read() {
        for came in [2, 1, 0] {
            let (heard, ended) = asked(came, 2);
            assert_eq!(heard, came, "an answer that came was thrown away");
            let why = format!("{:?}", ended.expect_err("the third never went"));
            assert!(why.contains("BrokenPipe"), "{why}");
        }
        let (heard, ended) = asked(2, 3);
        assert_eq!(heard, 2);
        assert!(ended.is_err(), "the third was never answered");
    }
}
