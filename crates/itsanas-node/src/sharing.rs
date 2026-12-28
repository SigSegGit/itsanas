//! Folders this account shares with others, on this node
//! (`docs/SHARED-FOLDERS.md`): what a device of the other account is answered,
//! and what this one takes from it (`taking.rs`).
//!
//! The agreements are the account's ([`itsanas_store::sharing`]). What this
//! machine heard and could not do is its own note, in its home ([`notes`]).

pub mod notes;
mod parts;
mod taking;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use itsanas_crypto::UserId;
use itsanas_net::protocol::shared::{
    MAX_SAID, MAX_SHARED_ROWS, SharedFile, SharedRow, SharedSaid, SharedState,
};
use itsanas_net::service::shared::{Asks, NOT_SHARED, Shares as Answers};
use itsanas_net::{HOST_STORAGE_FAILING, Request, Response};
use itsanas_store::sharing::{self, Folder, Share, ShareId, Shares, Side};

use crate::node::Node;

pub use taking::{Limits, Report, place_for};

/// What a side answers while it still reads its own logs: its start says that
/// files deleted since are there.
pub const NOT_READY: &str = "this machine is still reading its own account";

/// What a side answers when the content asked for is not on this machine, or
/// not at that path any more.
pub const NOT_HERE: &str = "that content is not on this machine";

/// How long one side takes from the other at one session.
pub const TURN: Duration = Duration::from_secs(45);

/// Most bytes taken at one session, so a share of 100 GB leaves the daemon to
/// its other machines.
pub const TURN_BYTES: u64 = 2 << 30;

/// What outlives a session, for one home of this process.
#[derive(Debug, Default)]
struct Live {
    /// One session takes at a time.
    busy: bool,
    /// Nothing is taken: the connection is metered, or the machine paused.
    held: bool,
    /// What sessions the listener served took, to be said and sent on.
    said: Vec<String>,
    took: bool,
    /// Accounts that go by a name the coordinator does not give them.
    unnamed: BTreeMap<UserId, Instant>,
}

fn live<T>(home: &Path, change: impl FnOnce(&mut Live) -> T) -> T {
    static LIVE: Mutex<BTreeMap<PathBuf, Live>> = Mutex::new(BTreeMap::new());
    let mut all = LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    change(all.entry(home.to_owned()).or_default())
}

/// Held while this machine takes from another account.
struct Busy<'a>(&'a Path);

impl<'a> Busy<'a> {
    fn take(home: &'a Path) -> Option<Self> {
        live(home, |live| {
            let free = !live.busy;
            live.busy = true;
            free
        })
        .then_some(Self(home))
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        live(self.0, |live| live.busy = false);
    }
}

/// Take nothing from other accounts at `node` while `held`: a round says so
/// by its connection.
pub fn hold(node: &Node, held: bool) {
    live(&node.home, |live| live.held = held);
}

/// Whether files came from another account through the listener since this was
/// last asked, and what is to be said of it.
#[must_use]
pub fn took(node: &Node) -> (bool, Vec<String>) {
    live(&node.home, |live| {
        (
            std::mem::take(&mut live.took),
            std::mem::take(&mut live.said),
        )
    })
}

impl Answers for Node {
    fn answer(&self, account: UserId, request: &Request) -> Response {
        let answer = match request {
            Request::Invited { secret, name } => self.take_invited(account, secret, name),
            _ => self.answer_shared(account, request),
        };
        answer.unwrap_or_else(|_| Response::Refused(HOST_STORAGE_FAILING.to_owned()))
    }

    fn turn(&self, account: UserId, ask: &mut dyn Asks) {
        if live(&self.home, |live| live.held) {
            return;
        }
        let named = |name: &str| {
            let found = crate::coordinator::find_member(self, name).ok()?;
            Some(found.0)
        };
        let report = self.take_shared(account, ask, &Limits::now(&named));
        live(&self.home, |live| {
            live.took |= report.changed();
            live.said.extend(report.said);
        });
    }
}

fn refused(why: &str) -> Response {
    Response::Refused(why.to_owned())
}

