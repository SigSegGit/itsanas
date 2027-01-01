//! Looking after another machine of the account from this one, and letting
//! the others look after this one: `itsanas tend`, the buttons of "My
//! machines", and the daemon doing what was wished. Who may wish, and what a
//! wish cannot do: [`itsanas_node::places::tending`].

use std::path::Path;

use clap::Subcommand;
use itsanas_node::config::{Config, Tended, format_size, parse_size};
use itsanas_node::places::tending::{Answered, Change, LONGEST_PAUSE, Outcome, Stands, WISH_LIFE};
use serde_json::{Value, json};

use crate::cli::Command;
use crate::control::{Control, MIN_PAUSE};
use crate::error::{CliError, Result};
use crate::node::Node;
use crate::terminal::{say, say_on};

/// What `itsanas tend` does; with none, it shows how the machines stand.
#[derive(Debug, Subcommand)]
pub(crate) enum TendAction {
    /// Whether your other machines may change what this one offers and pause
    /// it: `allow on` or `allow off` (off until chosen here).
    Allow {
        #[arg(value_parser = ["on", "off"])]
        switch: String,
    },
    /// Ask another of your machines, by its name, its id or the start of it,
    /// to offer another amount of space or to pause. It does it the next time
    /// the two meet, if it allows it.
    Set {
        machine: String,
        /// The space it offers to others: `500G`, `2T`, `0`.
        #[arg(long, value_name = "SIZE")]
        offer: Option<String>,
        /// Pause it for this long, a day at most: `8h`.
        #[arg(long, value_name = "DURATION", conflicts_with = "resume")]
        pause: Option<String>,
        /// Resume it.
        #[arg(long)]
        resume: bool,
    },
}

/// What a person reads once a machine is asked.
const ASKED: &str = "It does it the next time the two meet; the ask holds 24 hours.";

/// Why a machine is not asked.
const NOT_ALLOWED: &str =
    "that machine does not let your other machines change it, or its clock is ahead";

/// `itsanas tend`; a choice goes into `config`, for the caller to keep.
pub(crate) fn on(node: &Node, config: &mut Config, action: Option<&TendAction>) -> Result<()> {
    match action {
        None => {}
        Some(TendAction::Allow { switch }) => config.tended = (switch == "on").into(),
        Some(TendAction::Set {
            machine,
            offer,
            pause,
            resume,
        }) => {
            let pause = match pause {
                Some(text) => Some(crate::control::parse_pause(text).map_err(CliError::Usage)?),
                None => resume.then_some(0),
            };
            let change = Change {
                offer: offer.as_deref().map(parse_size).transpose()?,
                pause,
            };
            let asked = ask(node, machine, change)?;
            say!("Asked {}. {ASKED}", node.machine_name(&asked));
        }
    }
    say_on!("{}", listing(node, config)?);
    Ok(())
}

/// Wish `change` for the machine `typed` names, and have a round carry it at
/// once. Returns the machine asked.
pub(crate) fn ask(node: &Node, typed: &str, change: Change) -> Result<itsanas_crypto::DeviceId> {
    let usage = |why: &str| CliError::Usage(why.to_owned());
    if change == Change::default() {
        return Err(usage("say what to change: the space offered, or a pause"));
    }
    if change.pause.is_some_and(|seconds| {
        seconds != 0 && !(MIN_PAUSE.as_secs()..=LONGEST_PAUSE).contains(&seconds)
    }) {
        return Err(usage(
            "another machine is paused for a day at most: paused longer, it might never hear that it should resume",
        ));
    }
    let asked = crate::locating::find(node, typed, false)?;
    if !node.wish(&asked, change, itsanas_discover::now_unix())? {
        return Err(usage(NOT_ALLOWED));
    }
    crate::daemon::note_round(node);
    Ok(asked)
}

/// How this machine stands now.
pub(crate) fn stands(config: &Config, control: &Control, now: u64) -> Stands {
    Stands {
        allows: config.tended == Tended::Allowed,
        offer: config.pledge_bytes,
        paused_until: control
            .pause_holds(now)
            .then(|| control.until.unwrap_or(u64::MAX)),
    }
}

/// Do what another machine wished here, if anything is, then answer it: the
/// answer leaves only once what was wished is kept, or the machine that asked
/// would read that it is done for good. Returns whether the configuration
/// changed.
pub(crate) fn obey(node: &Node, now: u64) -> Result<bool> {
    obey_keeping(node, now, Config::save)
}

fn obey_keeping(
    node: &Node,
    now: u64,
    keep: impl FnOnce(&Config, &Path) -> Result<()>,
) -> Result<bool> {
    let Some(wish) = node.wish_here(now)? else {
        return Ok(false);
    };
    let path = Node::config_path(&node.home);
    let before = Config::load(&path)?;
    // Turned off since this run read it.
    if before.tended == Tended::Refused {
        return Ok(false);
    }
    let mut config = before.clone();
    let mut outcome = wish
        .change
        .offer
        .map_or(Outcome::Done, |bytes| offer(node, &mut config, bytes));
    let changed = config != before;
    if changed {
        keep(&config, &path)?;
    }
    if let Some(seconds) = wish.change.pause
        && pause(node, seconds, now).is_err()
    {
        outcome = Outcome::Failed;
    }
    let control = Control::read(&node.home).unwrap_or_default();
    node.say_stands(
        stands(&config, &control, now),
        Some(Answered {
            asker: wish.asker,
            made_unix: wish.made_unix,
            outcome,
        }),
    )?;
    println!(
        "{} asked this machine to change: {outcome:?}",
        node.machine_name(&wish.asker)
    );
    crate::daemon::note_round(node);
    Ok(changed)
}

