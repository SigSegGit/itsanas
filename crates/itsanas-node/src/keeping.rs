//! A sync round for a device that cannot hold its whole account.
//!
//! # Why this is not part of `session`
//!
//! The network layer moves bytes and does not decide which ones matter. The
//! *choice* is `itsanas_policy::keeping`, the listing it chooses from is
//! `itsanas_store::catalogue`, and joining those two to a connection is the
//! shell's job. Putting it in `session` would make the network crate depend on
//! a policy it has no opinion about.
//!
//! # The shape of a round with a budget
//!
//! 1. **Push.** Offer this device's own work. Unchanged, and unconditional: a
//!    device short of room still owes the account everything it has created.
//! 2. **Refresh.** Fetch signed log segments — kilobytes — so the catalogue
//!    knows every file the account has, with sizes and dates.
//! 3. **Choose.** Rank by the configured order, fill the budget, and get back
//!    both halves: what to fetch and what to let go of.
//! 4. **Fetch.** Ask only for the chunks of the chosen files. Everything else
//!    defers exactly as it does when a peer is asleep, and stays listed.
//! 5. **Release.** Let go of content that is here and not chosen — refused for
//!    any chunk no live holder is known to have, which is what keeps a budget
//!    from becoming a delete.
//! 6. **Say so.** Tell the peer what was released, so its ledger stops counting
//!    this device as a copy of chunks it no longer has.
//!
//! Step 6 is the one that is easy to leave out and expensive to leave out. The
//! placement ledger is what somebody consults before believing their data is
//! safe; a device that quietly stops holding chunks while every peer still
//! counts it inflates that number, and the audit — sixteen chunks per peer per
//! round — would take most of a year to notice on a million-chunk account.
//!
//! # A laptop takes none of this path
//!
//! With no budget and no filter the round is exactly what it always was. The
//! selective path costs a second walk of the log; there is no reason to pay it
//! on a machine that is going to want everything anyway.

use std::collections::BTreeSet;

use itsanas_crypto::ChunkId;
use itsanas_net::{PeerClient, Placement, protocol::MAX_HAVE_BATCH, session};
use itsanas_policy::keeping::{Candidate, Keeping, Left};
use itsanas_store::{Going, Presence, Release, Store, Vault};

use crate::error::Result;

/// What a selective round did, beyond the ordinary push and pull counters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeepingReport {
    /// Files that arrived because the choice wanted them here.
    pub fetched: usize,
    /// Files whose content was let go of.
    pub released: usize,
    /// Bytes reclaimed by those releases.
    pub freed: u64,
    /// Files that should have been let go of and could not be, because too few
    /// other live machines hold some chunk of them.
    ///
    /// Not a failure to hide: it means the budget is over its limit *and*
    /// letting go would leave fewer than two copies. The honest answer is to
    /// keep it and say so.
    pub not_safe_yet: usize,
    /// Files left out because they are larger than the whole budget.
    pub too_large: usize,
    /// Files left where they are because the budget was already full.
    pub not_room: usize,
    /// Files outside the path filter.
    pub filtered: usize,
    /// Whether the peer was told what this device released.
    pub told_the_peer: bool,
    /// Storage challenges put to this peer before anything was released.
    pub challenged: usize,
    /// How many of them it failed.
    pub challenges_failed: usize,
}

impl KeepingReport {
    /// Whether anything happened worth a line of output.
    #[must_use]
    pub const fn worth_reporting(&self) -> bool {
        self.fetched > 0 || self.released > 0 || self.not_safe_yet > 0 || self.challenges_failed > 0
    }
}

/// What this device is to have of its account, decided from the whole listing.
struct Chosen {
    /// Files that belong here.
    kept: BTreeSet<String>,
    /// Those of them whose content is not here yet.
    to_fetch: Vec<String>,
    /// Files that do not belong here, the ones freed by hand included.
    left: BTreeSet<String>,
    /// Those of them whose content is still here.
    to_release: Vec<String>,
    too_large: usize,
    not_room: usize,
    filtered: usize,
}