impl Node {
    fn answer_shared(&self, account: UserId, request: &Request) -> crate::Result<Response> {
        let shares = Shares::read(&self.store, &self.vault)?;
        Ok(match request {
            Request::SharedOffers => Response::SharedOffers(self.said_to(account, &shares)),
            Request::SharedList {
                share,
                groups,
                after,
            } => match read_by(&shares, account, *share) {
                Some(share) => self.page(&shares, share, groups, after.as_deref())?,
                None => refused(NOT_SHARED),
            },
            Request::SharedRead {
                share,
                path,
                content_hash,
                chunk,
            } => {
                let named = read_by(&shares, account, *share).and_then(|one| one.path_here(path));
                match named {
                    Some(here) => self.piece(&here, content_hash, *chunk)?,
                    None => refused(NOT_SHARED),
                }
            }
            _ => refused(NOT_SHARED),
        })
    }

    /// Every share with `account`, as this side has it.
    fn said_to(&self, account: UserId, shares: &Shares) -> Vec<SharedSaid> {
        let mut with: Vec<&Share> = shares.iter().filter(|one| one.account == account).collect();
        // Those that go on first: past the bound, what ended long ago is left out.
        with.sort_by_key(|share| !share.stands);
        with.truncate(MAX_SAID);
        with.into_iter()
            .map(|share| SharedSaid {
                share: *share.id.as_bytes(),
                state: match (share.stands, share.side) {
                    (false, _) => SharedState::Ended,
                    (true, Side::Gives) => SharedState::Given,
                    (true, Side::Takes) => SharedState::Accepted,
                },
                name: self.config.username.clone(),
                folder: last_part(&share.folder).to_owned(),
                may_edit: share.may_edit,
            })
            .collect()
    }

    fn page(
        &self,
        shares: &Shares,
        share: &Share,
        groups: &[[u8; 8]],
        after: Option<&str>,
    ) -> crate::Result<Response> {
        let now = itsanas_store::now_unix();
        if !self.store.still_reading(&self.vault, now)?.is_empty() {
            return Ok(refused(NOT_READY));
        }
        let folders = sharing::folders(&self.store, &self.vault, &shares.places())?;
        let Some(folder) = folders.of(share.id) else {
            return Ok(refused(NOT_SHARED));
        };
        let (rows, more) = rows_after(folder, groups, after);
        Ok(Response::SharedList {
            rows,
            more,
            live: folder.live,
        })
    }

    fn piece(&self, path: &str, content: &[u8; 32], chunk: u32) -> crate::Result<Response> {
        Ok(match self.store.read_piece(path, content, chunk)? {
            Some(bytes) => Response::SharedPiece { bytes },
            None => refused(NOT_HERE),
        })
    }
}

/// The share `id` when `account` is its other side and may read it now.
fn read_by(shares: &Shares, account: UserId, id: [u8; 16]) -> Option<&Share> {
    shares
        .get(ShareId::from_bytes(id))
        .filter(|share| share.account == account && share.is_read())
}

fn last_part(folder: &str) -> &str {
    folder.rsplit('/').next().unwrap_or(folder)
}

/// The paths after `after` of the groups that are not as `groups` says, at
/// most a page of them, and whether there are more.
fn rows_after(folder: &Folder, groups: &[[u8; 8]], after: Option<&str>) -> (Vec<SharedRow>, bool) {
    use std::ops::Bound;
    let from = after.map_or(Bound::Unbounded, Bound::Excluded);
    let differs = |path: &str| {
        let group = sharing::group_of(path);
        groups.get(group) != folder.groups.get(group)
    };
    let mut listed = folder
        .rows
        .range::<str, _>((from, Bound::Unbounded))
        .filter(|(path, _)| differs(path));
    let rows = listed
        .by_ref()
        .take(MAX_SHARED_ROWS)
        .map(|(path, row)| SharedRow {
            path: path.clone(),
            now: row.now.as_ref().map(|shown| SharedFile {
                size: shown.size,
                chunks: shown.chunks,
                modified_unix: shown.modified_unix,
                content_hash: shown.content_hash,
                version: shown.version.clone(),
                author: shown.author,
            }),
            at: row.at,
            past: row.past.clone(),
        })
        .collect();
    (rows, listed.next().is_some())
}

/// When a session that begins now stops taking.
fn turn_ends() -> Instant {
    Instant::now() + TURN
}

#[cfg(test)]
mod tests;
