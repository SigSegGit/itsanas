//! What can be asked of an open node, and what each does: one table, run by
//! the daemon beside its rounds and by the page where it holds the node
//! itself (a phone, a computer with no daemon).
//!
//! A change of configuration is written into the `Config` handed in, never
//! into the node: a daemon's rounds read theirs, so it keeps the file and
//! starts its run again on it, while a page that has the node alone puts it
//! in place ([`Ask::on`]).

use itsanas_node::config::{Config, Locate};
use itsanas_placement::{CopiesWhere, HostTier};
use itsanas_store::copies::{self, Copies};
use serde_json::{Value, json};

use super::Ask;
use crate::deleting::{self, Scope};
use crate::failure::{Answer, Failure};
use crate::locating;
use crate::node::Node;

pub(super) fn usage(what: &str) -> Failure {
    Failure::Usage(what.to_owned())
}

impl Ask {
    pub(crate) fn what(&self) -> &str {
        &self.what
    }

    pub(crate) fn field(&self, key: &str) -> Option<&str> {
        self.form
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn need(&self, key: &str) -> Result<&str, Failure> {
        self.field(key)
            .ok_or_else(|| Failure::Usage(format!("`{key}` is missing")))
    }

    pub(super) fn is(&self, key: &str) -> bool {
        self.field(key) == Some("true")
    }

    /// Do it on a node this process holds alone.
    pub(crate) fn on(&self, node: &mut Node) -> Answer {
        let mut config = node.config.clone();
        let done = self.answer(node, &mut config)?;
        if config != node.config {
            node.config = config;
            node.save_config()?;
        }
        Ok(done)
    }

    #[cfg(test)]
    pub(crate) fn answer_for_tests(&self, node: &Node, config: &mut Config) -> Answer {
        self.answer(node, config)
    }

    /// Answer what changes nothing a round looks at ([`Ask::changes`]) on a
    /// node others use too: the round goes on beside it.
    pub(crate) fn look(&self, node: &Node) -> Answer {
        self.answer(node, &mut node.config.clone())
    }

    /// Do it on `node`, a change of configuration going into `config`, which
    /// is not to be kept when this is refused.
    pub(super) fn answer(&self, node: &Node, config: &mut Config) -> Answer {
        let _listing = node.store.hold_listing();
        if let Some(answer) = self.photos(node) {
            return answer;
        }
        if let Some(answer) = self.private(node) {
            return answer;
        }
        let now = itsanas_discover::now_unix();
        match self.what.as_str() {
            "places" => {}
            "places.save" => self.save_places(node, config)?,
            "places.ask" => {
                locating::ask::ask(node, self.need("device")?)?;
            }
            "name" => locating::name(node, self.need("device")?, self.need("name")?)?,
            "devices" => return Ok(crate::devices::list(node)?.to_string()),
            "withdraw" => {
                return Ok(crate::devices::withdraw(node, self.need("device")?, now)?.to_string());
            }
            "holdings" => {
                return Ok(crate::holdings::holdings(node, now)?.to_json().to_string());
            }
            "machines" => return Ok(crate::machines::to_json(node, now)?.to_string()),
            "tend.save" => return self.save_tending(node, config, now),
            "tend.save.wish" => {
                crate::tending::obey(node, config, now)?;
                return Ok("{}".to_owned());
            }
            "rooms" => return Ok(crate::rooms::to_json(node, now)?.to_string()),
            "rooms.save" => return self.save_rooms(node, now),
            "invitations" | "invitations.save" | "invited" => {
                return crate::inviting::answer(node, self, now);
            }
            "market" => return Ok(crate::market::to_json(node, now)?.to_string()),
            "market.save" => return self.save_market(node, now),
            "shared" => return Ok(crate::sharing::to_json(node)?.to_string()),
            "email" | "email.set" | "email.confirm" | "email.remove" => {
                let typed = self.field("typed").unwrap_or_default();
                return crate::email::answer(node, &self.what, typed, self.is("said"));
            }
            "shared.save" => return self.save_shared(node, now),
            "duplicates" => {
                return Ok(crate::duplicates::shown(node)?.to_string());
            }
            "duplicates.remove" => return self.remove_duplicates(node),
            "proof" | "proof.go" => {
                return Ok(crate::proof::answer(node, self.what == "proof.go")?.to_string());
            }
            "activity" => {
                let days = self.field("days").and_then(|days| days.parse().ok());
                let folder = self.field("folder").unwrap_or("");
                let shown = crate::activity::to_json(
                    node,
                    folder,
                    days.unwrap_or(7),
                    self.utc_offset(),
                    now,
                )?;
                return Ok(shown.to_string());
            }
            "sizes" | "sizes.remove" => {
                let gone = self.what.ends_with(".remove").then(|| self.need("path"));
                let folder = self.field("folder").unwrap_or("");
                return Ok(crate::sizes::answer(node, folder, gone.transpose()?)?.to_string());
            }
            "always" | "always.set" => return self.always(node),
            "rewind" | "rewind.go" => return self.rewind(node, now),
            "files" => return crate::freeing::files(node, self.field("find").unwrap_or("")),
            "files.change" => return self.change_file(node),
            "copies" => return Ok(copies_json(node, config)),
            "copies.save" => return self.save_copies(node, config),
            "peers" => return Ok(peers_json(config, "")),
            "peers.change" => {
                let address = self.need("address")?;
                let said = match self.field("action") {
                    Some("add") => crate::add_peer(config, address)?,
                    Some("forget") => crate::forget_peer(config, address),
                    _ => return Err(usage("the action is add or forget")),
                };
                return Ok(peers_json(config, &said));
            }
            "machine.save" => return self.save_machine(node, config),
            "hosting.save" => return self.save_hosting(node, config),
            "keep" => return self.save_keep(node, config),
            "terminal" => return crate::terminal::answer(node, config, self.need("words")?),
            "file" => {
                let job = self.job().ok_or_else(|| usage(super::UNKNOWN))?;
                return crate::files::file_text(node, &job).map_err(Failure::Usage);
            }
            _ => return self.deletion(node),
        }
        // As just chosen: the run that reads it starts in a moment.
        Ok(locating::list_as(node, config)?.to_string())
    }

    /// Everything is checked before anything is done: a refused form moves no
    /// position.
    fn save_places(&self, node: &Node, config: &mut Config) -> Result<(), Failure> {
        let before = config.locate;
        let mut next = config.clone();
        if let Some(choice) = self.field("choice") {
            next.locate = Locate::parse(choice)
                .ok_or_else(|| usage("that is not one of the choices offered"))?;
        }
        if let Some(answer) = self.field("answer") {
            next.answer_locate = answer == "on";
            if next.answer_locate && next.locate == Locate::Off {
                return Err(usage(locating::ask::CHOOSE_FIRST));
            }
        }
        let point = match (self.field("lat"), self.field("lon")) {
            (Some(lat), Some(lon)) => match (lat.parse(), lon.parse()) {
                (Ok(lat), Ok(lon)) => Some((lat, lon)),
                _ => return Err(usage("a latitude and a longitude, in degrees")),
            },
            _ => None,
        };
        if let Some((lat, lon)) = point {
            locating::write(node, next.locate, lat, lon)?;
        } else if self.field("by") == Some("system") {
            node.place_typed(None)?;
        }
        if self.field("choice").is_some() {
            node.place_follows(before, next.locate)?;
        }
        *config = next;
        Ok(())
    }

    /// What is always here, once `path` is one of them or, `off`, no longer.
    fn always(&self, node: &Node) -> Answer {
        let said = if self.what == "always.set" {
            Some(crate::always::set(
                node,
                self.need("path")?,
                !self.is("off"),
            )?)
        } else {
            None
        };
        let mut shown = crate::always::to_json(node)?;
        shown["said"] = said.into();
        Ok(shown.to_string())
    }

    /// What changed since `at` in `folder`, or (`rewind.go`) the next stretch of
    /// putting it back: the page asks again until nothing is left to do.
    fn rewind(&self, node: &Node, now: u64) -> Answer {
        let folder = self.field("folder").unwrap_or("");
        let at = self.need("at")?.parse().ok().filter(|at| *at < now);
        let at = at.ok_or_else(|| usage("Choose a moment in the past."))?;
        let by = self.field("by").unwrap_or("");
        let wanted = crate::rewind::Wanted { folder, at, by };
        if self.what == "rewind" {
            return Ok(crate::rewind::to_json(node, wanted)?.to_string());
        }
        Ok(crate::rewind::go(node, wanted, self.is("added"))?.to_string())
    }

    /// The copies of one file (`keep`, its path), the shots of one burst
    /// (`burst`), all of both (`everything`), or the copies of every photo,
    /// film and recording into the account's trash, the list being the one shown; then
    /// the list as it now stands.
    fn remove_duplicates(&self, node: &Node) -> Answer {
        use crate::duplicates::{Which, remove, remove_burst, remove_everything, shown};
        let stamp = self.need("stamp")?;
        let done = if self.is("everything") {
            remove_everything(node, Some(stamp))?
        } else if let Some(kept) = self.field("burst") {
            remove_burst(node, kept, self.need("paths")?)?
        } else {
            match self.field("keep") {
                Some(kept) => remove(node, Which::Of(kept), Some(self.need("paths")?))?,
                None => remove(node, Which::Media, Some(stamp))?,
            }
        };
        let mut shown = shown(node)?;
        shown["removed"] = json!({
            "copies": done.copies,
            "bytes": done.bytes,
            "days": done.days,
            "left": done.left,
        });
        Ok(shown.to_string())
    }

    /// Free a file of the synced folder here, keep it again, delete it
    /// everywhere, bring back a version or rename it; then the list as it
    /// now stands.
    fn change_file(&self, node: &Node) -> Answer {
        let path = self.need("path")?;
        let parsed = |text: &str| {
            serde_json::from_str::<Value>(text).map_err(|error| usage(&error.to_string()))
        };
        let mut versions = None;
        let said = match self.need("action")? {
            "keep" => crate::freeing::keep(node, path)?,
            "everywhere" => crate::freeing::delete_everywhere(node, path)?,
            // The versions of one file, newest first, beside the list: the page
            // shows them under it, each with Bring back (§8 15).
            "versions" => {
                versions = Some(parsed(&crate::phone::versions_of(node, path)?)?);
                String::new()
            }
            "restore" => {
                crate::phone::bring_back(node, path, self.need("id")?)?;
                format!("{path} is that version again, on every machine")
            }
            "rename" => {
                let to = self.need("to")?;
                crate::phone::rename(node, path, to)?;
                format!("{path} is now {to}, on every machine")
            }
            "free" => crate::freeing::free(node, path)?,
            _ => return Err(usage("no such action on a file")),
        };
        let mut listed = parsed(&crate::freeing::files(
            node,
            self.field("find").unwrap_or(""),
        )?)?;
        listed["said"] = said.into();
        if let Some(versions) = versions {
            listed["versions"] = json!({ "path": path, "list": versions["versions"] });
        }
        Ok(listed.to_string())
    }

    /// Give, take or leave room, then both sides as they now stand.
    fn save_market(&self, node: &Node, now: u64) -> Answer {
        let word = |key| self.field(key).map_or("", str::trim);
        let number = |key| match word(key) {
            "" => Ok(None),
            typed => typed
                .parse::<u64>()
                .map(Some)
                .map_err(|_| usage("Type a whole number.")),
        };
        let bytes = match number("bytes")? {
            // The page speaks of gigabytes as disks do.
            None => number("gb")?.map(|gb| gb.saturating_mul(1_000_000_000)),
            bytes => bytes,
        };
        let wish = crate::market::Wish {
            action: self.need("action")?,
            id: word("id"),
            bytes,
            amount: word("amount"),
            time: number("time")?,
            hours: number("hours")?,
            there: number("there")?.map(|there| u16::try_from(there).unwrap_or(u16::MAX)),
            copies: number("copies")?.map(|copies| u8::try_from(copies).unwrap_or(u8::MAX)),
            renews: matches!(word("renews"), "true" | "on" | "yes"),
            sure: word("sure") == "true",
            currency: word("currency"),
        };
        Ok(crate::market::change(node, &wish, now)?.to_string())
    }

    fn save_rooms(&self, node: &Node, now: u64) -> Answer {
        let name = self.need("name")?;
        let said = match self.need("action")? {
            "give" => {
                let bytes = match self.field("bytes") {
                    Some(bytes) => bytes.parse().ok(),
                    None => self.gigabytes("gb")?,
                }
                .ok_or_else(|| usage("Type a whole number of GB."))?;
                let days = match self.field("days").map(str::trim) {
                    None | Some("") => None,
                    Some(days) => Some(
                        days.parse()
                            .map_err(|_| usage("Type a whole number of days."))?,
                    ),
                };
                let price = match self.field("credits").map(str::trim) {
                    None | Some("") => self
                        .field("price")
                        .and_then(|price| price.parse().ok())
                        .unwrap_or(0),
                    Some(typed) => crate::rooms::parse_credits(&typed.replace(',', "."))
                        .ok_or_else(|| usage("Type a price as a number, 2 or 2.5."))?,
                };
                crate::rooms::give(node, name, bytes, days, price, now)?
            }
            "from" => crate::rooms::take_from(node, name)?,
            "leave" => crate::rooms::leave(node, name)?,
            _ => return Err(usage("the action is give, from or leave")),
        };
        let mut shown = crate::rooms::to_json(node, now)?;
        shown["said"] = said.into();
        Ok(shown.to_string())
    }

    /// Share a folder, answer an offer or end a share, then all of them.
    fn save_shared(&self, node: &Node, now: u64) -> Answer {
        let id = || self.need("id");
        let said = match self.need("action")? {
            "give" => {
                let may_edit = match self.need("rights")? {
                    "edit" => true,
                    "read" => false,
                    _ => return Err(usage("the rights are edit or read")),
                };
                crate::sharing::give(node, self.need("folder")?, self.need("name")?, may_edit)?
            }
            "album" => {
                let album = self.need("album")?;
                crate::sharing::albums::share(node, album, self.need("name")?, self.is("can_add"))?
            }
            "files" => {
                let title = self.field("title").unwrap_or("");
                crate::sharing::albums::send(node, &self.paths(), self.need("name")?, title)?
            }
            "from" => crate::sharing::look_at(node, self.need("name")?, now)?,
            "accept" => crate::sharing::answer(node, id()?, true)?,
            "refuse" => crate::sharing::answer(node, id()?, false)?,
            "stop" => crate::sharing::stop(node, id()?)?,
            "delete" => {
                let count = self.need("count").ok().and_then(|n| n.parse().ok());
                crate::sharing::delete(node, id()?, count, now)?
            }
            _ => return Err(usage("that is not something a share does")),
        };
        let mut shown = crate::sharing::to_json(node)?;
        shown["said"] = said.into();
        Ok(shown.to_string())
    }

    fn save_copies(&self, node: &Node, config: &mut Config) -> Answer {
        let wrong = || usage("that is not one of the choices offered");
        let now = crate::placing::copies_chosen(node);
        let mut next = now;
        if let Some(word) = self.field("hosts") {
            next.hosts = HostTier::parse(word).ok_or_else(wrong)?;
        }
        if let Some(word) = self.field("where") {
            next.place = CopiesWhere::parse(word).ok_or_else(wrong)?;
        }
        if let Some(word) = self.field("declared") {
            config.declared_availability = HostTier::parse_declared(word).ok_or_else(wrong)?;
        }
        crate::countries::save(node, config, |key| self.field(key))?;
        if next != now {
            copies::set(&node.store, &node.vault, next)?;
        }
        Ok(copies_json(node, config))
    }

    /// The switch and its settings, and the space offered, all or none.
    fn save_hosting(&self, node: &Node, config: &mut Config) -> Answer {
        let mut next = config.clone();
        crate::setup::web::hosting::apply(&mut next, &self.form).map_err(Failure::Usage)?;
        let mut warning = None;
        if let Some(bytes) = self.gigabytes("pledgeGb")? {
            earns(&next, bytes, next.keep_bytes, self.others(node))?;
            fits(node, config, bytes, next.keep_bytes)?;
            warning = crate::space::pledge_into(node, &mut next, bytes, self.others(node))?;
        }
        *config = next;
        let mut shown: Value = serde_json::from_str(&crate::setup::web::hosting::to_json(config))
            .map_err(|error| usage(&error.to_string()))?;
        shown["said"] = warning.into();
        Ok(shown.to_string())
    }

    /// Whether the other machines may change this one (`allow`), or what this
    /// one asks of `device`: `offerGb`, `pause` in seconds (0 resumes), or
    /// with neither, a round to hear its answer.
    fn save_tending(&self, node: &Node, config: &mut Config, now: u64) -> Answer {
        if let Some(switch) = self.field("allow") {
            config.tended = (switch == "on").into();
        } else {
            let change = itsanas_node::places::tending::Change {
                offer: self.gigabytes("offerGb")?,
                pause: self
                    .field("pause")
                    .map(|text| {
                        text.parse()
                            .map_err(|_| usage("a pause is a number of seconds"))
                    })
                    .transpose()?,
            };
            if change == itsanas_node::places::tending::Change::default() {
                crate::daemon::note_round(node);
            } else {
                crate::tending::ask(node, self.need("device")?, change)
                    .map_err(|why| Failure::Usage(why.to_string()))?;
            }
        }
        let mut shown = crate::machines::to_json(node, now)?;
        shown["tended"] = (config.tended == itsanas_node::config::Tended::Allowed).into();
        Ok(shown.to_string())
    }

    /// The folder kept in step (`folder`) and what a new version does
    /// (`updates`); one not sent stays.
    fn save_machine(&self, node: &Node, config: &mut Config) -> Answer {
        let mut said = None;
        if let Some(word) = self.field("updates") {
            config.updates = itsanas_node::config::Updates::parse(word)
                .ok_or_else(|| usage("that is not one of the choices offered"))?;
        }
        if let Some(path) = self.field("folder") {
            let path = path.trim();
            if path.is_empty() {
                return Err(usage("Choose a folder first."));
            }
            said = Some(crate::files::folder_into(node, config, path.as_ref())?.1);
        }
        Ok(json!({ "said": said }).to_string())
    }

    /// How much of the account's files this machine keeps: `gb`, empty for
    /// all of them.
    fn save_keep(&self, node: &Node, config: &mut Config) -> Answer {
        let keep = self.gigabytes("gb")?;
        earns(config, config.pledge_bytes, keep, self.others(node))?;
        fits(node, config, config.pledge_bytes, keep)?;
        config.keep_bytes = keep;
        Ok(json!({ "keep": keep }).to_string())
    }

    /// A whole number of GB, in bytes; `None` when the field is empty or not
    /// there.
    pub(crate) fn gigabytes(&self, key: &str) -> Result<Option<u64>, Failure> {
        match self.field(key).map(str::trim) {
            None | Some("") => Ok(None),
            Some(text) => text
                .parse::<u64>()
                .ok()
                .and_then(|gb| gb.checked_mul(1 << 30))
                .map(Some)
                .ok_or_else(|| usage("Type a whole number of GB.")),
        }
    }

    /// What the account's other machines pledge counts on a phone, which
    /// earns on the whole account; a computer earns on its own pledge.
    fn others(&self, node: &Node) -> u64 {
        if self.is("phone") {
            Node::others_pledged(&node.home)
        } else {
            0
        }
    }

    /// The trash, its rules and the traces. `*.asks` says whether the person
    /// must prove who they are first, which the page does before it goes on.
    fn deletion(&self, node: &Node) -> Answer {
        let shown = |said: String, page: &dyn Fn(&str) -> Answer| {
            if self.is("said") {
                Ok(said)
            } else {
                page(&said)
            }
        };
        match self.what.as_str() {
            "trash" => trash(node, ""),
            "trash.restore" => {
                for path in self.paths() {
                    crate::phone::trash_restore_in(node, &path)?;
                }
                trash(node, "Restored on every machine of the account.")
            }
            "trash.asks" => Ok(
                itsanas_store::deletion::rules_here(&node.store, &node.vault)?
                    .ask_auth
                    .to_string(),
            ),
            "trash.purge" => {
                let named = if self.is("empty") {
                    deleting::everything(node)?
                } else {
                    self.paths()
                };
                shown(deleting::purge(node, &named)?, &|said| trash(node, said))
            }
            "traces" => deleting::traces_json(node),
            "traces.asks" => {
                let keep = deleting::traces_from(self.need("keep")?)?;
                Ok(deleting::traces_need_identity(node, keep)?.to_string())
            }
            "traces.set" => {
                let keep = deleting::traces_from(self.need("keep")?)?;
                shown(deleting::set_traces(node, keep)?, &|_| {
                    deleting::traces_json(node)
                })
            }
            "rules" => deleting::rules_json(node),
            "rules.asks" => {
                let (scope, rules) = self.rules()?;
                Ok(deleting::needs_identity(node, scope, &rules)?.to_string())
            }
            "rules.set" => {
                let (scope, rules) = self.rules()?;
                shown(deleting::set_rules(node, scope, &rules)?, &|_| {
                    deleting::rules_json(node)
                })
            }
            _ => Err(usage(super::UNKNOWN)),
        }
    }

    /// `paths`, one a line.
    pub(super) fn paths(&self) -> Vec<String> {
        self.field("paths")
            .unwrap_or_default()
            .lines()
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// The scope and the rules a form of the Trash section says.
    pub(crate) fn rules(&self) -> Result<(Scope, itsanas_store::deletion::Rules), Failure> {
        let scope = match self.field("scope") {
            Some("here") => Scope::Here,
            Some("all") => Scope::All,
            Some("follow") => Scope::Follow,
            _ => return Err(usage("the scope is here, all or follow")),
        };
        let value = json!({
            "mode": self.field("mode").unwrap_or("trash"),
            "receive": self.field("receive").unwrap_or("protect"),
            "days": self.field("days").and_then(|days| days.parse::<u64>().ok()),
            "ask_auth": self.is("ask_auth"),
            "confirm": self.is("confirm"),
        });
        Ok((scope, deleting::rules_from(&value)?))
    }
}

/// Whether a pledge earns what is kept, said as the page says things: the
/// command line's own sentence names a command.
fn earns(config: &Config, pledge: u64, keep: Option<u64>, others: u64) -> Result<(), Failure> {
    Node::check_split(config, pledge.saturating_add(others), keep).map_err(|refused| {
        let gb = refused.needed.saturating_sub(others).div_ceil(1 << 30);
        Failure::Usage(format!("{KEEPS_TOO_MUCH}\n{gb} GB"))
    })
}

/// A whole line, so that the page translates it.
const KEEPS_TOO_MUCH: &str = "This machine would keep more of your files than the space it \
     offers to others earns. Keep fewer, or offer at least:";

/// Whether the disk holds what is offered and what is kept together: past it,
/// this machine is refused every later write with nothing that says why.
/// Asking for less than `now` is never refused, or a disk that filled up since
/// would keep the person from lowering either.
fn fits(node: &Node, now: &Config, pledge: u64, keep: Option<u64>) -> Result<(), Failure> {
    if pledge <= now.pledge_bytes && keep.unwrap_or(0) <= now.keep_bytes.unwrap_or(0) {
        return Ok(());
    }
    match node.overcommitted(pledge, keep)? {
        None => Ok(()),
        Some(room) => Err(Failure::Usage(format!(
            "{TOO_MUCH_FOR_THE_DISK}\n{} GB",
            room >> 30
        ))),
    }
}

/// A whole line, as [`KEEPS_TOO_MUCH`].
const TOO_MUCH_FOR_THE_DISK: &str = "The disk of this machine cannot hold both the space it \
     offers to others and the files it keeps. Lower one of them: together they can take at most:";

/// The trash and this machine's rules, for the page.
fn trash(node: &Node, said: &str) -> Answer {
    let hidden = crate::phone::purged_trash(node)?;
    let mut answer = crate::phone::trash_rows(node, &hidden)?;
    answer["said"] = said.into();
    Ok(answer.to_string())
}

fn peers_json(config: &Config, said: &str) -> String {
    json!({ "peers": config.peers, "said": said }).to_string()
}

fn copies_json(node: &Node, config: &Config) -> String {
    let Copies { hosts, place } = crate::placing::copies_chosen(node);
    let declared = config
        .declared_availability
        .map_or("off", |level| HostTier::AtLeast(level).name());
    let choices: Vec<&str> = itsanas_placement::TIERS
        .iter()
        .map(|(_, word)| *word)
        .collect();
    json!({
        "hosts": hosts.name(),
        "where": place.name(),
        "declared": declared,
        "places": crate::countries::to_json(node, config),
        "choices": choices,
        "reached": levels_reached(node).unwrap_or_default(),
    })
    .to_string()
}

/// For each of a few files drawn at random, how much of the time (per mille)
/// the best machine that keeps it elsewhere answers: the least of its pieces,
/// `None` where no machine that keeps it was watched long enough. The page
/// counts those that meet a level from it.
fn levels_reached(node: &Node) -> Result<Vec<Option<itsanas_placement::PerMille>>, Failure> {
    const FILES: usize = 200;
    const PIECES: usize = 8;
    let now = itsanas_discover::now_unix();
    let mut seed = [0; 32];
    let _ = getrandom::fill(&mut seed);
    let kept_on: std::collections::BTreeMap<_, _> = node
        .store
        .uptimes()?
        .into_iter()
        .filter_map(|(device, uptime)| Some((device, crate::placing::kept_on(&uptime, now)?.0)))
        .collect();
    let mut reached = Vec::new();
    for (_, entry) in itsanas_store::sample(&node.store, &node.vault, &seed, FILES)? {
        let mut least = Some(itsanas_placement::PerMille::MAX);
        for chunk in entry.chunks.iter().take(PIECES) {
            let holders = node.store.remote_holders(chunk)?;
            let best = holders
                .iter()
                .filter_map(|at| kept_on.get(&at.device))
                .max();
            // `None` is less than any figure.
            least = least.min(best.copied());
        }
        reached.push(least);
    }
    Ok(reached)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    /// The Settings page's two forms about space, on a computer and on a
    /// phone, refuse what the space offered does not earn and what the disk
    /// cannot hold, and change nothing then. A phone earns on what the whole
    /// account offers. Sabotage: drop `earns` or `fits` from either form, or
    /// count the other machines on a computer.
    #[test]
    fn red_team_the_space_forms_refuse_what_is_not_earned_or_does_not_fit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        node.remember_others_pledged(1 << 50).expect("others");
        let free = itsanas_node::pledges::disk_space(&node.home).free;
        let past = free.expect("free space") / GIB + 5;
        let set = |now: (u64, Option<u64>), what: &str, gb: &str, phone: &str| {
            let mut config = Config {
                pledge_bytes: now.0 * GIB,
                keep_bytes: now.1.map(|gb| gb * GIB),
                ..node.config.clone()
            };
            let before = config.clone();
            let field = if what == "keep" { "gb" } else { "pledgeGb" };
            let form = [(field, gb), ("phone", phone)];
            match Ask::new(what, &form).answer(&node, &mut config) {
                Ok(_) => Ok((
                    config.pledge_bytes / GIB,
                    config.keep_bytes.map(|b| b / GIB),
                )),
                Err(why) => {
                    assert_eq!(config, before, "a refused form changed something");
                    Err(why.message())
                }
            }
        };
        let (phone, computer) = ("true", "false");

        // Earned, by this machine alone or by the account.
        let refused = set((0, None), "keep", "100", computer).expect_err("nothing earns it");
        assert!(refused.starts_with(KEEPS_TOO_MUCH), "{refused}");
        assert_eq!(set((0, None), "keep", "1", phone), Ok((0, Some(1))));
        let refused = set((50, Some(20)), "hosting.save", "1", computer).expect_err("lowered");
        assert!(refused.starts_with(KEEPS_TOO_MUCH), "{refused}");

        // The disk, for both together.
        let over = past.to_string();
        let refused = set((1, None), "keep", &over, phone).expect_err("past the disk");
        assert!(refused.starts_with(TOO_MUCH_FOR_THE_DISK), "{refused}");
        assert!(!refused.contains("itsanas "), "a command: {refused}");
        let refused = set((0, Some(past)), "hosting.save", "1", phone).expect_err("past the disk");
        assert!(refused.starts_with(TOO_MUCH_FOR_THE_DISK), "{refused}");
        assert_eq!(
            set((5, Some(past)), "hosting.save", "1", phone),
            Ok((1, Some(past))),
            "offering less was refused"
        );

        // 0 keeps the listing alone, empty is no limit, and the rest is no size.
        assert_eq!(set((0, Some(1)), "keep", "0", phone), Ok((0, Some(0))));
        assert_eq!(set((0, Some(1)), "keep", "", phone), Ok((0, None)));
        for wrong in ["-5", "1.5", "many", "99999999999999"] {
            assert!(set((0, None), "keep", wrong, phone).is_err(), "{wrong}");
            assert!(
                set((0, None), "hosting.save", wrong, phone).is_err(),
                "{wrong}"
            );
        }
    }
}
