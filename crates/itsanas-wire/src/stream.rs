//! A framed conversation over any byte stream.
//!
//! Generic over the stream on purpose. A plain `TcpStream` and a TLS session
//! are both `Read + Write`, so the protocol layers above never learn which one
//! they are running on — and adding encryption later becomes a change of type
//! rather than a change of every call site. That is worth more than it sounds:
//! a transport upgrade that touches the message-handling code is a transport
//! upgrade that can quietly change message handling.

use std::io::{Read, Write};

use serde::{Serialize, de::DeserializeOwned};

use crate::wire::{self, FrameReader, WireError};

/// Everything that can go wrong on a framed stream.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    #[error("framing: {0}")]
    Wire(#[from] WireError),

    #[error("i/o: {0}")]
    Io(#[from] std::io::Error),

    #[error("the connection closed part-way through a message")]
    TruncatedClose,

    /// An earlier exchange on this connection failed, so its answer may still
    /// be on the way: the next read could take it for the answer to the next
    /// request. The connection is done; a new one starts in step.
    #[error(
        "an earlier request on this connection went unanswered; it is out of step and used no more"
    )]
    Desynced,
}

/// One end of a framed conversation.
#[derive(Debug)]
pub struct Connection<S> {
    stream: S,
    reader: FrameReader,
    /// An [`Connection::exchange`] failed part-way: a late answer to it may
    /// still arrive, and must never be read as the answer to the next one.
    desynced: bool,
    /// A request could not be sent whole: none is any more. The answers to
    /// those sent before it may have come, and are read ([`Connection::answer`]).
    unsent: bool,
    /// Requests sent with [`Connection::ask`] whose answers are still to come.
    owed: usize,
    /// Bytes written and read, and how many when the last answer came.
    moved: u64,
    carried: u64,
}

