//! Folders two accounts keep together (`itsanas share`, Settings,
//! `/api/shared`): giving one to an account by its name, answering, stopping,
//! and what a session with the other account's machines does
//! (`docs/SHARED-FOLDERS.md`).

pub(crate) mod albums;
pub(crate) mod offered;

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use clap::Subcommand;
use itsanas_coord::claim::SignedClaim;
use itsanas_crypto::{DeviceId, UserId};
use itsanas_net::PeerClient;
use itsanas_node::coordinator;
use itsanas_node::owners::Verdict;
use itsanas_node::sharing::notes::{self, Notes, Offer, State};
use itsanas_node::sharing::{Limits, TURN, place_for};
use itsanas_store::sharing::{self, MAX_SHARES, Share, ShareId, Shares, Side};
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

/// What `itsanas share` does; with none, it shows the folders shared.
#[derive(Debug, Subcommand)]
pub(crate) enum ShareAction {
    /// Share FOLDER, a folder of the account, with another account. Every
    /// file in it, now and later, is copied into theirs; it counts in both.
    Give {
        folder: String,
        /// The other account's name.
        #[arg(long)]
        with: String,
        /// They receive what changes, and what they change stays with them.
        #[arg(long)]
        read_only: bool,
    },
    /// Share the album NAME with another account. They get a copy of their own
    /// of its photos, now and later, that stopping does not take back.
    Album {
        name: String,
        /// The other account's name.
        #[arg(long)]
        with: String,
        /// They may put photos in it, and take some out.
        #[arg(long)]
        can_add: bool,
    },
    /// Send files or folders of the account to another account, which gets a
    /// copy of its own.
    Files {
        #[arg(required = true)]
        paths: Vec<String>,
        /// The other account's name.
        #[arg(long)]
        with: String,
        /// What to call them there, instead of the first one's name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Look for a folder the account NAME shares with you, when it does not
    /// show by itself.
    From { name: String },
    /// Take a folder offered to you, by its id or the start of it.
    Accept { id: String },
    /// Refuse it: nothing is copied.
    Refuse { id: String },
    /// Share a folder no more. Both accounts keep the files they have.
    Stop { id: String },
    /// Let through the deletes that wait, because many came at once: the files
    /// go to your trash.
    Delete { id: String },
}

fn usage(what: impl Into<String>) -> Failure {
    Failure::Usage(what.into())
}

/// Give the folder at `folder` to the account called `name`, to change or, at
/// `may_edit` false, to read only; said again of a folder given already, it
/// changes that. To let change what was given to read is a new share, for the
/// other to accept: this account would then read what they write there.
///
/// # Errors
///
/// If nobody has that name, or the folder cannot be shared.
pub fn give(node: &Node, folder: &str, name: &str, may_edit: bool) -> Result<String, Failure> {
    let folder = folder.trim().trim_matches('/');
    let shares = Shares::read(&node.store, &node.vault)?;
    if let Some(why) = shares.refuses(folder, Side::Gives) {
        return Err(usage(why));
    }
    if !holds_files(node, folder)? {
        return Err(usage(format!("the account has no folder {folder:?}")));
    }
    let to = member_named(node, name, &shares)?;
    offer(node, &shares, folder, &to, may_edit)
}

/// The account called `name` and that name alone, to share something with.
fn member_named(node: &Node, name: &str, shares: &Shares) -> Result<(UserId, String), Failure> {
    let (name, code) = coordinator::named(name);
    let account = coordinator::find_member(node, &typed(name, code))?.0;
    if account == node.store.owner() {
        return Err(usage(
            "this is your own account: your machines have it already",
        ));
    }
    let earlier = shares.all().map(|share| (&*share.name, share.account));
    same_account(name, account, code, earlier)?;
    Ok((account, name.to_owned()))
}

/// Whether `folder` is shared with `account` now.
fn given<'a>(shares: &'a Shares, folder: &str, account: UserId) -> Option<&'a Share> {
    shares.standing().find(|share| {
        share.side == Side::Gives && share.account == account && share.folder == folder
    })
}

