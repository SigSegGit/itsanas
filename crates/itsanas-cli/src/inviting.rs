//! Inviting somebody with room, in one link (`itsanas invite`, "Invite
//! somebody" in Settings), and taking an invitation: setup's first question,
//! and Settings for an account that exists. What is kept of both is in
//! [`itsanas_store::promises`], what the text says in
//! [`itsanas_node::invited::text`].

use std::fmt::Write as _;
use std::io::IsTerminal as _;
use std::path::Path;

use itsanas_crypto::UserId;
use itsanas_node::config::{Config, format_size, parse_size};
use itsanas_node::coordinator;
use itsanas_node::invited::{self, Invitation, Promised, Waits};
use itsanas_store::promises::{self, MAX_TO_SHOW, MAX_WAITING, Promise, ToShow};
use itsanas_store::rooms::{self, MAX_FROM, Rooms, Source};
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

const DAY: u64 = 24 * 60 * 60;
/// How long an invitation can be used, unless told.
const DAYS: u64 = 7;
/// Longest a person may give one.
const MOST_DAYS: u64 = 365;
/// Where somebody who has nothing yet gets ITSaNAS.
const RELEASES: &str = "https://github.com/SigSegGit/itsanas/releases/latest";
const GET: &str =
    "curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/get.sh | sh";

/// An invitation to another network, in the app of a phone.
const ELSEWHERE_APP: &str =
    "This invitation is for another network than the one this app joins. Nothing was changed.";

fn usage(what: impl Into<String>) -> Failure {
    Failure::Usage(what.into())
}

/// `itsanas invite`.
#[derive(Debug, clap::Args)]
pub(crate) struct InviteArgs {
    /// How many accounts it may admit. One unless you say otherwise.
    #[arg(long, default_value_t = 1, conflicts_with = "room")]
    uses: u32,
    /// How many days it stays valid.
    #[arg(long, default_value_t = DAYS)]
    days: u64,
    /// Room given to whoever uses it, on each of your machines that offers
    /// space, for example `200G`: they install ITSaNAS, open one link and have
    /// it. The first account to use it has it, and `itsanas invite --list`
    /// says which.
    #[arg(long, value_name = "SIZE")]
    room: Option<String>,
    /// Whom it is for, in your own words: only you read it.
    #[arg(long = "for", value_name = "WORD", requires = "room")]
    word: Option<String>,
    /// Show the invitations with room, waiting, used and ended.
    #[arg(long, conflicts_with_all = ["room", "back", "accept"])]
    list: bool,
    /// Take one back, by its code in the list, or end the room it gave.
    #[arg(long, value_name = "CODE", conflicts_with_all = ["room", "accept"])]
    back: Option<String>,
    /// Use an invitation somebody sent you, on the account of this machine:
    /// the whole message, between quotes, or `-` to paste it when asked, which
    /// leaves it in no history.
    #[arg(long, value_name = "TEXT", conflicts_with = "room")]
    accept: Option<String>,
}

fn drawn() -> Result<[u8; 32], Failure> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret)
        .map_err(|error| usage(format!("could not draw a secret: {error}")))?;
    Ok(secret)
}

/// An invitation to `bytes` of room for whoever uses it first within `days`,
/// `word` being whom it is for. Its text is answered here and kept nowhere.
///
/// # Errors
///
/// If no machine of the account offers space, too many invitations wait, or
/// the coordinator does not take it.
fn invite(node: &Node, bytes: u64, word: &str, days: u64, now: u64) -> Result<Value, Failure> {
    if bytes == 0 {
        return Err(usage("Type how much room to give, at least 1 GB."));
    }
    if !(1..=MOST_DAYS).contains(&days) {
        return Err(usage(format!(
            "Type a number of days, from 1 to {MOST_DAYS}."
        )));
    }
    if Node::account_pledge(&node.home, &node.config) == 0 {
        return Err(usage(
            "None of your machines offers space: offer some first, then invite.",
        ));
    }
    let waiting = promises::read(&node.store, &node.vault)?;
    if waiting.iter().filter(|one| one.waits(now)).count() >= MAX_WAITING {
        return Err(usage(format!(
            "{MAX_WAITING} invitations wait already: take one back first."
        )));
    }
    let until = now.saturating_add(days * DAY);
    let (address, device) = coordinator::to_join(node)?;
    // Lodged whatever the coordinator admits: it does not say, and the text is
    // the same for both. It also says that this account is known there, which
    // the one invited checks.
    let code = coordinator::invite(node, 1, days * DAY, now)?;
    let secret = drawn()?;
    let promise = Promise {
        code: promises::code_of(&secret),
        bytes,
        until,
        made: now,
        word: word.to_owned(),
        uses: Vec::new(),
        over: false,
    };
    promises::offer(&node.store, &node.vault, &promise)?;
    crate::rooms::chosen(node)?;
    let invitation = Invitation {
        coordinator: address,
        device,
        code: Some(code),
        inviter: node.store.owner(),
        name: node.config.username.clone(),
        room: Some(Promised { secret, bytes }),
        until,
    };
    let link = invitation.link();
    Ok(json!({
        "id": hex(&promise.code),
        "link": link,
        "qr": crate::qr::svg(&link),
        "name": node.config.username,
        "bytes": bytes,
        "until": until,
        "install": RELEASES,
        "command": GET,
    }))
}