impl<S: Read + Write> Connection<S> {
    #[must_use]
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            reader: FrameReader::new(),
            desynced: false,
            unsent: false,
            owed: 0,
            moved: 0,
            carried: 0,
        }
    }

    /// Send one message.
    pub fn send<T: Serialize>(&mut self, message: &T) -> Result<(), StreamError> {
        let frame = wire::encode(message)?;
        self.stream.write_all(&frame)?;
        self.stream.flush()?;
        self.moved += frame.len() as u64;
        Ok(())
    }

    /// Read until one whole message has arrived.
    ///
    /// `Ok(None)` means the peer closed cleanly *between* messages. A close
    /// part-way through one is an error, because silently discarding a partial
    /// frame would let a peer truncate a response and have it treated as
    /// complete.
    pub fn receive<T: DeserializeOwned>(&mut self) -> Result<Option<T>, StreamError> {
        loop {
            if let Some(message) = self.reader.next_message()? {
                return Ok(Some(message));
            }

            let mut buffer = [0u8; 16 * 1024];
            match self.stream.read(&mut buffer)? {
                0 => {
                    return if self.reader.buffered() == 0 {
                        Ok(None)
                    } else {
                        Err(StreamError::TruncatedClose)
                    };
                }
                read => {
                    self.moved += read as u64;
                    self.reader.push(&buffer[..read]);
                }
            }
        }
    }

    /// Bytes this side knows went through, both ways: up to the last answer.
    #[must_use]
    pub const fn carried(&self) -> u64 {
        self.carried
    }

    /// Whether an exchange failed part-way: nothing more goes through.
    #[must_use]
    pub const fn is_broken(&self) -> bool {
        self.desynced || self.unsent
    }

    /// The stream underneath, to set its timeouts.
    #[must_use]
    pub const fn stream(&self) -> &S {
        &self.stream
    }

    /// The stream back, with any bytes already read past the last message:
    /// once a relay splices it, what follows is no longer frames, and a read
    /// ahead must be handed on, not lost.
    pub fn into_parts(mut self) -> (S, Vec<u8>) {
        let rest = self.reader.take_buffered();
        (self.stream, rest)
    }

    /// Send a request and wait for its answer.
    ///
    /// Once one exchange fails -- a write error, a read timeout, a frame that
    /// does not decode -- every later one fails with
    /// [`StreamError::Desynced`] without touching the stream. A timed-out
    /// request's answer arriving late was read as the answer to the next
    /// request, and every request after it was answered with the one before.
    /// [`Connection::receive`] is left alone: a listener polls with read
    /// timeouts on purpose, between requests, where nothing is owed.
    pub fn exchange<Q: Serialize, A: DeserializeOwned>(
        &mut self,
        request: &Q,
    ) -> Result<A, StreamError> {
        // An answer still owed would be read as this one's.
        if self.owed != 0 {
            return Err(StreamError::Desynced);
        }
        self.ask(request)?;
        self.answer()
    }

    /// Send a request and do not wait: its answer is read by
    /// [`Connection::answer`], the oldest first, as the other side answers in
    /// the order it is asked. A round trip is then spent once, not once per
    /// request.
    ///
    /// The caller keeps few enough unanswered that what comes back fits in the
    /// socket's buffers: two sides both writing, and neither reading, stall.
    ///
    /// # Errors
    ///
    /// As [`Connection::exchange`], with the same end to the connection.
    pub fn ask<Q: Serialize>(&mut self, request: &Q) -> Result<(), StreamError> {
        if self.is_broken() {
            return Err(StreamError::Desynced);
        }
        let sent = self.send(request);
        self.unsent = sent.is_err();
        sent?;
        self.owed += 1;
        Ok(())
    }

    /// The answer to the oldest request [`Connection::ask`] sent. After one
    /// that could not be sent, those to the earlier ones are still read: on a
    /// poor line they are often here already.
    ///
    /// # Errors
    ///
    /// As [`Connection::exchange`]; [`StreamError::Desynced`] when none is owed.
    pub fn answer<A: DeserializeOwned>(&mut self) -> Result<A, StreamError> {
        if self.desynced || self.owed == 0 {
            return Err(StreamError::Desynced);
        }
        let answer = self
            .receive()
            .and_then(|answer| answer.ok_or(StreamError::TruncatedClose));
        self.desynced = answer.is_err();
        if answer.is_ok() {
            self.carried = self.moved;
        }
        self.owed -= 1;
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
    struct Message {
        number: u64,
        text: String,
    }

    /// An in-memory duplex: what is written can be read back.
    #[derive(Default)]
    struct Loopback {
        buffer: Vec<u8>,
        at: usize,
    }

    impl Read for Loopback {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let available = self.buffer.len() - self.at;
            let take = available.min(out.len());
            out[..take].copy_from_slice(&self.buffer[self.at..self.at + take]);
            self.at += take;
            Ok(take)
        }
    }

    impl Write for Loopback {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.buffer.extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn message(number: u64) -> Message {
        Message {
            number,
            text: format!("message {number}"),
        }
    }

    #[test]
    fn a_message_round_trips() {
        let mut connection = Connection::new(Loopback::default());
        connection.send(&message(1)).unwrap();
        assert_eq!(connection.receive::<Message>().unwrap(), Some(message(1)));
    }

    #[test]
    fn several_messages_come_back_in_order() {
        let mut connection = Connection::new(Loopback::default());
        for number in 0..5 {
            connection.send(&message(number)).unwrap();
        }
        for number in 0..5 {
            assert_eq!(
                connection.receive::<Message>().unwrap(),
                Some(message(number))
            );
        }
    }

    #[test]
    fn a_clean_close_between_messages_is_not_an_error() {
        // How a peer says goodbye. Treating it as a fault would fill logs with
        // errors for the most ordinary thing a connection does.
        let mut connection = Connection::new(Loopback::default());
        assert_eq!(connection.receive::<Message>().unwrap(), None);
    }

    #[test]
    fn a_close_part_way_through_a_message_is_an_error() {
        // Silently discarding a partial frame would let a peer truncate a
        // response and have it treated as complete.
        let frame = wire::encode(&message(1)).unwrap();

        let mut connection = Connection::new(Loopback {
            buffer: frame[..frame.len() - 1].to_vec(),
            at: 0,
        });

        assert!(matches!(
            connection.receive::<Message>(),
            Err(StreamError::TruncatedClose)
        ));
    }

    /// A stream that times out once, then has `then` to read.
    struct LateAnswers {
        timed_out: bool,
        then: Vec<u8>,
        at: usize,
    }

    impl Read for LateAnswers {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if !self.timed_out {
                self.timed_out = true;
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            let take = (self.then.len() - self.at).min(out.len());
            out[..take].copy_from_slice(&self.then[self.at..self.at + take]);
            self.at += take;
            Ok(take)
        }
    }

    impl Write for LateAnswers {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Sabotage: let `exchange` go while an answer is owed, and the second
    /// question reads the answer to the first.
    #[test]
    fn red_team_a_question_is_never_answered_by_what_an_earlier_one_is_owed() {
        let mut connection = Connection::new(Loopback::default());
        // The loopback answers each question with itself.
        connection.ask(&message(1)).unwrap();
        connection.ask(&message(2)).unwrap();
        assert_eq!(connection.answer::<Message>().unwrap(), message(1));
        assert!(matches!(
            connection.exchange::<_, Message>(&message(3)),
            Err(StreamError::Desynced)
        ));
        assert_eq!(connection.answer::<Message>().unwrap(), message(2));
        assert_eq!(
            connection.exchange::<_, Message>(&message(4)).unwrap(),
            message(4)
        );
        assert!(
            matches!(connection.answer::<Message>(), Err(StreamError::Desynced)),
            "an answer nobody owes was waited for"
        );
    }

    /// The field logs: a claim timed out, then places, challenge and heads
    /// each got the answer to the request before it. Sabotage: never set
    /// `desynced`, and the second exchange reads the first one's answer.
    #[test]
    fn red_team_an_answer_late_after_a_timeout_is_never_taken_for_the_next_one() {
        let mut then = wire::encode(&message(1)).unwrap();
        then.extend(wire::encode(&message(2)).unwrap());
        let mut connection = Connection::new(LateAnswers {
            timed_out: false,
            then,
            at: 0,
        });

        assert!(matches!(
            connection.exchange::<_, Message>(&message(10)),
            Err(StreamError::Io(_))
        ));
        let second = connection.exchange::<_, Message>(&message(20));
        assert!(
            matches!(second, Err(StreamError::Desynced)),
            "the answer to a timed-out request was taken for the next one's: {second:?}"
        );

        // Polling is not an exchange: a listener's read timeout between
        // requests owes nothing, and reading on is still allowed.
        assert_eq!(connection.receive::<Message>().unwrap(), Some(message(1)));
    }

    /// Three answers here to be read, and a side that takes two requests.
    struct GoneAfterTwo(Loopback, usize);

    impl Read for GoneAfterTwo {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(out)
        }
    }

    impl Write for GoneAfterTwo {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            if self.1 == 2 {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            self.1 += 1;
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A poor line: what was asked for has come, and the line breaks on the
    /// next request. What came is read, and nothing past what was asked.
    #[test]
    fn red_team_answers_that_came_are_read_after_a_request_that_could_not_go() {
        let mut came = Loopback::default();
        for number in 1..=3 {
            came.write_all(&wire::encode(&message(number)).unwrap())
                .unwrap();
        }
        let mut connection = Connection::new(GoneAfterTwo(came, 0));
        connection.ask(&message(1)).unwrap();
        connection.ask(&message(2)).unwrap();
        assert!(matches!(
            connection.ask(&message(3)),
            Err(StreamError::Io(_))
        ));
        assert!(connection.is_broken());
        assert_eq!(connection.answer::<Message>().unwrap(), message(1));
        assert!(matches!(
            connection.ask(&message(4)),
            Err(StreamError::Desynced)
        ));
        assert_eq!(connection.answer::<Message>().unwrap(), message(2));
        assert!(matches!(
            connection.answer::<Message>(),
            Err(StreamError::Desynced)
        ));
    }

    #[test]
    fn an_oversized_frame_is_refused_rather_than_buffered_towards() {
        let mut header = vec![crate::WIRE_VERSION];
        header.extend_from_slice(&u32::MAX.to_le_bytes());

        let mut connection = Connection::new(Loopback {
            buffer: header,
            at: 0,
        });

        assert!(matches!(
            connection.receive::<Message>(),
            Err(StreamError::Wire(_))
        ));
    }
}
