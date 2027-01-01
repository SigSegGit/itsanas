//! Taking from another account what it has in the folders shared with it: the
//! rule ([`itsanas_store::sharing::rule`]) applied to each path, the files
//! read piece by piece and written in this account as its own.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use itsanas_crypto::UserId;
use itsanas_net::protocol::shared::{SharedRow, SharedSaid, SharedState};
use itsanas_net::service::shared::Asks;
use itsanas_net::{HOST_STORAGE_FAILING, NetError, Request, Response};
use itsanas_store::sharing::rule::{Verdict, Word, verdict};
use itsanas_store::sharing::{
    self, Folder, Folders, SHARED_WITH_ME, Share, ShareId, Shares, Shown, Side,
};
use itsanas_store::{Known, Presence, StoreError, conflict, deletion, path, trash};

use super::notes::{self, Notes, Offer, State};
use super::parts::{self, Parts, Pieces};
use super::{Busy, NOT_HERE, TURN_BYTES, live, turn_ends};
use crate::node::Node;
use crate::{NodeError, Result};

/// Most files taken, worked out at one session. The deletes are all counted:
/// how many there are decides whether they wait, and there are no more of them
/// than files here.
const MOST: usize = 10_000;

/// Most pieces asked for before the first comes: a few megabytes.
const MOST_AT_ONCE: usize = 16;

/// Deletes that wait for a yes: more than this many, and over half the folder.
const DELETES_ASKED: u64 = 20;

/// What is left free on the disk beside a file on its way.
const DISK_MARGIN: u64 = 64 << 20;

/// How long an account whose name was not the one it gave, or could not be
/// looked up, is not looked up again.
const UNNAMED_FOR: Duration = Duration::from_secs(10 * 60);

/// Most accounts remembered so; past it, nobody new is looked up for a while.
const MOST_UNNAMED: usize = 256;

/// What bounds one session.
pub struct Limits<'a> {
    pub until: Instant,
    /// Bytes of files.
    pub bytes: u64,
    /// How many files.
    pub files: usize,
    /// Whose name that is, as the coordinator says: the name an account gives
    /// itself is not taken.
    pub named: &'a dyn Fn(&str) -> Option<UserId>,
}

impl std::fmt::Debug for Limits<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Limits")
            .field("until", &self.until)
            .field("bytes", &self.bytes)
            .field("files", &self.files)
            .finish_non_exhaustive()
    }
}

impl<'a> Limits<'a> {
    /// Those of a session that begins now.
    pub fn now(named: &'a dyn Fn(&str) -> Option<UserId>) -> Self {
        Self {
            until: turn_ends(),
            bytes: TURN_BYTES,
            files: MOST,
            named,
        }
    }
}

/// What one session brought.
#[derive(Debug, Default)]
pub struct Report {
    /// Files written here.
    pub files: u64,
    pub bytes: u64,
    /// Files put in this account's trash.
    pub deleted: u64,
    /// Whether the session was cut, by its bounds or by the other side.
    pub more: bool,
    /// What a person is told, a line each.
    pub said: Vec<String>,
}

impl Report {
    /// Whether the account changed.
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.files > 0 || self.deleted > 0
    }

    /// Whether a round soon would bring more, or send what this one brought:
    /// not while nothing comes, or the machine would be dialled without end.
    #[must_use]
    pub const fn goes_on(&self) -> bool {
        self.changed() || (self.more && self.bytes > 0)
    }
}

/// Why a share is left where it is for this session.
enum Stop {
    /// The time or the bytes are spent, or the peer has no more to give now.
    Later,
    Failed(NodeError),
}

impl<E: Into<NodeError>> From<E> for Stop {
    fn from(error: E) -> Self {
        match error.into() {
            NodeError::Net(NetError::Refused(_)) => Self::Later,
            error => Self::Failed(error),
        }
    }
}

type Step<T> = std::result::Result<T, Stop>;

/// One file to take.
struct Take {
    under: String,
    here: String,
    theirs: Shown,
    /// Where the file here is kept first, when both edited it.
    beside: Option<String>,
    /// Whether it is here now.
    done: bool,
}