fn hex(code: &[u8; 32]) -> String {
    coordinator::encode_secret(code)
}

/// The invitations, and what of the account's space is given already.
///
/// # Errors
///
/// If the store or the vault cannot be read.
fn to_json(node: &Node, now: u64) -> Result<Value, Failure> {
    let rows: Vec<Value> = promises::read(&node.store, &node.vault)?
        .iter()
        .map(|one| {
            let state = match (one.joined(), one.over) {
                (Some(_), _) => "joined",
                (None, true) => "back",
                (None, false) if one.waits(now) => "waiting",
                (None, false) => "late",
            };
            let used = one.uses.first();
            json!({
                "id": hex(&one.code),
                "word": one.word,
                "bytes": one.bytes,
                "until": one.until,
                "state": state,
                "name": used.map(|used| used.name.clone()),
                "code": used.map(|used| used.account.short()),
                "at": used.map(|used| used.at),
                "others": one.uses.iter().skip(1).filter(|other| {
                    Some(other.account) != used.map(|used| used.account)
                }).map(|other| other.name.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let sum = |bytes: &mut dyn Iterator<Item = u64>| bytes.fold(0u64, u64::saturating_add);
    let given = Rooms::read(&node.store, &node.vault)?;
    let waiting = promises::read(&node.store, &node.vault)?;
    let shown = node.invitations_waiting()?;
    Ok(json!({
        "invitations": rows,
        "offered": Node::account_pledge(&node.home, &node.config),
        "given": sum(&mut given.giving().filter(|one| one.until.is_none_or(|until| until > now)).map(|one| one.bytes)),
        "promised": sum(&mut waiting.iter().filter(|one| one.waits(now)).map(|one| one.bytes)),
        "showing": shown.iter().map(|one| json!({
            "name": one.name,
            "bytes": one.bytes,
            "until": one.until,
            "older": invited::waits(&node.home, one.inviter) == Some(Waits::Older),
        })).collect::<Vec<_>>(),
    }))
}

/// How much of an invitation's code a list shows, and the least that names it.
const SHORT: usize = 8;

/// Take back the invitation `id`, or end the room it gave: its code, or the
/// start of it that the list shows. Never its place there, which the next
/// invitation takes.
fn take_back(node: &Node, id: &str, now: u64) -> Result<String, Failure> {
    let all = promises::read(&node.store, &node.vault)?;
    let id = id.trim().to_ascii_lowercase();
    let mut found = all
        .iter()
        .filter(|one| id.len() >= SHORT && hex(&one.code).starts_with(&id));
    let (Some(one), None) = (found.next(), found.next()) else {
        return Err(usage(
            "there is no such invitation: `itsanas invite --list` shows the code of each",
        ));
    };
    let said = match one.joined() {
        _ if one.over => return Err(usage("this one is over already")),
        Some(used) => format!(
            "{} is given no more room by it. What your machines already hold for them stays.",
            used.name
        ),
        None if one.waits(now) => "Taken back: it gives no room any more.".to_owned(),
        None => "It is over.".to_owned(),
    };
    promises::end(&node.store, one)?;
    crate::rooms::chosen(node)?;
    Ok(said)
}

/// Who reads an invitation: what is already chosen here.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reader<'a> {
    /// The node here, when there is one.
    pub(crate) config: Option<&'a Config>,
    /// Its account, when it is open.
    pub(crate) me: Option<UserId>,
    /// The one coordinator a phone's app joins, and its device.
    pub(crate) only: Option<&'a (String, Option<String>)>,
}

impl<'a> Reader<'a> {
    fn of(node: &'a Node) -> Self {
        Self {
            config: Some(&node.config),
            me: Some(node.store.owner()),
            only: None,
        }
    }

    /// `read`, its coordinator where this reader knows it to be.
    fn placed(&self, mut read: Invitation) -> Invitation {
        if let Some((address, Some(device))) = self.only
            && *device == read.device.to_hex()
        {
            read.coordinator.clone_from(address);
            return read;
        }
        invited::placed(self.config, read)
    }

    /// Whether `read` names another network than the one used here.
    fn is_elsewhere(&self, read: &Invitation) -> bool {
        let only = self.only.is_some_and(|(address, device)| match device {
            Some(device) => *device != read.device.to_hex(),
            None => *address != read.coordinator,
        });
        let used = self.config.filter(|config| config.coordinator.is_some());
        only || used.is_some_and(|config| !invited::same_coordinator(config, read))
    }

    /// Whether the coordinator of `read`, which is not elsewhere, is one chosen
    /// here, or the one every copy of the program knows.
    fn knows(&self, read: &Invitation) -> bool {
        self.only.is_some()
            || self
                .config
                .is_some_and(|config| config.coordinator.is_some())
            || coordinator::pinned_for(&read.coordinator) == Some(read.device.to_hex().as_str())
    }
}

/// What `text` says, for a person to say yes to before anything is done. The
/// inviter's name is checked with the coordinator: `state` is `ok` when it is
/// that account's. A coordinator the reader does not use is not contacted, and
/// one nobody here knows only after a yes ([`checked`]): `state` is `unasked`,
/// or a link shown here would have this machine call whoever wrote it.
pub(crate) fn look(text: &str, reader: Reader<'_>, now: u64) -> Value {
    seen(text, reader, now, false)
}

fn seen(text: &str, reader: Reader<'_>, now: u64, yes: bool) -> Value {
    let read = match Invitation::read(text) {
        Ok(read) => reader.placed(read),
        Err(why) => return json!({ "state": "unread", "why": why.to_string() }),
    };
    let state = if reader.me == Some(read.inviter) {
        "own"
    } else if read.until <= now {
        "late"
    } else if reader.is_elsewhere(&read) {
        "elsewhere"
    } else if !yes && !reader.knows(&read) {
        "unasked"
    } else {
        match invited::inviter_is_known(&read) {
            Ok(true) => "ok",
            Ok(false) => "stranger",
            Err(_) => "offline",
        }
    };
    json!({
        "state": state,
        "name": read.name,
        "bytes": read.room.as_ref().map(|room| room.bytes),
        "until": read.until,
        "coordinator": read.coordinator,
        "official": coordinator::pinned_for(&read.coordinator) == Some(read.device.to_hex().as_str()),
    })
}

/// Why an invitation in the state [`look`] says is not used, in a sentence.
fn refusal(state: &str, seen: &Value) -> Option<String> {
    let name = seen["name"].as_str().unwrap_or_default();
    Some(match state {
        "ok" | "unasked" => return None,
        "own" => "This is an invitation of your own account: send it to somebody else.".to_owned(),
        "late" => "This invitation is over: ask for another.".to_owned(),
        "elsewhere" => "This invitation is for another network than the one this account is on. Nothing was changed.".to_owned(),
        "stranger" => format!("The network does not know {name} as the one who made this invitation. Nothing was changed."),
        "offline" => "The network of this invitation cannot be asked who made it. Try again in a moment.".to_owned(),
        _ => seen["why"].as_str().unwrap_or("This invitation cannot be read.").to_owned(),
    })
}

/// Whether `text` leads to the one network a phone's app joins, asking nobody.
///
/// # Errors
///
/// If it cannot be read, or leads elsewhere.
pub(crate) fn is_for(text: &str, only: Option<&(String, Option<String>)>) -> Result<(), Failure> {
    let read = Invitation::read(text).map_err(|why| usage(why.to_string()))?;
    let reader = Reader {
        only,
        ..Reader::default()
    };
    if reader.is_elsewhere(&read) {
        return Err(usage(ELSEWHERE_APP));
    }
    Ok(())
}

/// What `text` says, in one sentence for a terminal.
///
/// # Errors
///
/// Why it is not to be used.
pub(crate) fn told(text: &str, now: u64) -> Result<String, Failure> {
    let seen = look(text, Reader::default(), now);
    if let Some(why) = refusal(seen["state"].as_str().unwrap_or_default(), &seen) {
        return Err(usage(why));
    }
    let name = seen["name"].as_str().unwrap_or_default();
    let mut said = match seen["bytes"].as_u64() {
        Some(bytes) => format!(
            "{name} invites you, and gives you {} on their machines for your copies.",
            format_size(bytes)
        ),
        None => format!("{name} invites you."),
    };
    if seen["official"] != true {
        let _ = write!(
            said,
            " Their network is {}, not the usual one: go on only if you know {name}.",
            seen["coordinator"].as_str().unwrap_or_default()
        );
    }
    if seen["state"] == "unasked" {
        said.push_str(" It is asked who made this invitation once you say yes.");
    }
    Ok(said)
}

/// `text`, checked with its coordinator, or why it is not to be used.
pub(crate) fn checked(text: &str, reader: Reader<'_>, now: u64) -> Result<Invitation, Failure> {
    let seen = seen(text, reader, now, true);
    if let Some(why) = refusal(seen["state"].as_str().unwrap_or_default(), &seen) {
        return Err(usage(why));
    }
    Invitation::read(text)
        .map(|read| reader.placed(read))
        .map_err(|why| usage(why.to_string()))
}

/// Take room from the inviter and keep the secret to be shown to its machines.
/// Done twice, it is done once.
pub(crate) fn keep(node: &Node, invitation: &Invitation) -> Result<(), Failure> {
    if invitation.inviter == node.store.owner() {
        return Err(usage(refusal("own", &Value::Null).unwrap_or_default()));
    }
    let rooms = Rooms::read(&node.store, &node.vault)?;
    let taking = rooms
        .taking()
        .any(|from| from.account == invitation.inviter);
    let shown = node.invitations_waiting()?;
    if !taking && rooms.taking().count() >= MAX_FROM || shown.len() >= MAX_TO_SHOW {
        return Err(usage(format!(
            "room is taken from {MAX_FROM} accounts at most: leave one first"
        )));
    }
    if let Some(room) = &invitation.room {
        promises::keep(
            &node.store,
            &ToShow {
                inviter: invitation.inviter,
                secret: room.secret,
                until: invitation.until,
                bytes: room.bytes,
                name: invitation.name.clone(),
            },
        )?;
        if !taking {
            let source = Source {
                account: invitation.inviter,
                name: invitation.name.clone(),
                left: false,
            };
            rooms::take_from(&node.store, &node.vault, &source)?;
        }
    }
    crate::rooms::chosen(node)
}

fn accept(node: &Node, text: &str, now: u64) -> Result<String, Failure> {
    let read = checked(text, Reader::of(node), now)?;
    if read.room.is_none() {
        return Err(usage(
            "This invitation gives no room, and this account is a member already.",
        ));
    }
    keep(node, &read)?;
    Ok(format!(
        "{} gives you room: your machines keep copies there once one of theirs answered.",
        read.name
    ))
}

/// What the page and the terminal ask of the node: `invitations`,
/// `invitations.save` and `invited`.
pub(crate) fn answer(node: &Node, ask: &Ask, now: u64) -> crate::failure::Answer {
    let field = |key: &str| ask.field(key).map(str::trim).unwrap_or_default();
    if ask.what() == "invited" {
        return Ok(look(field("text"), Reader::of(node), now).to_string());
    }
    let (mut said, mut made) = (String::new(), Value::Null);
    if ask.what() == "invitations.save" {
        match field("action") {
            "new" => {
                let bytes = match field("bytes") {
                    "" => ask.gigabytes("gb")?.unwrap_or(0),
                    bytes => bytes.parse().unwrap_or(0),
                };
                let days = match field("days") {
                    "" => DAYS,
                    days => days
                        .parse()
                        .map_err(|_| usage("Type a whole number of days."))?,
                };
                made = invite(node, bytes, field("word"), days, now)?;
            }
            "back" => said = take_back(node, field("id"), now)?,
            "accept" => said = accept(node, field("text"), now)?,
            _ => return Err(usage("the action is new, back or accept")),
        }
    }
    let mut shown = to_json(node, now)?;
    shown["said"] = said.into();
    shown["made"] = made;
    Ok(shown.to_string())
}

/// `itsanas invite`, by the daemon while one holds the store.
pub(crate) fn command(home: &Path, args: &InviteArgs) -> crate::error::Result<()> {
    let days = args.days.to_string();
    let ask = if let Some(room) = &args.room {
        let bytes = parse_size(room)?.to_string();
        let word = args.word.as_deref().unwrap_or_default();
        let form = [
            ("action", "new"),
            ("bytes", &*bytes),
            ("word", word),
            ("days", &*days),
        ];
        Ask::new("invitations.save", &form)
    } else if let Some(id) = &args.back {
        Ask::new("invitations.save", &[("action", "back"), ("id", id)])
    } else if let Some(text) = &args.accept {
        let text = crate::setup::answers::pasted(text)?;
        Ask::new("invitations.save", &[("action", "accept"), ("text", &text)])
    } else if args.list {
        Ask::new("invitations", &[])
    } else {
        return crate::registration::invite(home, args.uses, args.days);
    };
    let shown = crate::desk::shown(home, &ask)?;
    if let Some(link) = shown["made"]["link"].as_str() {
        print!("{}", message(&shown["made"], link));
        return Ok(());
    }
    print!("{}", render(&shown));
    Ok(())
}

fn size(value: &Value) -> String {
    format_size(value.as_u64().unwrap_or(0))
}

fn message(made: &Value, link: &str) -> String {
    let name = made["name"].as_str().unwrap_or_default();
    let mut out = String::new();
    if std::io::stdout().is_terminal()
        && let Some(code) = crate::qr::terminal(link)
    {
        let _ = writeln!(out, "{code}");
    }
    let _ = writeln!(
        out,
        concat!(
            "Send this message, to one person:\n\n",
            "{} invites you to ITSaNAS, with {} of room on their machines for your copies. ",
            "Install it: on Windows and Android from {} , on a Mac or Linux with\n",
            "  {}\n",
            "Then choose \"I was invited\" and paste this whole message.\n\n",
            "{}\n\n",
            "It is shown once and kept nowhere. The first account to use it has the room: ",
            "`itsanas invite --list` says which, `itsanas invite --back {}` ends it."
        ),
        name,
        size(&made["bytes"]),
        RELEASES,
        GET,
        link,
        made["id"]
            .as_str()
            .and_then(|id| id.get(..SHORT))
            .unwrap_or("CODE")
    );
    out
}

fn render(shown: &Value) -> String {
    let mut out = String::new();
    if let Some(said) = shown["said"].as_str().filter(|said| !said.is_empty()) {
        let _ = writeln!(out, "{said}\n");
    }
    let rows = |key: &str| shown[key].as_array().cloned().unwrap_or_default();
    let _ = writeln!(
        out,
        "your machines offer {}, {} of room is given on each and {} is promised",
        size(&shown["offered"]),
        size(&shown["given"]),
        size(&shown["promised"])
    );
    for row in rows("invitations") {
        let state = match row["state"].as_str() {
            Some("joined") => format!(
                "joined as {} (account {})",
                row["name"].as_str().unwrap_or_default(),
                row["code"].as_str().unwrap_or_default()
            ),
            Some("waiting") => "waiting".to_owned(),
            Some("back") => "ended".to_owned(),
            _ => "nobody used it in time".to_owned(),
        };
        let word = row["word"].as_str().unwrap_or_default();
        let _ = writeln!(
            out,
            "  {}  {}  {word}  {state}",
            row["id"]
                .as_str()
                .and_then(|id| id.get(..SHORT))
                .unwrap_or_default(),
            size(&row["bytes"])
        );
    }
    for row in rows("showing") {
        let why = if row["older"] == true {
            "their machine runs an older ITSaNAS"
        } else {
            "one of their machines must be on and answer"
        };
        let name = row["name"].as_str().unwrap_or_default();
        let _ = writeln!(
            out,
            "  {name} gives you {}: waiting, {why}",
            size(&row["bytes"])
        );
    }
    out
}

#[cfg(test)]
mod tests;