/// Offer `bytes`, judged as the page of this machine would judge it.
fn offer(node: &Node, config: &mut Config, bytes: u64) -> Outcome {
    if let Err(refused) = Node::check_split(config, bytes, config.keep_bytes) {
        return Outcome::Least(refused.needed);
    }
    // Less than now is never refused: a disk that filled up since would keep
    // the person from lowering it.
    if bytes > config.pledge_bytes {
        let Ok(held) = node.held_for_others() else {
            return Outcome::Failed;
        };
        if let Some(refused) = node.disk_refusal(bytes, held) {
            return Outcome::Most(refused.room);
        }
        match node.overcommitted(bytes, config.keep_bytes) {
            Ok(None) => {}
            Ok(Some(room)) => {
                return Outcome::Most(room.saturating_sub(config.keep_bytes.unwrap_or(0)));
            }
            Err(_) => return Outcome::Failed,
        }
    }
    config.pledge_bytes = bytes;
    Outcome::Done
}

/// Pause this machine for `seconds`, or resume it (0). A longer pause chosen
/// here stays.
fn pause(node: &Node, seconds: u64, now: u64) -> Result<()> {
    let command = if seconds == 0 {
        Command::Resume
    } else {
        let seconds = seconds.clamp(MIN_PAUSE.as_secs(), LONGEST_PAUSE);
        let until = now.saturating_add(seconds);
        let longer = Control::read(&node.home).is_ok_and(|control| {
            control.pause_holds(now) && control.until.is_none_or(|end| end >= until)
        });
        if longer {
            return Ok(());
        }
        Command::Pause {
            duration: Some(format!("{seconds}s")),
        }
    };
    crate::steering::steer_said(&node.home, &command).map(|_| ())
}

/// What the page shows beside each machine that lets the others look after
/// it, by its id.
pub(crate) fn to_json(node: &Node, now: u64) -> Result<Value> {
    let wishes = node.wishes(now)?;
    let me = node.store.device_id();
    let mut shown = serde_json::Map::new();
    for (device, (stands, answered)) in node.machines_tended()? {
        let waits = wishes.iter().find(|wish| wish.asked == device);
        shown.insert(
            device.to_string(),
            json!({
                "allows": stands.allows,
                "offer": stands.offer,
                "pausedUntil": stands.paused_until.filter(|until| *until > now && *until != u64::MAX),
                "paused": stands.paused_until.is_some_and(|until| until > now),
                "waits": waits.map(|wish| json!({
                    "offer": wish.change.offer,
                    "pause": wish.change.pause,
                })),
                "answer": answered
                    .filter(|last| waits.is_none() && last.asker == me && last.made_unix.saturating_add(WISH_LIFE) > now)
                    .map(|last| match last.outcome {
                        Outcome::Done => json!({ "is": "done" }),
                        Outcome::Most(bytes) => json!({ "is": "most", "bytes": bytes }),
                        Outcome::Least(bytes) => json!({ "is": "least", "bytes": bytes }),
                        Outcome::Failed => json!({ "is": "failed" }),
                    }),
            }),
        );
    }
    Ok(Value::Object(shown))
}

fn listing(node: &Node, config: &Config) -> Result<String> {
    use std::fmt::Write as _;
    let now = itsanas_discover::now_unix();
    let me = node.store.device_id();
    let mut out = format!(
        "this machine: {}\n",
        if config.tended == Tended::Allowed {
            "your other machines may change what it offers and pause it (`itsanas tend allow off` ends that)"
        } else {
            "only it changes its settings (`itsanas tend allow on` lets your other machines)"
        }
    );
    let wishes = node.wishes(now)?;
    for (device, (stands, answered)) in node.machines_tended()? {
        if device == me || !stands.allows {
            continue;
        }
        let paused = if stands.paused_until.is_some_and(|until| until > now) {
            ", paused"
        } else {
            ""
        };
        let became = match answered
            .filter(|last| last.asker == me)
            .map(|last| last.outcome)
        {
            _ if wishes.iter().any(|wish| wish.asked == device) => "; an ask waits for it",
            Some(Outcome::Most(_)) => "; it has no room for what was last asked",
            Some(Outcome::Least(_)) => "; what it keeps needs more than was last asked",
            Some(Outcome::Failed) => "; it could not do what was last asked",
            Some(Outcome::Done) | None => "",
        };
        let _ = writeln!(
            out,
            "{}: offers {}{paused}{became}",
            node.machine_name(&device),
            format_size(stands.offer)
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