fn room_for_one(shares: &Shares) -> Result<(), Failure> {
    if shares.standing().count() >= MAX_SHARES {
        return Err(usage(format!(
            "{MAX_SHARES} folders are shared at most: stop one first"
        )));
    }
    Ok(())
}

/// The id of the next share of `folder` with `account`: the same on every
/// machine of the account, and nobody else's to guess.
fn next_id(node: &Node, shares: &Shares, folder: &str, account: UserId) -> ShareId {
    let id = |turn: usize| {
        let named = format!("itsanas share {turn} {account} {folder}");
        let mut id = [0; 16];
        id.copy_from_slice(&node.user.chunk_id(named.as_bytes()).as_bytes()[..16]);
        ShareId::from_bytes(id)
    };
    let mut turn = 0;
    while shares.get(id(turn)).is_some() {
        turn += 1;
    }
    id(turn)
}

/// Offer `folder`, which may be shared, to an account found already.
fn offer(
    node: &Node,
    shares: &Shares,
    folder: &str,
    (account, name): &(UserId, String),
    may_edit: bool,
) -> Result<String, Failure> {
    let account = *account;
    let known = given(shares, folder, account);
    if known.is_none() {
        room_for_one(shares)?;
    }
    let widened = known.filter(|share| may_edit && !share.may_edit);
    if let Some(before) = widened {
        let ended = Share {
            stands: false,
            ..before.clone()
        };
        sharing::agree(&node.store, &node.vault, &ended)?;
    }
    let same = known.filter(|_| widened.is_none());
    let share = Share {
        id: same.map_or_else(|| next_id(node, shares, folder, account), |share| share.id),
        side: Side::Gives,
        account,
        name: name.clone(),
        folder: folder.to_owned(),
        may_edit,
        stands: true,
    };
    sharing::agree(&node.store, &node.vault, &share)?;
    chosen(node)?;
    if widened.is_some() {
        return Ok(format!(
            "{name} had {folder:?} to read only. To change it too, they have to accept it again: until then it does not move, and both of you keep your files."
        ));
    }
    let may = if may_edit {
        "and may change it"
    } else {
        "to read only"
    };
    Ok(format!(
        "{name} is offered {folder:?}, {may}, once one of your machines meets one of theirs. When they accept, all of it is copied into their account, and what is put there later too: it counts in both accounts. The code of their account is {}: `itsanas status` and Shared folders say the same on their side, or it is not them.",
        account.short()
    ))
}

/// `name` with `code` after it, as [`coordinator::find_member`] reads it.
pub(crate) fn typed(name: &str, code: Option<&str>) -> String {
    code.map_or_else(|| name.to_owned(), |code| format!("{name}#{code}"))
}

/// Refuse `account` for `name` when the name was another account's `earlier`:
/// deleted and taken by somebody else since, or a coordinator that lies. With
/// the code of the account, the person has said which.
pub(crate) fn same_account<'a>(
    name: &str,
    account: UserId,
    code: Option<&str>,
    earlier: impl Iterator<Item = (&'a str, UserId)>,
) -> Result<(), Failure> {
    let mut earlier = earlier.filter(|(known, _)| *known == name);
    let other = earlier.find(|(_, known)| *known != account);
    match other.filter(|_| code.is_none()) {
        None => Ok(()),
        Some((_, known)) => Err(usage(format!(
            "{name} was the account {} and is now {}. Ask them for the code of their account, and type it after the name: {name}#{}",
            known.short(),
            account.short(),
            account.short()
        ))),
    }
}

fn holds_files(node: &Node, folder: &str) -> Result<bool, Failure> {
    let under = format!("{folder}/");
    let listing = itsanas_store::catalogue(&node.store, &node.vault)?;
    Ok(listing
        .files
        .iter()
        .any(|file| file.path.starts_with(&under)))
}

/// Hold to a choice just made, and carry it to the others.
fn chosen(node: &Node) -> Result<(), Failure> {
    refresh_accounts(node)?;
    crate::daemon::note_new_machines(node);
    crate::daemon::note_round(node);
    Ok(())
}

