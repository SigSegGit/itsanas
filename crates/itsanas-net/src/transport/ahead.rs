//! What a peer sent past the request being answered: chunks that come one
//! behind the other are written together, and the disk is waited for once
//! ([`itsanas_store::Vault::put_chunks`]).

use std::{
    io::{Read, Write},
    time::Duration,
};

use itsanas_tls::Socket;
use itsanas_wire::{Connection, StreamError};

use super::{IO_TIMEOUT, MOST_ON_THE_WAY, timed_out};
use crate::{error::Result, protocol::Request};

/// Chunks a peer sent that are written together: half of what it has on the
/// way, so that more comes while they are.
const STORED_AT_ONCE: usize = MOST_ON_THE_WAY / 2;
/// And how many bytes, at most one chunk past it.
const STORED_AT_ONCE_BYTES: usize = 2 << 20;
/// How long the next chunk may keep those before it waiting: longer once the
/// disk was seen to take its time, and never more than this part of it.
const COMES_WITHIN: Duration = Duration::from_millis(2);
const OF_A_WRITE: u32 = 8;
/// However long that was.
const WAITED_FOR: Duration = Duration::from_millis(50);

/// What was read past the request being answered: the next one, or how the
/// line ended.
#[derive(Default)]
pub(super) struct Ahead {
    next: Option<std::result::Result<Option<Request>, StreamError>>,
    /// How long the last ones took to be written.
    pub(super) took: Duration,
}

impl Ahead {
    pub(super) fn next<S: Read + Write>(
        &mut self,
        connection: &mut Connection<S>,
    ) -> Result<Option<Request>> {
        let next = self.next.take();
        Ok(next.unwrap_or_else(|| connection.receive())?)
    }

    /// `first`, and the chunks that came right behind it when it is one.
    pub(super) fn with_those_behind<S: Socket>(
        &mut self,
        connection: &mut Connection<S>,
        first: Request,
    ) -> Result<Vec<Request>> {
        let size = |request: &Request| match request {
            Request::StoreChunk { sealed, .. } => Some(sealed.len()),
            _ => None,
        };
        let mut bytes = size(&first);
        let mut together = vec![first];
        if bytes.is_none() {
            return Ok(together);
        }
        let within = (self.took / OF_A_WRITE).clamp(COMES_WITHIN, WAITED_FOR);
        connection.stream().set_read_timeout(Some(within))?;
        while together.len() < STORED_AT_ONCE && bytes < Some(STORED_AT_ONCE_BYTES) {
            match connection.receive::<Request>() {
                Err(StreamError::Io(error)) if timed_out(&error) => break,
                Ok(Some(next)) if size(&next).is_some() => {
                    bytes = bytes.zip(size(&next)).map(|(all, one)| all + one);
                    together.push(next);
                }
                other => {
                    self.next = Some(other);
                    break;
                }
            }
        }
        connection.stream().set_read_timeout(Some(IO_TIMEOUT))?;
        Ok(together)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use itsanas_crypto::{ChunkId, UserId};

    /// What came, one part a read; then nothing, or the end.
    struct Line {
        parts: std::collections::VecDeque<Vec<u8>>,
        ends: bool,
    }

    impl Read for Line {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let Some(mut part) = self.parts.pop_front() else {
                return if self.ends {
                    Ok(0)
                } else {
                    Err(std::io::ErrorKind::WouldBlock.into())
                };
            };
            let rest = part.split_off(part.len().min(out.len()));
            out[..part.len()].copy_from_slice(&part);
            if !rest.is_empty() {
                self.parts.push_front(rest);
            }
            Ok(part.len())
        }
    }

    impl Write for Line {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Socket for Line {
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

    fn chunk(byte: u8, length: usize) -> Request {
        Request::StoreChunk {
            owner: UserId::from_bytes([1; 32]),
            address: ChunkId::from_bytes([byte; 32]),
            sealed: vec![byte; length],
        }
    }

    fn line(requests: &[Request], ends: bool) -> Connection<Line> {
        let frames = requests.iter().map(|it| itsanas_wire::encode(it).unwrap());
        let parts = frames.collect();
        Connection::new(Line { parts, ends })
    }

    /// The groups `requests` are answered in, until the line says nothing more.
    fn groups(connection: &mut Connection<Line>) -> (Vec<Vec<Request>>, bool) {
        let (mut ahead, mut groups) = (Ahead::default(), Vec::new());
        loop {
            match ahead.next(connection) {
                Ok(Some(first)) => {
                    groups.push(ahead.with_those_behind(connection, first).unwrap());
                }
                Ok(None) => return (groups, true),
                Err(_) => return (groups, false),
            }
        }
    }

    /// Every request is answered once and in order, whatever is read ahead: a
    /// question between two chunks, a line that ends right behind one, more
    /// chunks than are written at once, and large ones. Sabotages: drop what
    /// was read past the chunks; have no end to how many.
    #[test]
    fn red_team_what_is_read_past_a_chunk_is_answered_next_and_never_lost() {
        let whose = Request::ChunkSummary {
            owner: UserId::from_bytes([1; 32]),
        };
        let mut sent = vec![chunk(1, 9), chunk(2, 9), whose, chunk(3, 9)];
        sent.extend((10..).take(STORED_AT_ONCE).map(|byte| chunk(byte, 9)));
        for ends in [true, false] {
            let (groups, closed) = groups(&mut line(&sent, ends));
            assert_eq!(groups.concat(), sent);
            assert_eq!(closed, ends, "how the line ended was lost");
            let sizes: Vec<_> = groups.iter().map(Vec::len).collect();
            assert_eq!(sizes, [2, 1, STORED_AT_ONCE, 1]);
        }
        let large = [1, 2, 3].map(|byte| chunk(byte, STORED_AT_ONCE_BYTES / 2));
        let sizes: Vec<_> = groups(&mut line(&large, true))
            .0
            .iter()
            .map(Vec::len)
            .collect();
        assert_eq!(sizes, [2, 1]);
    }

    /// Half of a chunk came: those before it are not held back for the rest.
    #[test]
    fn a_chunk_that_is_slow_to_come_does_not_hold_those_before_it() {
        let mut connection = line(&[chunk(1, 9)], false);
        let mut second = itsanas_wire::encode(&chunk(2, 90)).unwrap();
        let end = second.split_off(40);
        connection = {
            let (mut stream, _) = connection.into_parts();
            stream.parts.push_back(second);
            Connection::new(stream)
        };
        let mut ahead = Ahead::default();
        let first = ahead.next(&mut connection).unwrap().unwrap();
        let together = ahead.with_those_behind(&mut connection, first).unwrap();
        assert_eq!(together, [chunk(1, 9)]);
        let (stream, rest) = connection.into_parts();
        let parts = [rest, end].into();
        let mut connection = Connection::new(Line { parts, ..stream });
        assert_eq!(ahead.next(&mut connection).unwrap(), Some(chunk(2, 90)));
    }
}
