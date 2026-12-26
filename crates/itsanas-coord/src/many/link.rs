//! What two coordinators say to each other.

use std::collections::BTreeMap;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use itsanas_crypto::{DeviceId, DeviceKeys, message_digest};
use itsanas_ledger::{Block, Hash, Message, Seal, Seat, Trust};
use serde::{Deserialize, Serialize};

use super::fact::Fact;
use super::{Heard, Many, State, engine_at};
use crate::directory::{Chain, Cursor, Directory, Page};
use crate::error::{CoordError, Result};
use crate::protocol::{Request, Response};
use crate::server::CoordClient;

/// How long the one asked waits for something to say before it says nothing.
const HOLD: Duration = Duration::from_millis(1_000);

/// How long one link lasts before it is dialled again: under the whole budget
/// of a coordinator's session.
const LINK_FOR: Duration = Duration::from_secs(90);

/// Between two attempts at a coordinator that does not answer.
const AGAIN: Duration = Duration::from_secs(3);

/// Blocks handed over at once to one that is behind.
const BLOCKS_AT_ONCE: u64 = 32;
const BLOCKS_BYTES: usize = 3 << 20;

/// Facts, and bytes of messages, said at once.
const FACTS_AT_ONCE: usize = 512;
const SAID_BYTES: usize = 2 << 20;

/// One part of a coordinator's state.
pub(crate) const PART: usize = 1 << 20;

/// The most of a state that is read: it is all in memory, twice.
const STATE_BYTES: usize = 1 << 30;

/// How long one that joins may take to read them all.
const COPY_FOR: Duration = Duration::from_secs(600);

/// All that one coordinator tells another, asking or answering.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Say {
    chain: Hash,
    height: u64,
    /// The first of this link: say again what was said on another.
    first: bool,
    messages: Vec<Message>,
    facts: Vec<Vec<u8>>,
    blocks: Vec<(Block, Seal)>,
    /// The other is so far behind that what it lacks is erased.
    too_far: bool,
    /// How far the other's feed is read here, and what changed here after
    /// what the other had read.
    read: Cursor,
    page: Page,
}

impl Say {
    /// One whose bytes are always the same, for the wire's own test.
    #[cfg(test)]
    pub(crate) fn sample() -> Self {
        Self {
            chain: [1; 32],
            height: 300,
            first: true,
            messages: Vec::new(),
            facts: vec![vec![1, 2]],
            blocks: Vec::new(),
            too_far: false,
            read: Cursor::default(),
            page: Page::default(),
        }
    }

    fn has_news(&self) -> bool {
        self.too_far
            || !(self.messages.is_empty()
                && self.facts.is_empty()
                && self.blocks.is_empty()
                && self.page.is_empty())
    }
}

fn mark_of(bytes: &[u8]) -> Hash {
    message_digest("itsanas v1 said", bytes)
}