/// Keep which accounts something is shared with, for the rounds to dial; true
/// when they are not the ones they were.
///
/// # Errors
///
/// If the account's files cannot be read, or the home written.
pub(crate) fn refresh_accounts(node: &Node) -> itsanas_node::Result<bool> {
    let shares = Shares::read(&node.store, &node.vault)?;
    let mut accounts: Vec<UserId> = shares.standing().map(|share| share.account).collect();
    accounts.sort_unstable();
    accounts.dedup();
    notes::keep_accounts(&node.home, &accounts)
}

/// Ask the machines of the account called `name`, for a week, whether it
/// shares something with this one.
///
/// # Errors
///
/// If nobody has that name.
pub fn look_at(node: &Node, name: &str, now: u64) -> Result<String, Failure> {
    let name = name.trim();
    let account = coordinator::find_member(node, name)?.0;
    notes::ask(&node.home, account, now)?;
    chosen(node)?;
    Ok(format!(
        "{name}'s machines are asked at the next rounds. What they share with you shows here, to accept or refuse."
    ))
}

/// The offers not answered yet.
fn offers(node: &Node, shares: &Shares) -> Vec<Offer> {
    let mut offers = Notes::load(&node.home).offers;
    for told in offered::told(node, itsanas_discover::now_unix()) {
        if offers.iter().all(|offer| offer.share != told.share) {
            offers.push(told);
        }
    }
    offers.retain(|offer| shares.get(offer.share).is_none());
    offers
}

/// The one of `ids` that `typed` begins.
fn meant(typed: &str, ids: impl Iterator<Item = ShareId>) -> Result<ShareId, Failure> {
    let typed = typed.trim().to_ascii_lowercase();
    let mut found = ids.filter(|id| !typed.is_empty() && id.to_string().starts_with(&typed));
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => Err(usage(format!(
            "no share {typed:?}: `itsanas share` lists them"
        ))),
        _ => Err(usage(format!("{typed:?} is the start of several shares"))),
    }
}

/// Take the folder offered as `id`, or refuse it, for good.
///
/// # Errors
///
/// If it is not offered, or has no place here.
pub fn answer(node: &Node, id: &str, accept: bool) -> Result<String, Failure> {
    let shares = Shares::read(&node.store, &node.vault)?;
    let offers = offers(node, &shares);
    let id = meant(id, offers.iter().map(|offer| offer.share))?;
    let Some(offer) = offers.into_iter().find(|offer| offer.share == id) else {
        return Err(usage("it is not offered any more"));
    };
    if accept {
        room_for_one(&shares)?;
    }
    let folder = if accept {
        free_place(node, &shares, &offer)?
    } else {
        place_for(&offer.name, &offer.folder)
    };
    let share = Share {
        id,
        side: Side::Takes,
        account: offer.account,
        name: offer.name.clone(),
        folder,
        may_edit: offer.may_edit,
        stands: accept,
    };
    sharing::agree(&node.store, &node.vault, &share)?;
    sharing::tell_offered(&node.store, &node.vault, id, None)?;
    if accept {
        // An album deleted when it was shared before is one again.
        let folder = &share.folder;
        itsanas_store::albums::hide_folder(&node.store, &node.vault, folder, false)?;
    }
    chosen(node)?;
    Ok(if accept {
        format!(
            "Accepted: the files come from the next round, into {:?}, on all your machines.",
            share.folder
        )
    } else {
        format!(
            "Refused: nothing of {:?} was copied here, and {} is told.",
            offer.folder, offer.name
        )
    })
}

/// Where the folder of `offer` goes: where it was if the same account shared
/// it before, or a name nothing has yet.
fn free_place(node: &Node, shares: &Shares, offer: &Offer) -> Result<String, Failure> {
    let place = place_for(&offer.name, &offer.folder);
    for n in 1..100 {
        let place = match n {
            1 => place.clone(),
            n => format!("{place} ({n})"),
        };
        if shares.refuses(&place, Side::Takes).is_some() {
            continue;
        }
        let was_theirs = shares
            .iter()
            .any(|share| share.folder == place && share.account == offer.account);
        if was_theirs || !holds_files(node, &place)? {
            return Ok(place);
        }
    }
    Err(usage(format!("there is no free place for {place:?}")))
}

