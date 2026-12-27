//! Several coordinators, each answering everybody.
//!
//! A member asks whichever is up. What a request changes for good is a
//! [`Fact`]: the coordinator asked puts it forward, they agree on the block
//! it is in ([`itsanas_ledger::Engine`]), each applies it, and only then is
//! the member answered. Where a machine is and the like goes from one to the
//! others a moment later ([`crate::directory`]'s feed), and a read is answered
//! from what the one asked holds.
//!
//! While too few of them can reach each other, nothing new is agreed on:
//! nobody registers and no machine is enrolled. Everything else goes on.
//!
//! [`Many`] is one coordinator's side of it. It dials each of the others and
//! is dialled by them; either way both say all that the other lacks, so one
//! open direction between two of them is enough.

pub mod fact;
pub(crate) mod keeping;
mod link;
pub mod till;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use itsanas_crypto::{DeviceId, DeviceKeys};
use itsanas_ledger::{Block, Engine, Hash, Judge, Out, Seal, Seat, Trust, fact_id};

use crate::directory::OUT_OF_TURN;
use crate::directory::{Admission, Chain, Directory, Outcome, Pass};
use crate::error::{CoordError, Result};
use crate::service::EscrowLimiter;
use fact::{Did, Fact, Order, What};
pub use link::{Say, join};

/// How long a member waits for the coordinators to agree.
pub const AGREED_WITHIN: Duration = Duration::from_secs(12);

/// How far a block's time may be from this coordinator's own.
const CLOCKS_WITHIN: u64 = 120;

/// Facts waiting for a block, at most, and how long one waits.
const POOL: usize = 4_096;
const POOL_FOR: Duration = Duration::from_secs(120);

/// The longest fact another coordinator may put forward.
const FACT_BYTES: usize = 64 * 1024;

/// How often the cashier looks for machines of leases to say something of.
const LOOKS_EVERY: Duration = Duration::from_secs(3_600);

/// How often it looks whether a rent is to go on, or a copy to be had elsewhere:
/// so long after something new was said, and in any case.
const KEEPS_WITHIN: Duration = Duration::from_secs(60);
const KEEPS_EVERY: Duration = Duration::from_secs(600);

/// What one account changes an hour at one coordinator, of each kind: machines
/// enrolled, where they are, its own entry. Each is a block, and its mark
/// stays for good at all of them.
const ENROLLED_AN_HOUR: u32 = 60;
const HOUR: Duration = Duration::from_secs(3_600);

/// Facts in one block, and their bytes: under what a block may hold, so that
/// one always goes through.
const IN_A_BLOCK: usize = 256;
const BLOCK_BYTES: usize = 512 * 1024;

/// How many numbers an order is given before it is left for later.
const ORDER_TRIES: usize = 8;

/// How often the engine is asked whether it waited long enough.
const TICK: Duration = Duration::from_millis(100);

/// Heard from within this: counted as there.
const THERE_WITHIN: Duration = Duration::from_secs(60);

const NOT_NOW: CoordError =
    CoordError::Rejected("the coordinators cannot agree right now; try again in a moment");

/// It is still put forward for `POOL_FOR`: asking the same again is asking
/// once, anything else would be done twice.
pub const NOT_YET: &str = concat!(
    "the coordinators have not agreed yet, and this may still go through; ",
    "look again in two minutes"
);

/// What one of the others last said of itself.
#[derive(Clone, Copy, Debug)]
struct Heard {
    height: u64,
    at: Instant,
}

/// What was said to one of the others at this height, and when it was last
/// said again from the start.
#[derive(Debug, Default)]
struct Said {
    height: u64,
    things: BTreeSet<Hash>,
}

#[derive(Debug)]
struct State {
    chain: Chain,
    engine: Engine,
    pool: BTreeMap<Hash, (Vec<u8>, Instant)>,
    heard: BTreeMap<DeviceId, Heard>,
    /// By the coordinator, and whether it dialled or was dialled.
    said: BTreeMap<(DeviceId, bool), Said>,
    /// The state each joining coordinator is reading, part by part.
    copies: BTreeMap<DeviceId, (Instant, Vec<u8>)>,
    /// How often each account changes something here ([`Many::counted`]).
    enrolled: EscrowLimiter,
}