/// What came of asking for one file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Came {
    Written,
    /// The file here changed meanwhile: another session looks again.
    Changed,
    /// The machine that answers cannot give it.
    Absent,
}

/// What one listing leaves to do.
#[derive(Default)]
struct Todo {
    takes: Vec<Take>,
    deletes: Vec<String>,
    /// Paths this account cannot hold.
    unheld: u64,
    /// How many files the other side has.
    live: u64,
    /// Whether there was more than one session does.
    cut: bool,
    /// Whether the end of the list was not reached: the deletes may be more.
    unread: bool,
    /// The first past what one session takes.
    past: Option<Left>,
    /// Whether the machine that answers has heard of the file left before.
    heard: bool,
}

/// A file left for later: its path in the folder, and its content.
type Left = (String, [u8; 32]);

/// A share being taken from, and what the session has left.
struct Taking<'a> {
    node: &'a Node,
    share: &'a Share,
    folders: &'a Folders,
    mine: &'a Folder,
    ask: &'a mut dyn Asks,
    limits: &'a Limits<'a>,
    report: &'a mut Report,
}

impl Node {
    /// Take from a machine of `account`, asked by `ask`, what it changed in
    /// the folders shared with it. Never fails: what could not be done is said
    /// and done at another session.
    pub fn take_shared(&self, account: UserId, ask: &mut dyn Asks, limits: &Limits<'_>) -> Report {
        let mut report = Report::default();
        // Another session takes: what is here now is not known to this one.
        let Some(_busy) = Busy::take(&self.home) else {
            return report;
        };
        if let Err(Stop::Failed(error)) = self.take_each(account, ask, limits, &mut report) {
            report
                .said
                .push(format!("shared folders: not finished ({error})"));
        }
        if report.changed()
            && let Err(error) = self.store.flush_segment()
        {
            report.said.push(format!("shared folders: {error}"));
        }
        report
    }

    /// Note that a machine of `account` is too old to share a folder with.
    pub fn note_older(&self, account: UserId, now: u64) -> Result<()> {
        let Some(_busy) = Busy::take(&self.home) else {
            return Ok(());
        };
        let shares = Shares::read(&self.store, &self.vault)?;
        let mut notes = Notes::load(&self.home);
        for share in shares.standing().filter(|share| share.account == account) {
            notes.states.entry(share.id).or_default().older = now;
        }
        notes.save(&self.home)
    }

    fn take_each(
        &self,
        account: UserId,
        ask: &mut dyn Asks,
        limits: &Limits<'_>,
        report: &mut Report,
    ) -> Step<()> {
        let Response::SharedOffers(said) = ask.ask(&Request::SharedOffers)? else {
            return Err(Stop::Later);
        };
        let now = itsanas_store::now_unix();
        // Its start says that files deleted since are there, agreements
        // that ended among them.
        if !self.store.still_reading(&self.vault, now)?.is_empty() {
            return Ok(());
        }
        let mut notes = Notes::load(&self.home);
        self.hear(account, &said, &mut notes, limits, report)?;
        let shares = Shares::read(&self.store, &self.vault)?;
        parts::forget_all_but(&self.home, |id| {
            shares.get(id).is_some_and(|share| share.stands)
        });
        notes
            .states
            .retain(|id, _| shares.get(*id).is_some_and(|share| share.stands));
        let ours = |share: &&Share| share.account == account;
        if shares.standing().any(|share| ours(&share)) {
            let folders = sharing::folders(&self.store, &self.vault, &shares.places())?;
            if folders.settle(&self.store, &self.vault)? {
                self.store.flush_segment()?;
            }
        }
        for share in shares.standing().filter(ours) {
            let both = said.iter().any(|one| {
                one.share == *share.id.as_bytes()
                    && match share.side {
                        Side::Takes => one.state == SharedState::Given,
                        Side::Gives => one.state == SharedState::Accepted,
                    }
            });
            if !both {
                continue;
            }
            let state = notes.states.entry(share.id).or_default();
            (state.met, state.older) = (now, 0);
            if share.takes() {
                let folders = sharing::folders(&self.store, &self.vault, &shares.places())?;
                let Some(mine) = folders.of(share.id) else {
                    continue;
                };
                let taking = Taking {
                    node: self,
                    share,
                    folders: &folders,
                    mine,
                    ask: &mut *ask,
                    limits,
                    report: &mut *report,
                };
                match taking.all(state) {
                    Ok(()) => {}
                    Err(Stop::Later) => report.more = true,
                    Err(failed) => {
                        notes.save(&self.home)?;
                        return Err(failed);
                    }
                }
            } else {
                state.whole = true;
            }
        }
        notes.save(&self.home)?;
        Ok(())
    }