/// Share the folder `id` no more: both accounts keep what they have.
///
/// # Errors
///
/// If it is not shared.
pub fn stop(node: &Node, id: &str) -> Result<String, Failure> {
    let shares = Shares::read(&node.store, &node.vault)?;
    let id = meant(id, shares.standing().map(|share| share.id))?;
    let Some(share) = shares.get(id) else {
        return Err(usage("it is not shared any more"));
    };
    let ended = Share {
        stands: false,
        ..share.clone()
    };
    sharing::agree(&node.store, &node.vault, &ended)?;
    chosen(node)?;
    Ok(format!(
        "{:?} is shared no more. You and {} each keep the files you have; what one changes from now on stays with them.",
        share.folder, share.name
    ))
}

/// Say yes to the many deletes that wait in the share `id`: the `count` a
/// person was shown, or those noted.
///
/// # Errors
///
/// If it is not shared.
pub fn delete(node: &Node, id: &str, count: Option<u64>, now: u64) -> Result<String, Failure> {
    let shares = Shares::read(&node.store, &node.vault)?;
    let id = meant(id, shares.standing().map(|share| share.id))?;
    let noted = || Notes::load(&node.home).states.get(&id).map(|s| s.deletes);
    let count = count.or_else(noted).unwrap_or(0);
    notes::allow_deletes(&node.home, id, count, now)?;
    chosen(node)?;
    Ok(format!(
        "The {count} files deleted on their side go to your trash at the next round, where they wait as any file you delete. If more are deleted by then, you are asked again."
    ))
}

/// Every share and offer, for the page and `--json`.
///
/// # Errors
///
/// If the store or the vault cannot be read.
pub fn to_json(node: &Node) -> Result<Value, Failure> {
    let shares = Shares::read(&node.store, &node.vault)?;
    let notes = Notes::load(&node.home);
    let shown = |share: &Share| {
        let state = notes.states.get(&share.id).cloned().unwrap_or_default();
        json!({
            "id": share.id.to_string(),
            "gives": share.side == Side::Gives,
            "name": share.name,
            "folder": share.folder,
            "code": share.account.short(),
            "may_edit": share.may_edit,
            "state": word_of(&state),
            "met": state.met,
            "deletes": state.deletes,
            "no_room": state.no_room.as_ref().map(|(path, _)| path),
            "no_room_bytes": state.no_room.as_ref().map_or(0, |(_, size)| *size),
            "unheld": state.unheld,
            "absent": state.absent,
        })
    };
    let offered = |offer: Offer| {
        json!({
            "id": offer.share.to_string(),
            "name": offer.name,
            "code": offer.account.short(),
            "folder": offer.folder,
            "may_edit": offer.may_edit,
        })
    };
    Ok(json!({
        "code": node.store.owner().short(),
        "shares": shares.standing().map(shown).collect::<Vec<_>>(),
        "offers": offers(node, &shares).into_iter().map(offered).collect::<Vec<_>>(),
    }))
}

/// How a share stands on this machine, in a word the page translates.
const fn word_of(state: &State) -> &'static str {
    if state.older > 0 {
        "older"
    } else if state.met == 0 {
        "waiting"
    } else if state.deletes > 0 {
        "deletes"
    } else if state.no_room.is_some() {
        "no_room"
    } else if state.whole {
        "whole"
    } else {
        "coming"
    }
}