/// One coordinator among several.
#[derive(Debug)]
pub struct Many<'a> {
    directory: &'a Directory,
    keys: &'a DeviceKeys,
    state: Mutex<State>,
    news: Condvar,
    began: Instant,
    /// It answers the others no more: their links would keep it from stopping.
    ended: AtomicBool,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The engine's view of the pool and the chain.
struct Bench<'a> {
    directory: &'a Directory,
    chain: &'a Chain,
    pool: &'a BTreeMap<Hash, (Vec<u8>, Instant)>,
    me: DeviceId,
}

impl Bench<'_> {
    fn is_done(&self, id: &Hash) -> bool {
        // Unreadable counts as done: nothing goes forward on a store that fails.
        self.directory
            .outcome(id)
            .map_or(true, |found| found.is_some_and(|it| it.refused.is_none()))
    }
}

impl Judge for Bench<'_> {
    fn propose(&mut self, height: u64, previous: Hash) -> Option<Block> {
        let mut waiting: Vec<_> = self.pool.iter().collect();
        waiting.sort_by_key(|(_, (_, since))| *since);
        let now = now_unix().max(self.chain.at_unix);
        let mut bytes = 0;
        let mut facts = Vec::new();
        for (id, (fact, _)) in waiting {
            let sound = Fact::decode(fact)
                .is_some_and(|fact| fact.genuine(&self.chain.id, &self.chain.seats, now).is_ok());
            if !sound || self.is_done(id) {
                continue;
            }
            bytes += fact.len();
            if facts.len() == IN_A_BLOCK || (bytes > BLOCK_BYTES && !facts.is_empty()) {
                break;
            }
            facts.push(fact.clone());
        }
        (!facts.is_empty())
            .then(|| Block::after(self.chain.id, (height, previous), now, self.me, facts))
    }

    fn accepts(&mut self, block: &Block) -> bool {
        let at = block.header.at_unix;
        let (now, last) = (now_unix(), self.chain.at_unix);
        // Ahead of this clock and not of the last block, or one of them would
        // take the ledger into next month a little at a time.
        at >= last
            && at.saturating_add(CLOCKS_WITHIN) >= now
            && at <= now.saturating_add(CLOCKS_WITHIN).max(last)
            && block.facts.iter().all(|bytes| {
                Fact::decode(bytes)
                    .is_some_and(|fact| fact.genuine(&self.chain.id, &self.chain.seats, at).is_ok())
                    && !self.is_done(&fact_id(bytes))
            })
    }
}