    /// Hear what a machine of `account` says of the shares with it: new ones
    /// are noted for a person to answer, one that ended there ends here.
    fn hear(
        &self,
        account: UserId,
        said: &[SharedSaid],
        notes: &mut Notes,
        limits: &Limits<'_>,
        report: &mut Report,
    ) -> Result<()> {
        let shares = Shares::read(&self.store, &self.vault)?;
        let mut named = None;
        let mut withdrawn = Vec::new();
        for one in said {
            let id = ShareId::from_bytes(one.share);
            let Some(mine) = shares.get(id) else {
                if one.state == SharedState::Ended {
                    withdrawn.push(id);
                }
                self.hear_offer(account, one, &mut named, notes, limits, report);
                continue;
            };
            notes.offers.retain(|offer| offer.share != id);
            if mine.account != account || !mine.stands {
                continue;
            }
            if one.state == SharedState::Ended {
                let ended = Share {
                    stands: false,
                    ..mine.clone()
                };
                sharing::agree(&self.store, &self.vault, &ended)?;
                let met = notes.states.get(&id).is_some_and(|state| state.met > 0);
                report.said.push(if met || mine.side == Side::Takes {
                    format!(
                        "{} stopped sharing {:?}: both of you keep the files you have, and they no longer move",
                        mine.name, mine.folder
                    )
                } else {
                    format!("{} did not take the folder {:?}", mine.name, mine.folder)
                });
            } else if mine.side == Side::Takes && mine.may_edit && !one.may_edit {
                // Less only: to let the giver read what is written here is
                // for the person who accepted, asked again under a new id.
                let changed = Share {
                    may_edit: false,
                    ..mine.clone()
                };
                sharing::agree(&self.store, &self.vault, &changed)?;
            }
        }
        // The machine that told the others of it may never be back.
        if !withdrawn.is_empty() {
            for told in sharing::offered(&self.store, &self.vault)? {
                let offer = told.share;
                if offer.account == account && withdrawn.contains(&offer.id) {
                    sharing::tell_offered(&self.store, &self.vault, offer.id, None)?;
                }
            }
        }
        Ok(())
    }

    /// Hear of a share this account has no side of: note it, if new, under the
    /// name the coordinator knows `account` by.
    fn hear_offer(
        &self,
        account: UserId,
        one: &SharedSaid,
        named: &mut Option<(String, bool)>,
        notes: &mut Notes,
        limits: &Limits<'_>,
        report: &mut Report,
    ) {
        let id = ShareId::from_bytes(one.share);
        let known = notes.offers.iter().any(|offer| offer.share == id);
        if one.state != SharedState::Given {
            notes
                .offers
                .retain(|offer| offer.share != id || offer.account != account);
        } else if nameable(one) && (known || self.is_named(account, &one.name, named, limits)) {
            let offer = Offer {
                share: id,
                account,
                name: one.name.clone(),
                folder: one.folder.clone(),
                may_edit: one.may_edit,
            };
            if notes.offered(offer) && !known {
                report.said.push(format!(
                    "{} shares the folder {:?} with you: accept or refuse it in Settings, or `itsanas share accept {id}`",
                    one.name, one.folder
                ));
            }
        }
    }