/// Freed files one round tries to let go of: a phone sends tens of thousands,
/// and while too few machines hold them each try is refused.
const FREED_PER_ROUND: usize = 1_000;

/// The [`FREED_PER_ROUND`] of `paths` whose turn it is at `now`: another part
/// every five minutes, so files that stay do not stand before the others.
fn turn_of(mut paths: Vec<String>, now: u64) -> Vec<String> {
    if paths.len() > FREED_PER_ROUND {
        let parts = paths.len().div_ceil(FREED_PER_ROUND) as u64;
        let part = usize::try_from(now / 300 % parts).unwrap_or(0);
        paths.rotate_left(part * FREED_PER_ROUND);
        paths.truncate(FREED_PER_ROUND);
    }
    paths
}

/// Whether a file freed here, its content still on this device, may go: as many
/// live machines as [`Store::release`] asks claim it, proved or not yet. With
/// one other machine in the account none ever may, and no round pays for it.
fn freed_may_go(store: &Store) -> Result<bool> {
    let now = itsanas_discover::now_unix();
    let freed = itsanas_store::freed::list(store.root())
        .into_iter()
        .collect();
    for path in turn_of(freed, now) {
        let Some(entry) = store.stat(&path)? else {
            continue;
        };
        let Some(chunk) = entry.chunks.first() else {
            return Ok(true);
        };
        if store.holder_evidence(chunk, now)?.live >= itsanas_store::holders::SAFE_TO_RELEASE {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Apply `keeping` to every file the account has.
///
/// One function for the round and for the drain of the vault: two answers to
/// "does this file belong here" is how one of them undoes the other.
fn choose_here(store: &Store, vault: &Vault, keeping: &Keeping) -> Result<Chosen> {
    let mut left = itsanas_store::freed::list(store.root());
    let mut listing = itsanas_store::catalogue(store, vault)?;
    // Freed by hand: no limit brings it back, and it takes no room in one. One
    // whose copies were not proved yet when it was freed is let go by a round.
    let (freed, files): (Vec<_>, Vec<_>) = std::mem::take(&mut listing.files)
        .into_iter()
        .partition(|known| left.contains(&known.path));
    listing.files = files;
    let still_here: Vec<String> = freed
        .into_iter()
        .filter(|known| known.presence == Presence::Local)
        .map(|known| known.path)
        .collect();
    // Under a limit a private file is fetched when somebody opens it: none counts
    // it, and one that is here goes as soon as others have it. Without one it is
    // here as every other file is.
    let (mut private, mut elsewhere) = itsanas_store::private::here_and_elsewhere(store, vault)?;
    let mut whole = BTreeSet::new();
    if keeping.is_everything() {
        whole.extend(private.drain(..).chain(elsewhere.iter().cloned()));
    } else {
        left.extend(elsewhere.drain(..));
        left.extend(private.iter().cloned());
    }
    let still_here = still_here.into_iter().chain(private).collect();
    let still_here = turn_of(still_here, itsanas_discover::now_unix());
    itsanas_store::follow_always(store, vault, &listing.files)?;
    let always = itsanas_store::always::list(store.root());
    let candidates: Vec<Candidate<'_>> = listing
        .files
        .iter()
        .map(|known| Candidate {
            path: known.path.as_str(),
            size: known.size,
            modified_unix: known.modified_unix,
            here: known.presence == Presence::Local,
            always: itsanas_store::always::by(&always, &known.path).is_some(),
        })
        .collect();
    let choice = itsanas_policy::keeping::choose(&candidates, keeping);
    let path = |index: usize| candidates[index].path.to_owned();
    left.extend(choice.leave.iter().map(|(index, _)| path(*index)));
    whole.extend(choice.keep.iter().copied().map(path));
    let fetched = choice.to_fetch(&candidates).into_iter().map(path);
    let mut to_release: Vec<String> = choice
        .to_release(&candidates)
        .into_iter()
        .map(path)
        .chain(still_here)
        .collect();
    let unnamed = itsanas_store::unnamed_copies(store, vault, to_release.iter().map(|p| &**p))?;
    to_release.retain(|path| !unnamed.contains(path));
    Ok(Chosen {
        kept: whole,
        to_fetch: fetched.chain(elsewhere).collect(),
        left,
        to_release,
        too_large: choice.left_because(Left::TooLarge),
        not_room: choice.left_because(Left::NoRoom),
        filtered: choice.left_because(Left::Filtered),
    })
}

/// Take in what peers pushed into this device's vault, and only what it is to
/// have: what a round lets go of is still in the vault, and taken back here it
/// would be let go again at the next round, for ever.
///
/// # Errors
///
/// If the vault or the store cannot be read or written.
pub fn drain(store: &Store, vault: &Vault, keeping: &Keeping) -> Result<itsanas_sync::SyncReport> {
    let left = if keeping.is_everything() {
        itsanas_store::freed::list(store.root())
    } else {
        choose_here(store, vault, keeping)?.left
    };
    let report = session::drain_vault_without(store, vault, &left)?;
    put_right(store, vault)?;
    Ok(report)
}

/// What a device puts right by itself of what the logs read here say: a rename
/// follows the edit it did not know of, and the conflict copies an older
/// version left in no log are settled. After every round and every look at the
/// vault, which is where a phone does its own.
fn put_right(store: &Store, vault: &Vault) -> Result<()> {
    itsanas_store::follow_edits(store, vault)?;
    // Files gone from the disk wait for a yes: the account has them still, and
    // a copy let go of on their account would go with them.
    if itsanas_folder::Held::read(store.root()).is_some() {
        return Ok(());
    }
    let done = itsanas_store::settle_leftovers(store, vault, itsanas_store::now_unix())?;
    if done != itsanas_store::Leftovers::default() {
        println!(
            "conflict copies of an older version: {} let go of, their files holding the same or a later version; {} kept, for every machine to have",
            done.let_go, done.named
        );
    }
    Ok(())
}

/// One round against `client`, honouring what this device was told to keep.
///
/// # Errors
///
/// If the peer fails, or the store cannot be read or written.
pub fn round(
    store: &Store,
    vault: &Vault,
    keeping: &Keeping,
    client: &mut PeerClient,
    scope: session::Scope,
) -> Result<(session::RoundReport, KeepingReport)> {
    round_placed(store, vault, keeping, client, scope, None)
}

/// [`round`], pushing by the round's `placement` when there is one.
///
/// `None` is `placement = everyone` and takes exactly the path [`round`]
/// always took. `Some` changes the push and nothing else: what this device
/// fetches and keeps of its own account is the budget's business, not
/// placement's, which only decides where *copies for others to hold* go.
///
/// # Errors
///
/// If the peer fails, or the store cannot be read or written.
pub fn round_placed(
    store: &Store,
    vault: &Vault,
    keeping: &Keeping,
    client: &mut PeerClient,
    scope: session::Scope,
    placement: Option<&Placement>,
) -> Result<(session::RoundReport, KeepingReport)> {
    let done = push_and_pull(store, vault, keeping, client, scope, placement)?;
    // On what this round read. What it writes goes out with the next one.
    put_right(store, vault)?;
    Ok(done)
}

fn push_and_pull(
    store: &Store,
    vault: &Vault,
    keeping: &Keeping,
    client: &mut PeerClient,
    scope: session::Scope,
    placement: Option<&Placement>,
) -> Result<(session::RoundReport, KeepingReport)> {
    // Files freed here whose content may go: only the round below proves what
    // the peer holds and then lets them go, a limit or not. So does only that
    // round bring back what this device wrote and let go of under a limit
    // since lifted: a machine with none said it had everything and did not.
    let everything = keeping.is_everything()
        && !(scope.moves_content()
            && (freed_may_go(store)?
                || itsanas_store::catalogue::lacks_what_no_pull_brings(store, vault)?));
    // A round that got this far spoke to the peer, which is what makes its past
    // acknowledgements count as copies.
    session::note_contact(store, client)?;
    let push = session::push_placed(store, client, scope, placement)?;

    if everything {
        // Every machine with room takes this path, and it is the path this
        // project had before budgets existed. The selective one costs a second
        // walk of the log to answer a question whose answer is "all of it".
        let pull = session::pull_scoped(store, vault, client, scope)?;
        return Ok((
            session::RoundReport { push, pull },
            KeepingReport::default(),
        ));
    }

    // Tolerant, as `pull_scoped` is: a host serving one device's chain
    // tampered must not stop this device learning every other chain.
    let (mut heard, mut refused) = session::refresh_tolerant(store, vault, client)?;

    let mut report = KeepingReport::default();

    // Nor is anything chosen from the start of a log: what was deleted later
    // would be fetched.
    if !scope.moves_content() || heard.segments_unread > 0 {
        // The list is current and nothing was downloaded, which is the whole
        // point of a metadata round. Choosing now would be choosing what to
        // fetch on a connection this device has decided not to fetch over.
        heard.note_refused(&refused);
        return Ok((session::RoundReport { push, pull: heard }, report));
    }

    let chosen = choose_here(store, vault, keeping)?;
    report.too_large = chosen.too_large;
    report.not_room = chosen.not_room;
    report.filtered = chosen.filtered;

    // Every kept file and not only the absent ones: one that is here may have
    // been edited elsewhere, and its new chunks are wanted too. Those already
    // here are not asked for.
    let wanted = itsanas_store::chunks_for_all(store, vault, &chosen.kept)?;
    // Nothing to fetch and every log applied, as the drain of the vault marks
    // it: a replay would read the whole history to change nothing, at every
    // round with every peer.
    let pull = if chosen.to_fetch.is_empty()
        && store.is_applied(vault, &chosen.left)?
        && !store.own_log_unread()?
    {
        let mut pull = itsanas_sync::SyncReport {
            left_out: chosen.too_large + chosen.not_room + chosen.filtered,
            ..itsanas_sync::SyncReport::default()
        };
        pull.note_refused(&refused);
        pull
    } else {
        session::fetch_only_noting(store, vault, client, &wanted, &chosen.left, &mut refused)?
    };
    // What arrived, not what was asked: a peer that has none of it would be
    // reported as having brought it all, every round.
    for path in &chosen.to_fetch {
        report.fetched += usize::from(store.stat(path)?.is_some());
    }

    // **Challenge before letting go, on the connection that is already open.**
    //
    // This is the only round that releases anything, and until now it was the
    // only one that never audited. The daemon audits inside `sync_once`, which
    // is a different function on a different path -- so a desktop asked its
    // peers for proof and the phone, the device that actually runs with a
    // budget and deletes its own copies, asked nobody, ever.
    //
    // That is what made forged holder records worth writing. `Request::Hosted`
    // takes a claim from any device that completes a handshake; the answer to
    // "so what stops a liar?" was "the storage challenges", and on this path
    // there were none. `Store::release` now counts only holders that have
    // answered one, which makes this call the thing that produces the evidence
    // rather than a diagnostic.
    //
    // A failure here is not an error for the round: a wrong answer withdraws
    // that peer's records, and no answer at all proves nothing, so what it
    // proved before ages out; the release that follows then finds too few
    // proved holders and declines.
    match session::audit(store, client, session::CHALLENGES_PER_ROUND) {
        Ok(audit) => {
            report.challenged = audit.asked;
            report.challenges_failed = audit.failed;
        }
        // A peer that will not answer challenges is a peer whose records stay
        // unproved, and the release below will decline for that reason. Losing
        // the round over it would also lose the fetch that already succeeded.
        Err(_) => report.challenges_failed = 0,
    }

    let paths = chosen.to_release.iter().map(String::as_str);
    let mut going = store.letting_go(paths, itsanas_discover::now_unix())?;
    hear(store, client, &mut going);
    let freed = release_all(store, &chosen.to_release, &going, &mut report)?;
    drop(going);
    report.told_the_peer = tell_the_peer(store, client, &freed);
    // What was let go is still on disk until its pack is rewritten. After the
    // peer was told, and never failing the round: a full or failing disk is
    // where compaction fails, and the release it follows has happened (red
    // team 2026-12-06). The next release, or `itsanas gc`, tries again.
    if !freed.is_empty() {
        let _ = store.compact_packs();
    }

    Ok((session::RoundReport { push, pull }, report))
}

/// Ask `client`, when it is a machine of this account, whether it holds what
/// `going` needs a word of. Best effort: a peer that does not answer has said
/// nothing, and what would have rested on its word stays.
pub fn hear(store: &Store, client: &mut PeerClient, going: &mut Going<'_>) {
    let peer = client.peer_device();
    let is_worth =
        store.is_member(&peer).unwrap_or(false) && store.worth_sending_to(&peer).unwrap_or(false);
    if !is_worth {
        return;
    }
    for batch in going.to_hear().chunks(MAX_HAVE_BATCH) {
        let Ok(missing) = client.missing_chunks(store.owner(), batch.to_vec()) else {
            return;
        };
        going.heard(batch.iter().filter(|chunk| !missing.contains(chunk)));
    }
}

/// Let go of every file the choice left behind, and collect what was freed.
fn release_all(
    store: &Store,
    paths: &[String],
    going: &Going<'_>,
    report: &mut KeepingReport,
) -> Result<Vec<ChunkId>> {
    let mut freed = Vec::new();

    for path in paths {
        // The chunk ids have to be read before the release, because afterwards
        // the index no longer knows what the file was made of — and they are
        // what the peer has to be told.
        let was = store.stat(path)?.map(|entry| entry.chunks);

        match going.release(path)? {
            Release::Gone(outcome) => {
                report.released += 1;
                report.freed = report.freed.saturating_add(outcome.bytes);
                if let Some(chunks) = was {
                    freed.extend(chunks);
                }
            }
            // Refused because too few other live machines hold it. The budget
            // stays over its limit, which is the correct outcome: an over-full
            // device is a nuisance, and taking the number of copies below two
            // is not.
            Release::NotSafeYet { .. } => report.not_safe_yet += 1,
            Release::NotHere => {}
        }
    }
    Ok(freed)
}

/// Tell the peer which chunks this device no longer holds.
///
/// Best effort, and deliberately not fatal: an old peer answers `false` without
/// a request being sent, and a peer that fails mid-notice has still given this
/// device the sync it dialled for. The audit remains the backstop for both.
fn tell_the_peer(store: &Store, client: &mut PeerClient, freed: &[ChunkId]) -> bool {
    if freed.is_empty() {
        return false;
    }

    // A chunk another kept file still uses was never deleted, so saying it was
    // gone would understate this device's copies — the error in the direction
    // that causes needless repair traffic rather than false confidence, but an
    // error all the same.
    let gone: Vec<ChunkId> = freed
        .iter()
        .copied()
        .filter(|chunk| !store.has_chunk(chunk))
        .collect();

    let mut told = false;
    for batch in gone.chunks(MAX_HAVE_BATCH) {
        match client.dropped(store.owner(), batch.to_vec()) {
            Ok(accepted) => told |= accepted,
            Err(_) => return told,
        }
    }
    told
}

#[cfg(test)]
mod tests;