impl<'a> Many<'a> {
    /// This coordinator's side of the chain its directory keeps; `None` when
    /// it keeps none.
    pub fn open(directory: &'a Directory, keys: &'a DeviceKeys) -> Result<Option<Self>> {
        directory.finish_block()?;
        let Some(chain) = directory.chain()? else {
            return Ok(None);
        };
        let mut engine = engine_at(&chain, keys.device_id());
        if let Some(vow) = directory.vow()? {
            engine = engine.resume(vow);
        }
        Ok(Some(Self {
            directory,
            keys,
            state: Mutex::new(State {
                chain,
                engine,
                pool: BTreeMap::new(),
                heard: BTreeMap::new(),
                said: BTreeMap::new(),
                copies: BTreeMap::new(),
                enrolled: EscrowLimiter::with(ENROLLED_AN_HOUR, HOUR, 1 << 16),
            }),
            news: Condvar::new(),
            began: Instant::now(),
            ended: AtomicBool::new(false),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn me(&self) -> DeviceId {
        self.keys.device_id()
    }

    pub(crate) fn is_me(&self, device: DeviceId) -> bool {
        device == self.me()
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Where this coordinator is on the chain.
    #[must_use]
    pub fn chain(&self) -> Chain {
        self.state().chain.clone()
    }

    /// Whether `device` is one of the coordinators, voting or not yet.
    #[must_use]
    pub fn knows(&self, device: DeviceId) -> bool {
        let state = self.state();
        state.chain.seats.holds(device)
            || state.chain.awaited.iter().any(|seat| seat.device == device)
    }

    /// The coordinators heard from lately, this one included, in order.
    #[must_use]
    pub fn there(&self) -> Vec<DeviceId> {
        let state = self.state();
        let me = self.me();
        let is_there = |device: &DeviceId| {
            *device == me
                || state
                    .heard
                    .get(device)
                    .is_some_and(|heard| heard.at.elapsed() < THERE_WITHIN)
        };
        let seats = state.chain.seats.all().iter().map(|seat| seat.device);
        seats.filter(is_there).collect()
    }

    /// Have `fact` agreed on, and answer what came of it.
    pub fn submit(&self, fact: &Fact) -> Result<Did> {
        self.submit_within(fact, AGREED_WITHIN)
    }

    /// [`Self::submit`], waiting no longer than `patience`.
    pub fn submit_within(&self, fact: &Fact, patience: Duration) -> Result<Did> {
        let until = Instant::now() + patience;
        let bytes = fact.encode();
        let id = fact_id(&bytes);
        let mut state = self.state();
        // Asked again because no answer came: it is done, and would be refused
        // as done twice.
        let known = self.directory.outcome(&id)?;
        if known.is_some_and(|known| known.refused.is_none()) {
            return Ok(Did::Nothing);
        }
        // What is refused now, or changes nothing, needs nobody's agreement.
        Self::would(&state.chain, fact)?;
        if let Did::Nothing = self.tried(&state.chain, fact)? {
            return Ok(Did::Nothing);
        }
        if let Some(what) = self.counted(fact)?
            && !state.enrolled.allow(&what, Instant::now())
        {
            return Err(CoordError::Rejected(
                "too many changes by this account; try again in an hour",
            ));
        }
        let since = state.chain.height;
        if state.pool.len() >= POOL && !state.pool.contains_key(&id) {
            return Err(NOT_NOW);
        }
        state.pool.insert(id, (bytes, Instant::now()));
        self.news.notify_all();
        loop {
            match self.directory.outcome(&id)? {
                Some(Outcome { refused: None, .. }) => return Ok(Did::Changed),
                Some(Outcome {
                    height,
                    refused: Some(why),
                    ..
                }) if height > since => return Err(CoordError::Transport(why)),
                _ => {}
            }
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                return Err(CoordError::Rejected(NOT_YET));
            };
            state = self
                .news
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// What `fact` counts as, when nothing else bounds how many there are: the
    /// book counts its own, an account is deleted once, and one that begins is
    /// counted by address ([`crate::server`]).
    fn counted(&self, fact: &Fact) -> Result<Option<String>> {
        Ok(match fact {
            Fact::Claim(signed) if !signed.claim.revoked => {
                Some(format!("machine {}", signed.claim.owner.to_hex()))
            }
            Fact::Register(signed, _) => Some(format!("entry {}", signed.registration.user.id)),
            Fact::Place(signed) => {
                let claim = self.directory.claim_for(signed.place.device)?;
                claim.map(|claim| format!("place {}", claim.claim.owner.to_hex()))
            }
            _ => None,
        })
    }

    /// Whether `fact` is genuine, by this coordinator's clock.
    fn would(chain: &Chain, fact: &Fact) -> Result<()> {
        fact.genuine(&chain.id, &chain.seats, now_unix().max(chain.at_unix))
    }

    /// What `fact` would come to now. Nothing is kept.
    fn tried(&self, chain: &Chain, fact: &Fact) -> Result<Did> {
        let now = now_unix().max(chain.at_unix);
        match fact {
            Fact::Book(entry) => self
                .directory
                .would_book(chain, entry, now)
                .map(|()| Did::Changed),
            Fact::Order(_) => Ok(Did::Changed),
            fact => self.directory.apply_in(chain, fact, (now, Pass::Try)),
        }
    }

    /// Who may register, as the chain says now.
    #[must_use]
    pub fn admission(&self) -> Admission {
        self.state().chain.admission()
    }

    /// Run until `stop`: the clock of the votes, the orders filed while this
    /// was down, and a link to each of the others.
    pub fn run(&self, stop: &AtomicBool, say: &(dyn Fn(String) + Sync)) {
        std::thread::scope(|scope| {
            scope.spawn(|| self.links(stop, say));
            scope.spawn(|| self.orders(stop, say));
            while !stop.load(Ordering::Relaxed) {
                let mut state = self.state();
                if let Err(error) = self.tick(&mut state) {
                    say(format!("the ledger cannot be written: {error}"));
                }
                drop(
                    self.news
                        .wait_timeout(state, TICK)
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
            self.ended.store(true, Ordering::Relaxed);
            self.news.notify_all();
        });
    }

    fn tick(&self, state: &mut State) -> Result<()> {
        state
            .pool
            .retain(|_, (_, since)| since.elapsed() < POOL_FOR);
        if !state.chain.seats.holds(self.me()) {
            return Ok(());
        }
        let now = self.now_ms();
        let out = {
            let State {
                chain,
                engine,
                pool,
                ..
            } = state;
            engine.tick(self.keys, &mut self.bench(chain, pool), now)
        };
        self.follow(state, out)
    }

    fn bench<'b>(
        &'b self,
        chain: &'b Chain,
        pool: &'b BTreeMap<Hash, (Vec<u8>, Instant)>,
    ) -> Bench<'b> {
        Bench {
            directory: self.directory,
            chain,
            pool,
            me: self.me(),
        }
    }

    fn hear(&self, state: &mut State, messages: Vec<itsanas_ledger::Message>) -> Result<()> {
        if !state.chain.seats.holds(self.me()) {
            return Ok(());
        }
        for message in messages {
            let now = self.now_ms();
            let out = {
                let State {
                    chain,
                    engine,
                    pool,
                    ..
                } = state;
                engine.hear(message, self.keys, &mut self.bench(chain, pool), now)
            };
            self.follow(state, out)?;
        }
        Ok(())
    }

    /// What the engine wants done: its word on disk before anybody hears it,
    /// a decided block applied.
    fn follow(&self, state: &mut State, out: Vec<Out>) -> Result<()> {
        if out.iter().any(|out| matches!(out, Out::Send(_))) {
            if let Err(error) = self.directory.keep_vow(&state.engine.vow()) {
                // Not said, then.
                self.back_to_the_vow(state)?;
                return Err(error);
            }
            self.news.notify_all();
        }
        for out in out {
            if let Out::Decided { block, seal } = out
                && let Err(error) = self.seal(state, &block, &seal)
            {
                // An engine that decided hears nothing more: another, that
                // will come to the same.
                self.back_to_the_vow(state)?;
                return Err(error);
            }
        }
        Ok(())
    }

    /// An engine that knows what the disk has, and no more.
    fn back_to_the_vow(&self, state: &mut State) -> Result<()> {
        state.engine = engine_at(&state.chain, self.me());
        if let Some(vow) = self.directory.vow()? {
            state.engine = engine_at(&state.chain, self.me()).resume(vow);
        }
        Ok(())
    }

    fn seal(&self, state: &mut State, block: &Block, seal: &Seal) -> Result<()> {
        state.chain = self.directory.seal(block, seal)?;
        state.engine = engine_at(&state.chain, self.me());
        for id in block.ids() {
            state.pool.remove(&id);
        }
        self.news.notify_all();
        Ok(())
    }

    /// Put forward what the operator filed while this coordinator was down,
    /// let in the coordinators that have caught up, and pay out what is asked.
    fn orders(&self, stop: &AtomicBool, say: &(dyn Fn(String) + Sync)) {
        let mut filed = self.directory.filed_orders().unwrap_or_default();
        let mut paid_at = None;
        // Not before the machines had the time to announce themselves again.
        let mut looked = Instant::now();
        let (mut kept, mut kept_at) = (Instant::now(), None);
        while !stop.load(Ordering::Relaxed) {
            let next = filed.first().cloned().or_else(|| self.promotion());
            if let Some(what) = next {
                let done = self.order(&what);
                // It never will be, here: kept, it would be done the day this
                // one votes, whatever was decided since.
                let votes = self.state().chain.seats.holds(self.keys.device_id());
                let never = !votes && matches!(done, Err(CoordError::Rejected(_)));
                match &done {
                    Err(CoordError::Rejected(_)) if never => say(format!(
                        "not ordered, and forgotten: this coordinator follows and does not vote; ask it of one that does: {what}"
                    )),
                    Err(CoordError::Rejected(_)) => {}
                    Ok(_) => say(format!("done: {what}")),
                    Err(error) => say(format!("not ordered, {error}: {what:?}")),
                }
                // Done, or refused by all of them: anything else is tried again.
                if !filed.is_empty()
                    && (never || matches!(done, Ok(_) | Err(CoordError::Transport(_))))
                {
                    filed.remove(0);
                    if let Err(error) = self.directory.keep_orders(&filed) {
                        say(format!("the orders left cannot be written: {error}"));
                    }
                }
            }
            let height = self.state().chain.height;
            if paid_at != Some(height) {
                match self.as_filed(say).and_then(|()| self.pay_out()) {
                    Ok(_) => paid_at = Some(height),
                    Err(error) => say(format!("not paid out: {error}")),
                }
            }
            if looked.elapsed() >= LOOKS_EVERY {
                looked = Instant::now();
                if let Err(error) = self.say_who_was_there() {
                    say(format!("not said who was there: {error}"));
                }
            }
            let since = kept.elapsed();
            if since >= KEEPS_EVERY || (since >= KEEPS_WITHIN && kept_at != Some(height)) {
                if let Err(error) = self.keep_leases() {
                    say(format!("the leases are not looked after: {error}"));
                }
                // What it said itself is news to nobody.
                (kept, kept_at) = (Instant::now(), Some(self.state().chain.height));
            }
            let state = self.state();
            drop(
                self.news
                    .wait_timeout(state, Duration::from_secs(1))
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }
    }

    /// Order something, as this coordinator.
    pub fn order(&self, what: &What) -> Result<Did> {
        // Another may take its number meanwhile, or have taken it while this
        // coordinator was behind.
        for _ in 0..ORDER_TRIES {
            let (id, serial) = {
                let state = self.state();
                (state.chain.id, state.chain.serial)
            };
            let what = what.clone();
            let order = Order { serial, what }.sign(&id, self.keys);
            match self.submit(&Fact::Order(Box::new(order))) {
                Err(CoordError::Transport(why)) if why.ends_with(OUT_OF_TURN) => {}
                done => return done,
            }
        }
        Err(NOT_NOW)
    }

    /// The coordinators to have from now on, once those awaited are caught up
    /// and there are enough of them for one to be missing.
    fn promotion(&self) -> Option<What> {
        let state = self.state();
        let chain = &state.chain;
        if !chain.seats.holds(self.me()) {
            return None;
        }
        let ready = |seat: &&Seat| {
            state.heard.get(&seat.device).is_some_and(|heard| {
                heard.at.elapsed() < THERE_WITHIN && heard.height + 1 >= chain.height
            })
        };
        let mut list = chain.seats.all().to_vec();
        list.extend(chain.awaited.iter().filter(ready).cloned());
        let enough = match chain.seats.trust() {
            Trust::OneOperator => list.len() % 2 == 1,
            Trust::SeveralOperators => list.len() >= 4,
        };
        (enough && list.len() > chain.seats.all().len()).then_some(What::Seats(list))
    }
}

fn engine_at(chain: &Chain, me: DeviceId) -> Engine {
    Engine::new(
        chain.seats.clone(),
        me,
        chain.id,
        chain.height + 1,
        chain.head,
    )
}