impl Many<'_> {
    /// What to tell `to`, which last said it was at `height` and had read our
    /// feed up to `read`.
    fn say(
        &self,
        state: &mut State,
        (to, dialled): (DeviceId, bool),
        (height, read): (u64, Cursor),
        first: bool,
    ) -> Result<Say> {
        let mut out = Say {
            chain: state.chain.id,
            height: state.chain.height,
            first,
            messages: Vec::new(),
            facts: Vec::new(),
            blocks: Vec::new(),
            too_far: false,
            read: self.directory.cursor(to)?,
            page: self.directory.feed_after(read, state.chain.seats.trust())?,
        };
        if height < state.chain.height {
            let upto = state.chain.height.min(height + BLOCKS_AT_ONCE);
            let mut bytes = 0;
            for next in height + 1..=upto {
                let Some((block, seal)) = self.directory.block(next)? else {
                    out.too_far = out.blocks.is_empty();
                    break;
                };
                bytes += block.facts.iter().map(Vec::len).sum::<usize>();
                if bytes > BLOCKS_BYTES && !out.blocks.is_empty() {
                    break;
                }
                out.blocks.push((block, seal));
            }
        }
        if height != state.chain.height {
            return Ok(out);
        }
        let State {
            engine, pool, said, ..
        } = state;
        let said = said.entry((to, dialled)).or_default();
        if said.height != engine.height() {
            said.height = engine.height();
            said.things.clear();
        }
        let mut bytes = 0;
        for message in engine.known() {
            let wire = postcard::to_stdvec(&message)?;
            if bytes < SAID_BYTES && said.things.insert(mark_of(&wire)) {
                bytes += wire.len();
                out.messages.push(message);
            }
        }
        for (id, (fact, _)) in pool.iter() {
            if bytes < SAID_BYTES && out.facts.len() < FACTS_AT_ONCE && said.things.insert(*id) {
                bytes += fact.len();
                out.facts.push(fact.clone());
            }
        }
        Ok(out)
    }

    /// Take in what `from` says.
    fn take(&self, state: &mut State, from: DeviceId, dialled: bool, say: Say) -> Result<()> {
        if say.chain != state.chain.id {
            return Err(CoordError::Rejected("a coordinator of another chain"));
        }
        // What is said of one height means nothing at another: once both are
        // at the same one, it is all said again.
        if say.first || say.height != state.chain.height {
            state.said.remove(&(from, dialled));
        }
        state.heard.insert(
            from,
            Heard {
                height: say.height,
                at: Instant::now(),
            },
        );
        for (block, seal) in &say.blocks {
            if block.header.height == state.chain.height + 1 {
                self.seal(state, block, seal)?;
            }
        }
        for fact in say.facts.into_iter().take(FACTS_AT_ONCE) {
            let id = itsanas_ledger::fact_id(&fact);
            // Half of the room is for what members ask of this one.
            let wanted = state.pool.len() < super::POOL / 2
                && fact.len() <= super::FACT_BYTES
                && !state.pool.contains_key(&id)
                && Fact::decode(&fact).is_some_and(|fact| Self::would(&state.chain, &fact).is_ok())
                && self
                    .directory
                    .outcome(&id)?
                    .is_none_or(|found| found.refused.is_some());
            if wanted {
                state.pool.insert(id, (fact, Instant::now()));
                self.news.notify_all();
            }
        }
        self.hear(state, say.messages)?;
        // About somebody the chain has not told us of yet, perhaps: once we
        // are as far, it comes again from where we stopped. The first message
        // of a link brings none: taken for one, all of it would come again.
        if !say.first
            && state.chain.height >= say.height
            && say.page.upto != self.directory.cursor(from)?
        {
            self.directory
                .take_page(from, &say.page, state.chain.seats.trust())?;
        }
        Ok(())
    }

    /// Answer `from`, which dialled us; it waits a little for news.
    pub(crate) fn answer(&self, from: DeviceId, say: Say) -> Result<Say> {
        let (height, read) = (say.height, say.read);
        let mut state = self.state();
        self.take(&mut state, from, true, say)?;
        // One ahead of us has blocks to hand over once it knows we lack them.
        let ahead = height > state.chain.height;
        let until = Instant::now() + if ahead { HOLD / 20 } else { HOLD };
        loop {
            if self.ended.load(Ordering::Relaxed) {
                return Err(CoordError::Transport("it is stopping".to_owned()));
            }
            let out = self.say(&mut state, (from, true), (height, read), false)?;
            let left = until.saturating_duration_since(Instant::now());
            if out.has_news() || left.is_zero() {
                return Ok(out);
            }
            state = self
                .news
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// One part of everything the chain made, and how many there are.
    ///
    /// Each that reads has its own: the parts of two states make none.
    pub(crate) fn part(&self, to: DeviceId, part: u32) -> Result<(Vec<u8>, u32)> {
        let mut state = self.state();
        state
            .copies
            .retain(|_, (since, _)| since.elapsed() < COPY_FOR);
        if part == 0 {
            let copy = (Instant::now(), self.directory.snapshot()?);
            state.copies.insert(to, copy);
        }
        let Some((_, bytes)) = state.copies.get(&to) else {
            return Err(CoordError::Rejected("read it from its first part"));
        };
        let parts = u32::try_from(bytes.len().div_ceil(PART)).unwrap_or(u32::MAX);
        let chunk = bytes
            .chunks(PART)
            .nth(part as usize)
            .unwrap_or(&[])
            .to_vec();
        if part + 1 >= parts {
            state.copies.remove(&to);
        }
        Ok((chunk, parts))
    }

    /// Keep one link to each of the others, as the list of them changes.
    pub(super) fn links(&self, stop: &AtomicBool, say: &(dyn Fn(String) + Sync)) {
        std::thread::scope(|scope| {
            let mut links: BTreeMap<DeviceId, (Seat, std::thread::ScopedJoinHandle<'_, ()>)> =
                BTreeMap::new();
            while !stop.load(Ordering::Relaxed) {
                links.retain(|_, (_, link)| !link.is_finished());
                for seat in self.chain().others(self.me()) {
                    links.entry(seat.device).or_insert_with(|| {
                        let to = seat.clone();
                        (seat, scope.spawn(move || self.link(&to, stop, say)))
                    });
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }

    /// Talk to `to` for as long as it is one of the coordinators.
    fn link(&self, to: &Seat, stop: &AtomicBool, say: &(dyn Fn(String) + Sync)) {
        let mut silent = false;
        while !stop.load(Ordering::Relaxed) && self.chain().others(self.me()).contains(to) {
            match self.talk(to, stop) {
                Ok(()) => silent = false,
                Err(error) => {
                    if !silent {
                        say(format!(
                            "coordinator {} at {}: {error}",
                            to.device.short(),
                            to.address
                        ));
                    }
                    silent = true;
                    let until = Instant::now() + AGAIN;
                    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }
    }

    fn talk(&self, to: &Seat, stop: &AtomicBool) -> Result<()> {
        let mut client = CoordClient::connect(to.address.as_str(), self.keys, Some(to.device))?;
        let until = Instant::now() + LINK_FOR;
        // Nothing is known of where it is until it answers.
        let mut there = (self.chain().height, Cursor::default());
        let mut first = true;
        self.state().said.remove(&(to.device, false));
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            let mut said = {
                let mut state = self.state();
                self.say(&mut state, (to.device, false), there, first)?
            };
            if first {
                // Its cursor is not known yet: the page would be from the start.
                said.page = Page::default();
            }
            first = false;
            let answer = match client.ask(&Request::Seat(Box::new(said)))? {
                Response::Seat(answer) => *answer,
                Response::Refused(why) => return Err(CoordError::Transport(why)),
                _ => return Err(CoordError::Rejected("an answer to another question")),
            };
            there = (answer.height, answer.read);
            if answer.too_far {
                self.start_again(|| fetch(&mut client))?;
                continue;
            }
            let mut state = self.state();
            self.take(&mut state, to.device, false, answer)?;
        }
        Ok(())
    }

    /// Take another's state for ours: what we lack is erased everywhere.
    ///
    /// Under one operator only. A state is one coordinator's word on
    /// everything: between several, a person chooses whose, with `join`, and
    /// nothing of it is even read.
    fn start_again(&self, read: impl FnOnce() -> Result<Vec<u8>>) -> Result<()> {
        if self.chain().seats.trust() == Trust::SeveralOperators {
            return Err(CoordError::Rejected(
                "this coordinator is too far behind: join again from one you trust",
            ));
        }
        let bytes = read()?;
        let mut state = self.state();
        state.chain = self.directory.install(&bytes, self.me())?;
        state.engine = engine_at(&state.chain, self.me());
        state.said.clear();
        self.news.notify_all();
        Ok(())
    }
}

/// Read a coordinator's whole state.
fn fetch(client: &mut CoordClient) -> Result<Vec<u8>> {
    read_parts(STATE_BYTES, |part| {
        match client.ask(&Request::State { part })? {
            Response::State { bytes, parts } => Ok((bytes, parts)),
            Response::Refused(why) => Err(CoordError::Transport(why)),
            _ => Err(CoordError::Rejected("an answer to another question")),
        }
    })
}

/// All the parts `ask` gives, of `most` bytes together: how many there are is
/// said by the one that sends them.
fn read_parts(most: usize, mut ask: impl FnMut(u32) -> Result<(Vec<u8>, u32)>) -> Result<Vec<u8>> {
    let (mut out, parts) = ask(0)?;
    for part in 1..parts {
        let (bytes, still) = ask(part)?;
        if still != parts || bytes.is_empty() || out.len() + bytes.len() > most {
            return Err(CoordError::Rejected(
                "a coordinator's state that does not end where it said",
            ));
        }
        out.extend_from_slice(&bytes);
    }
    Ok(out)
}

/// Join the coordinators `address` is one of, from its state. It must already
/// have been told to await `keys`' device.
pub fn join(
    directory: &Directory,
    keys: &DeviceKeys,
    address: &str,
    device: DeviceId,
) -> Result<Chain> {
    let mut client = CoordClient::connect(address, keys, Some(device))?;
    let state = fetch(&mut client)?;
    directory.install(&state, keys.device_id())
}

#[cfg(test)]
mod tests;