    /// Whether `name` is the one of `account`, asked of the coordinator once a
    /// session at most: an account has one name. After a no, not for a while.
    fn is_named(
        &self,
        account: UserId,
        name: &str,
        asked: &mut Option<(String, bool)>,
        limits: &Limits<'_>,
    ) -> bool {
        if let Some((first, yes)) = asked {
            return *yes && first == name;
        }
        let lately = live(&self.home, |live| {
            live.unnamed.retain(|_, at| at.elapsed() < UNNAMED_FOR);
            live.unnamed.contains_key(&account) || live.unnamed.len() >= MOST_UNNAMED
        });
        if lately || Instant::now() >= limits.until {
            return false;
        }
        let yes = (limits.named)(name) == Some(account);
        if !yes {
            live(&self.home, |live| {
                live.unnamed.insert(account, Instant::now())
            });
        }
        *asked = Some((name.to_owned(), yes));
        yes
    }
}

/// Whether a folder of that name from an account of that name has a place
/// here ([`place_for`]).
fn nameable(said: &SharedSaid) -> bool {
    !said.name.contains('/')
        && !said.folder.contains('/')
        && !path::is_disguised(&said.folder)
        && path::validate(&place_for(&said.name, &said.folder)).is_ok()
}

/// Where a folder another account shares goes in this one.
#[must_use]
pub fn place_for(name: &str, folder: &str) -> String {
    format!("{SHARED_WITH_ME}/{name}/{folder}")
}