/// What the status says first: folders that wait for an answer or a yes.
pub(crate) fn status_lines(node: &Node) -> String {
    let mut out = String::new();
    let Ok(shares) = Shares::read(&node.store, &node.vault) else {
        return out;
    };
    for offer in offers(node, &shares) {
        let _ = writeln!(
            out,
            "{} shares the folder {:?} with you: accept or refuse it in Settings, or with `itsanas share`",
            offer.name, offer.folder
        );
    }
    let notes = Notes::load(&node.home);
    for share in shares.standing() {
        let Some(state) = notes.states.get(&share.id) else {
            continue;
        };
        if state.deletes > 0 {
            let _ = writeln!(
                out,
                "{} deleted {} files of {:?} at once: they are kept here until you say yes, in Settings",
                share.name, state.deletes, share.folder
            );
        } else if let Some((path, size)) = &state.no_room {
            let _ = writeln!(
                out,
                "{:?}, shared by {}, waits for room: {path:?} is {}",
                share.folder,
                share.name,
                itsanas_node::config::format_size(*size)
            );
        }
    }
    out
}

/// The machines of the accounts something is shared with, for a round to dial.
pub(crate) fn machines(node: &Node) -> Vec<(DeviceId, String)> {
    let accounts = notes::accounts(&node.home, itsanas_discover::now_unix());
    crate::rooms::machines_of(node, &accounts)
}

/// Whose the machine at the other end is, when something may be shared with
/// that account: by its claim, confirmed by the coordinator. A machine too old
/// for shared folders is noted and is nobody's.
fn account_of(node: &Node, client: &mut PeerClient) -> Option<UserId> {
    let now = itsanas_discover::now_unix();
    let accounts = notes::accounts(&node.home, now);
    if accounts.is_empty() {
        return None;
    }
    let bytes = client.present_claim(node.claim_bytes(now)).ok()??;
    let signed: SignedClaim = postcard::from_bytes(&bytes).ok()?;
    let (device, account) = (client.peer_device(), signed.claim.owner);
    if signed.claim.device != device || !accounts.contains(&account) {
        return None;
    }
    let book = crate::daemon::claim_book(node);
    book.take(device, &bytes, &node.vault).ok()?;
    let confirmed = || itsanas_net::Owners::confirmed_again(book, device) == Some(account);
    if !confirmed() {
        let verdict: Verdict = coordinator::asker(node)(&signed);
        book.note(device, verdict);
    }
    if !confirmed() {
        return None;
    }
    if !client.knows_shared_folders() {
        let _ = node.note_older(account, now);
        return None;
    }
    Some(account)
}

/// Exchange with the machine at the other end what each account changed in the
/// folders they share: this side takes, then lets the other. One session of
/// [`TURN`] each way at most; what is left goes on in a round soon.
pub(crate) fn exchange(node: &Node, peer: &str, client: &mut PeerClient) {
    if client.is_broken() {
        return;
    }
    let Some(account) = account_of(node, client) else {
        return;
    };
    let named = |name: &str| {
        coordinator::find_member(node, name)
            .ok()
            .map(|found| found.0)
    };
    let Ok(mut line) = client.about_shared() else {
        return;
    };
    let report = node.take_shared(account, &mut line, &Limits::now(&named));
    drop(line);
    for said in &report.said {
        println!("{peer}: {said}");
    }
    if report.files > 0 || report.deleted > 0 {
        println!(
            "{peer}: shared folders: {} files received, {} deleted",
            report.files, report.deleted
        );
    }
    if report.changed() || (report.goes_on() && !client.is_broken()) {
        crate::daemon::note_written(node);
    }
    if !client.is_broken() {
        // Refused, or cut: the other side takes at another session.
        let _ = client.give_turn(node, account, Instant::now() + TURN);
    }
}