impl Taking<'_> {
    fn all(mut self, state: &mut State) -> Step<()> {
        state.whole = false;
        let mut todo = self.compare(state.left.as_ref())?;
        state.unheld = todo.unheld;
        state.no_room = None;
        state.deletes = 0;
        state.absent = 0;
        let mut put_back = Vec::new();
        // Before the deletes: a file renamed there is one deleted and one
        // new, whose content is here under the old name.
        let taken = self.files(&mut todo.takes, &mut put_back, state);
        let undone = todo.takes.iter().find(|take| !take.done);
        let undone = undone.map(|take| (take.under.clone(), take.theirs.content_hash));
        let undone = undone.or_else(|| todo.past.take());
        // A machine that never heard of the file left before says nothing of it.
        if undone.is_some() || todo.heard {
            state.left = undone;
        }
        if !put_back.is_empty() {
            let store = &self.node.store;
            deletion::take_out(store, &self.node.vault, &put_back)?;
            trash::take_out_many(store.root(), put_back.iter().map(String::as_str))
                .map_err(|error| StoreError::Corrupt(error.to_string()))?;
        }
        taken?;
        // A file renamed there would be gone from here, its new name left out.
        if state.no_room.is_some() {
            return Ok(());
        }
        // Judged by how many they are, so not before all are known.
        if !todo.unread {
            self.deletes(&todo, state)?;
        }
        if todo.cut {
            return Err(Stop::Later);
        }
        state.whole = state.left.is_none() && state.deletes == 0;
        Ok(())
    }

    /// Read what the other side has where it differs from here, and around
    /// the file `left` before, whatever it holds there.
    fn compare(&mut self, left: Option<&Left>) -> Step<Todo> {
        let here = |(path, content): &Left| {
            let row = self.mine.rows.get(path);
            row.is_some_and(|row| knows(content, &row.word()))
        };
        let left = left.filter(|left| !here(left));
        let mut todo = Todo {
            heard: left.is_none(),
            ..Todo::default()
        };
        let mut groups = self.mine.groups.clone();
        if let Some(group) = left.and_then(|(path, _)| groups.get_mut(sharing::group_of(path))) {
            // No group reads so but by chance: all of it is listed.
            *group = group.map(|byte| !byte);
        }
        let mut after: Option<String> = None;
        // The other half is for the files.
        let now = Instant::now();
        let until = now + self.limits.until.saturating_duration_since(now) / 2;
        loop {
            let request = Request::SharedList {
                share: *self.share.id.as_bytes(),
                groups: groups.clone(),
                after: after.clone(),
            };
            let Response::SharedList { rows, more, live } = self.ask.ask(&request)? else {
                return Err(Stop::Later);
            };
            todo.live = live;
            for row in &rows {
                // In order, or a list could go round for ever.
                if !row.is_acceptable() || after.as_ref().is_some_and(|last| *last >= row.path) {
                    return Err(Stop::Later);
                }
                after = Some(row.path.clone());
                let left = left.filter(|(path, _)| *path == row.path);
                todo.heard |= left.is_some_and(|(_, content)| {
                    let word = word_of(row);
                    word.now.is_none() || knows(content, &word)
                });
                self.weigh(row, &mut todo);
            }
            if !more || rows.is_empty() {
                return Ok(todo);
            }
            if Instant::now() >= until {
                (todo.cut, todo.unread) = (true, true);
                return Ok(todo);
            }
        }
    }

    fn weigh(&self, row: &SharedRow, todo: &mut Todo) {
        let here = self.share.path_here(&row.path);
        let Some(here) = here.filter(|_| row.now.is_none() || !path::is_disguised(&row.path))
        else {
            todo.unheld += u64::from(row.now.is_some());
            return;
        };
        // What an honest machine never says: a name that ends a version of
        // this account's own.
        if conflict::is_sibling(&row.path) {
            return;
        }
        let mine = self.mine.rows.get(&row.path);
        let theirs = word_of(row);
        let yields = self.share.side == Side::Takes && !self.share.may_edit;
        let beside = match verdict(mine.map(sharing::Row::word), Some(theirs), yields) {
            Verdict::Nothing => return,
            Verdict::Take => None,
            Verdict::TakeBeside => match mine.and_then(|row| row.now.as_ref()) {
                Some(shown) => {
                    let name = conflict::beside(&row.path, &shown.content_hash);
                    let Some(beside) = self.share.path_here(&name) else {
                        todo.unheld += 1;
                        return;
                    };
                    Some(beside)
                }
                None => None,
            },
        };
        match &row.now {
            None => todo.deletes.push(row.path.clone()),
            Some(file) if todo.takes.len() >= self.limits.files => {
                todo.cut = true;
                (todo.past).get_or_insert_with(|| (row.path.clone(), file.content_hash));
            }
            Some(file) => todo.takes.push(Take {
                under: row.path.clone(),
                here,
                beside,
                done: false,
                theirs: Shown {
                    size: file.size,
                    chunks: file.chunks,
                    modified_unix: file.modified_unix,
                    content_hash: file.content_hash,
                    version: file.version.clone(),
                    author: file.author,
                },
            }),
        }
    }

    /// Take the files; the paths whose place in the trash ends go to
    /// `put_back`, whatever stopped the rest.
    fn files(
        &mut self,
        takes: &mut [Take],
        put_back: &mut Vec<String>,
        state: &mut State,
    ) -> Step<()> {
        let store = &self.node.store;
        // What is here already under another name: a file renamed there.
        let mut held: BTreeMap<[u8; 32], (&str, u32)> = BTreeMap::new();
        for (under, row) in &self.mine.rows {
            if let Some(shown) = &row.now {
                held.insert(shown.content_hash, (under, shown.chunks));
            }
        }
        let home = &self.node.home;
        parts::tidy(home, self.share.id, |content| held.contains_key(content));
        for take in takes {
            if Instant::now() >= self.limits.until || self.report.bytes >= self.limits.bytes {
                return Err(Stop::Later);
            }
            // In the trash, one from before the share included.
            let shown = self.mine.rows.get(&take.under);
            let trashed = shown.is_none_or(|row| row.now.is_none());
            if trashed
                && self
                    .folders
                    .holds(store, &take.here, &take.theirs.content_hash)?
            {
                put_back.push(take.here.clone());
                self.report.files += 1;
                take.done = true;
                continue;
            }
            let from_here = held
                .get(&take.theirs.content_hash)
                .and_then(|(under, chunks)| Some((self.share.path_here(under)?, *chunks)));
            let from_here = from_here.as_ref().map(|(path, of)| (path.as_str(), *of));
            let came = match self.file(take, from_here) {
                Err(Stop::Failed(NodeError::Store(
                    StoreError::OverBudget { .. } | StoreError::DiskFull { .. },
                ))) => {
                    state.no_room = Some((take.under.clone(), take.theirs.size));
                    return Ok(());
                }
                Err(Stop::Failed(NodeError::Store(StoreError::Corrupt(why)))) => {
                    self.report.said.push(why);
                    let theirs = &take.theirs;
                    parts::forget(home, self.share.id, &theirs.content_hash, theirs.chunks);
                    continue;
                }
                came => came?,
            };
            match came {
                Came::Written => {
                    take.done = true;
                    self.report.files += 1;
                    put_back.extend(trashed.then(|| take.here.clone()));
                }
                Came::Changed => self.report.more = true,
                Came::Absent => state.absent += 1,
            }
        }
        Ok(())
    }

    /// Bring one file, unless it is left for another session.
    fn file(&mut self, take: &Take, from_here: Option<(&str, u32)>) -> Step<Came> {
        let (store, theirs) = (&self.node.store, &take.theirs);
        self.room_for(take)?;
        if theirs.size == 0 {
            return self.write(take, std::io::empty());
        }
        if let Some((path, chunks)) = from_here
            && store.read_piece(path, &theirs.content_hash, 0)?.is_some()
        {
            let reader = Pieces::new(chunks, |at| {
                let piece = store.read_piece(path, &theirs.content_hash, at);
                let piece = piece.map_err(std::io::Error::other)?;
                piece.ok_or_else(|| std::io::ErrorKind::UnexpectedEof.into())
            });
            return self.write(take, reader);
        }
        let (home, content) = (&self.node.home, &theirs.content_hash);
        let mut parts = Parts::open(store, home, self.share.id, content, theirs.chunks)?;
        if !self.pieces(take, &mut parts)? {
            return Ok(Came::Absent);
        }
        if parts.bytes != theirs.size {
            return Err(corrupt(&take.under));
        }
        let came = self.write(take, parts.reader())?;
        if came == Came::Written {
            parts::forget(home, self.share.id, content, theirs.chunks);
        }
        Ok(came)
    }

    /// Ask for the pieces of `take` that are not in `parts` yet, several at
    /// once: more while they come fast, fewer on a slow line, where the time
    /// of a session passes in one asking. False when the machine that answers
    /// has not that content, or cannot read it: the files after it may come.
    fn pieces(&mut self, take: &Take, parts: &mut Parts<'_>) -> Step<bool> {
        let mut at_once = 2;
        while !parts.whole() {
            if Instant::now() >= self.limits.until || self.report.bytes >= self.limits.bytes {
                return Err(Stop::Later);
            }
            let asked: Vec<Request> = (parts.next..parts.of)
                .take(at_once)
                .map(|chunk| Request::SharedRead {
                    share: *self.share.id.as_bytes(),
                    path: take.under.clone(),
                    content_hash: take.theirs.content_hash,
                    chunk,
                })
                .collect();
            let began = Instant::now();
            // The first that is not a piece ends it; what came before stays.
            let mut ended: Option<Stop> = None;
            let mut here = true;
            let (before, size) = (parts.bytes, take.theirs.size);
            let cut = self.ask.ask_each(&asked, &mut |answer| {
                if ended.is_some() || !here {
                    return;
                }
                match answer {
                    Ok(Response::SharedPiece { bytes }) => {
                        let fits = parts.bytes + bytes.len() as u64 <= size;
                        ended = if bytes.is_empty() || !fits {
                            Some(corrupt(&take.under))
                        } else {
                            parts.put(&bytes).err().map(Stop::Failed)
                        };
                    }
                    Err(NetError::Refused(why))
                        if why == NOT_HERE || why == HOST_STORAGE_FAILING =>
                    {
                        here = false;
                    }
                    Err(error) => ended = Some(error.into()),
                    Ok(_) => ended = Some(Stop::Later),
                }
            });
            self.report.bytes += parts.bytes - before;
            if let Some(ended) = ended {
                return Err(ended);
            }
            cut?;
            if !here {
                return Ok(false);
            }
            at_once = match began.elapsed().as_secs() {
                0 | 1 => (at_once * 2).min(MOST_AT_ONCE),
                2..=5 => at_once,
                _ => (at_once / 2).max(1),
            };
        }
        Ok(true)
    }

    /// Write the file, whole in `reader`, once what both edited is kept.
    fn write(&self, take: &Take, reader: impl std::io::Read) -> Step<Came> {
        let store = &self.node.store;
        if let Some(beside) = &take.beside {
            self.folders.keep_beside(store, &take.here, beside)?;
        }
        let written = (self.folders).take(store, &take.here, &take.theirs, reader)?;
        Ok(if written {
            Came::Written
        } else {
            Came::Changed
        })
    }

    /// Refuse, before a byte comes, a file the account, this machine's limit
    /// or its disk has no room for: twice its size on the disk, as it is put
    /// down in pieces and then written.
    fn room_for(&self, take: &Take) -> Step<()> {
        let (store, size) = (&self.node.store, take.theirs.size);
        store.check_room(&take.here, size)?;
        let full = |room| {
            Err(Stop::Failed(NodeError::Store(StoreError::DiskFull {
                path: take.here.clone(),
                incoming: size,
                room,
            })))
        };
        if let Some(room) = store.pull_room(&take.here, size, take.beside.is_none())? {
            return full(room);
        }
        if let Some(limit) = self.node.config.keeping().budget {
            let held = store.local_bytes()?;
            if held.saturating_add(size) > limit {
                return full(limit.saturating_sub(held));
            }
        }
        let needs = size.saturating_mul(2).saturating_add(DISK_MARGIN);
        match fs4::available_space(&self.node.home) {
            Ok(free) if free < needs => full(free.saturating_sub(DISK_MARGIN) / 2),
            _ => Ok(()),
        }
    }

    /// Put in this account's trash what was deleted there, unless it is so
    /// much of the folder that a disk went away or a restore is under way.
    fn deletes(&mut self, todo: &Todo, state: &mut State) -> Step<()> {
        let now = itsanas_store::now_unix();
        let count = todo.deletes.len() as u64;
        let many = count > DELETES_ASKED && count.saturating_mul(2) > self.mine.live;
        let emptied = todo.live == 0 && count > 1;
        let home = &self.node.home;
        if (many || emptied) && notes::deletes_allowed(home, self.share.id, now) < count {
            state.deletes = count;
            self.report.said.push(format!(
                "{} deleted {count} files of {:?} at once: they wait for your yes in Settings, or `itsanas share delete {}`",
                self.share.name, self.share.folder, self.share.id
            ));
            return Ok(());
        }
        let (store, vault) = (&self.node.store, &self.node.vault);
        let days = deletion::rules_here(store, vault)?.days;
        let before = self.report.deleted;
        for under in &todo.deletes {
            if Instant::now() >= self.limits.until {
                let done = self.report.deleted - before;
                notes::deletes_done(home, self.share.id, done, now);
                return Err(Stop::Later);
            }
            let shown = self
                .mine
                .rows
                .get(under)
                .and_then(|row| row.now.as_ref())
                .zip(self.share.path_here(under));
            let Some((shown, path)) = shown else { continue };
            let known = Known {
                path,
                size: shown.size,
                modified_unix: shown.modified_unix,
                presence: Presence::Local,
                content_hash: shown.content_hash,
            };
            // It names the version: an edit made here since shows again.
            match deletion::trash_shared_known(store, &known, now, days) {
                Ok(()) => self.report.deleted += 1,
                // A name too long for the trash: it stays, and the others go.
                Err(StoreError::InvalidPath(..)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        notes::deletes_done(home, self.share.id, u64::MAX, now);
        Ok(())
    }
}

/// What a row of the other side says of its path.
fn word_of(row: &SharedRow) -> Word<'_> {
    Word {
        now: row.now.as_ref().map(|file| file.content_hash),
        at: row.at,
        past: &row.past,
    }
}

/// Whether a path of that `word` holds `content`, or held it.
fn knows(content: &[u8; 32], word: &Word<'_>) -> bool {
    word.now == Some(*content) || word.past.contains(&Some(*content))
}

fn corrupt(under: &str) -> Stop {
    Stop::Failed(NodeError::Store(StoreError::Corrupt(format!(
        "{under}: what the other account sent is not the file it said"
    ))))
}