/// `itsanas share`, by the daemon while one holds the store.
pub(crate) fn command(
    home: &Path,
    action: Option<&ShareAction>,
    as_json: bool,
) -> crate::error::Result<()> {
    let refused = |failure: Failure| crate::error::CliError::Usage(failure.message());
    let save = |form: &[(&str, &str)]| Ask::new("shared.save", form);
    let ask = match action {
        None => Ask::new("shared", &[]),
        Some(ShareAction::Give {
            folder,
            with,
            read_only,
        }) => save(&[
            ("action", "give"),
            ("folder", folder),
            ("name", with),
            ("rights", if *read_only { "read" } else { "edit" }),
        ]),
        Some(ShareAction::Album {
            name,
            with,
            can_add,
        }) => save(&[
            ("action", "album"),
            ("album", name),
            ("name", with),
            ("can_add", if *can_add { "true" } else { "false" }),
        ]),
        Some(ShareAction::Files { paths, with, name }) => save(&[
            ("action", "files"),
            ("paths", &paths.join("\n")),
            ("name", with),
            ("title", name.as_deref().unwrap_or_default()),
        ]),
        Some(ShareAction::From { name }) => save(&[("action", "from"), ("name", name)]),
        Some(ShareAction::Accept { id }) => save(&[("action", "accept"), ("id", id)]),
        Some(ShareAction::Refuse { id }) => save(&[("action", "refuse"), ("id", id)]),
        Some(ShareAction::Stop { id }) => save(&[("action", "stop"), ("id", id)]),
        Some(ShareAction::Delete { id }) => save(&[("action", "delete"), ("id", id)]),
    };
    let answered = match crate::desk::ask(home, &ask) {
        Some(answer) => answer,
        None => ask.on(&mut crate::opening::open(home)?),
    };
    let answered = answered.map_err(refused)?;
    if as_json {
        println!("{answered}");
        return Ok(());
    }
    let shown: Value = serde_json::from_str(&answered)
        .map_err(|error| crate::error::CliError::Usage(error.to_string()))?;
    print!("{}", render(&shown));
    Ok(())
}

fn render(shown: &Value) -> String {
    let mut out = String::new();
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let rows = |key: &str| shown[key].as_array().cloned().unwrap_or_default();
    let short = |row: &Value| text(row, "id").chars().take(8).collect::<String>();
    if let Some(said) = shown["said"].as_str().filter(|said| !said.is_empty()) {
        let _ = writeln!(out, "{said}\n");
    }
    for row in rows("offers") {
        let _ = writeln!(
            out,
            "{} wants to share {:?} with you, {}. `itsanas share accept {}`, or `refuse`",
            text(&row, "name"),
            text(&row, "folder"),
            rights(&row),
            short(&row)
        );
    }
    let shares = rows("shares");
    for row in &shares {
        let state = match row["state"].as_str() {
            Some("older") => {
                "waits: their ITSaNAS is older and must be updated; your files stay as they are"
                    .to_owned()
            }
            Some("waiting") if row["gives"] == true => {
                "waits for them to accept, or for one of their machines to be on".to_owned()
            }
            Some("waiting") => "waits for one of their machines to be on".to_owned(),
            Some("deletes") => format!(
                "{} files deleted there at once wait for your yes: `itsanas share delete {}`",
                row["deletes"],
                short(row)
            ),
            Some("no_room") => format!("no room for {:?}", text(row, "no_room")),
            // What they received is theirs to say.
            Some("whole") if row["gives"] == true => {
                "accepted: each of their machines takes what is new when it meets one of yours"
                    .to_owned()
            }
            Some("whole") => "up to date".to_owned(),
            _ => match row["absent"].as_u64() {
                None | Some(0) => "on its way".to_owned(),
                Some(count) => format!(
                    "on its way: {count} files were not on their machine met last, and come from one that has them"
                ),
            },
        };
        let _ = writeln!(
            out,
            "{}  {:?} {} {}, {}: {state}",
            short(row),
            text(row, "folder"),
            if row["gives"] == true {
                "given to"
            } else {
                "from"
            },
            text(row, "name"),
            rights(row)
        );
        if let Some(count) = row["unheld"].as_u64().filter(|count| *count > 0) {
            let _ = writeln!(
                out,
                "          {count} files there have a name this account cannot hold"
            );
        }
    }
    if shares.is_empty() {
        let _ = writeln!(out, "no folder is shared");
    }
    out
}

fn rights(row: &Value) -> &'static str {
    if row["may_edit"] == true {
        "to change"
    } else {
        "to read only"
    }
}

#[cfg(test)]
mod tests;
