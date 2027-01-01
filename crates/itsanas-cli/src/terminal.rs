//! What a running daemon does for a terminal, beside its rounds: the commands
//! that look at the account, and the settings the Settings page changes
//! without asking who is there. The daemon reads the words typed with the same
//! `clap` as this program, does the command on the node it holds, and gives
//! back what it printed. With no daemon, or an older one, the command opens the
//! store itself.
//!
//! Every other command stops the daemon and asks the passphrase
//! ([`crate::opening::open`]).

use std::cell::RefCell;
use std::fmt::{Arguments, Write as _};
use std::path::Path;

use clap::Parser as _;
use serde_json::{Value, json};

use crate::cli::{Cli, Command, DeviceCommand, PeerAction};
use crate::desk::{self, Ask};
use crate::error::{CliError, Result};
use crate::failure::{Answer, Failure};
use crate::node::Node;
use crate::opening::{daemon_holds, open};
use itsanas_node::config::Config;

thread_local! {
    /// What a command said on this thread, while somebody keeps it.
    static KEPT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// `println!`, for a command a daemon may carry out for a terminal.
macro_rules! say {
    () => { $crate::terminal::put(format_args!("\n")) };
    ($($said:tt)*) => { $crate::terminal::put(format_args!("{}\n", format_args!($($said)*))) };
}
/// `print!`, as [`say`].
macro_rules! say_on {
    ($($said:tt)*) => { $crate::terminal::put(format_args!($($said)*)) };
}
pub(crate) use {say, say_on};

pub(crate) fn put(said: Arguments<'_>) {
    let alone = KEPT.with_borrow_mut(|kept| {
        kept.as_mut().is_none_or(|kept| {
            let _ = kept.write_fmt(said);
            false
        })
    });
    if alone {
        print!("{said}");
    }
}

/// What `run` says, and how it ends.
fn keeping<T>(run: impl FnOnce() -> T) -> (String, T) {
    KEPT.set(Some(String::new()));
    let done = run();
    (KEPT.take().unwrap_or_default(), done)
}

/// Whether a daemon does `command`, and if so whether it changes the
/// configuration, one change at a time.
fn is_done_here(command: &Command) -> Option<bool> {
    match command {
        Command::Whoami
        | Command::Holdings { .. }
        | Command::Compare
        | Command::Prove
        | Command::Duplicates { .. }
        | Command::Sizes { .. }
        | Command::Rewind { apply: false, .. }
        | Command::Device {
            what: DeviceCommand::List,
        }
        | Command::Locate { action: None }
        | Command::Tend { action: None }
        | Command::Peer {
            action: PeerAction::List,
        }
        | Command::Folder {
            path: None,
            confirm: false,
            undo: false,
            only_here: false,
        } => Some(false),
        Command::Space {
            brief: false,
            apply,
            ..
        } => Some(*apply),
        Command::Keep {
            size,
            order,
            only,
            always,
            not_always,
        } => Some(
            size.is_some()
                || order.is_some()
                || ![only, always, not_always]
                    .iter()
                    .all(|paths| paths.is_empty()),
        ),
        Command::Pledge { .. }
        | Command::Locate { .. }
        | Command::Tend { .. }
        | Command::Peer { .. }
        | Command::Folder {
            path: Some(_),
            confirm: false,
            undo: false,
            only_here: false,
        } => Some(true),
        _ => None,
    }
}

fn read(words: &str) -> Option<Command> {
    let words: Vec<String> = serde_json::from_str(words).ok()?;
    let cli = Cli::try_parse_from(std::iter::once("itsanas".to_owned()).chain(words)).ok()?;
    is_done_here(&cli.command).map(|_| cli.command)
}

/// Whether `words` change the configuration.
pub(crate) fn sets(words: &str) -> bool {
    read(words).is_some_and(|command| is_done_here(&command) == Some(true))
}

/// Whether `words` may change something of the account or of this machine.
pub(crate) fn changes(words: &str) -> bool {
    sets(words)
        || matches!(
            read(words),
            Some(Command::Duplicates {
                remove: Some(_),
                ..
            })
        )
}

/// Whether `words` ask what a sealed passphrase keeps from the desk, as the
/// page's question of the same name.
pub(crate) fn needs_the_person(words: &str) -> bool {
    matches!(
        read(words),
        Some(Command::Duplicates {
            remove: Some(_),
            ..
        })
    )
}

/// The daemon's side: what the command said, and why it failed when it did.
pub(crate) fn answer(node: &Node, config: &mut Config, words: &str) -> Answer {
    let command = read(words).ok_or_else(|| Failure::Usage(desk::UNKNOWN.to_owned()))?;
    let mut next = config.clone();
    let (said, done) = keeping(|| on(node, &mut next, command));
    let failed = done.err().map(|error| error.to_string());
    if failed.is_none() {
        *config = next;
    }
    Ok(json!({ "said": said, "failed": failed }).to_string())
}

/// `command` typed as `words` on `home`: by the daemon while one holds the
/// store, on the node opened here otherwise. `Err` gives it back when it is
/// not one of these.
pub(crate) fn command(
    home: &Path,
    command: Command,
    words: &[String],
) -> std::result::Result<Result<()>, Command> {
    let Some(sets) = is_done_here(&command) else {
        return Err(command);
    };
    if daemon_holds(home)
        && let Some(done) = by_the_daemon(home, words)
    {
        return Ok(done);
    }
    Ok(alone(home, command, sets))
}

fn by_the_daemon(home: &Path, words: &[String]) -> Option<Result<()>> {
    let words = json!(words).to_string();
    let answer = desk::ask_known(home, &Ask::new("terminal", &[("words", &words)]))?;
    let refused = |why: String| Err(CliError::Usage(why));
    let shown: Value = match answer {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(failure) => return Some(refused(failure.message())),
    };
    print!("{}", shown["said"].as_str().unwrap_or_default());
    Some(match shown["failed"].as_str() {
        Some(why) => refused(why.to_owned()),
        None => Ok(()),
    })
}

/// On a node this process opens. What a setting says is printed once it is
/// kept in its file.
fn alone(home: &Path, command: Command, sets: bool) -> Result<()> {
    let node = open(home)?;
    let mut config = node.config.clone();
    if !sets {
        return on(&node, &mut config, command);
    }
    let (said, done) = keeping(|| on(&node, &mut config, command));
    let kept = done.and_then(|()| config.save(&Node::config_path(home)));
    if kept.is_ok() {
        print!("{said}");
    }
    kept
}

/// Do `command` on `node`, a change of configuration going into `config` for
/// the caller to keep.
fn on(node: &Node, config: &mut Config, command: Command) -> Result<()> {
    match command {
        Command::Whoami => {
            say!("{}", node.store.owner());
            Ok(())
        }
        Command::Holdings { path, json } => crate::holdings::on(node, path.as_deref(), json),
        Command::Compare => crate::agreement::on(node),
        Command::Prove => crate::proof::on(node),
        Command::Duplicates { json, remove } => crate::duplicates::on(node, json, remove),
        Command::Sizes { folder, json } => crate::sizes::on(node, &folder, json),
        Command::Rewind {
            when, folder, by, ..
        } => crate::rewind::preview(node, &when, &folder, &by),
        Command::Device { .. } => crate::device_command::list(node),
        Command::Locate { action } => crate::locating::on(node, config, action.as_ref()),
        Command::Tend { action } => crate::tending::on(node, config, action.as_ref()),
        Command::Peer { action } => crate::syncing::peer(node, config, action),
        Command::Space {
            pledge,
            keep,
            apply,
            ..
        } => crate::space::space_on(node, config, pledge.as_deref(), keep.as_deref(), apply),
        Command::Keep {
            size,
            order,
            only,
            always,
            not_always,
        } => {
            for (paths, on) in [(&not_always, false), (&always, true)] {
                for path in paths {
                    let said = crate::always::set(node, path, on);
                    say!(
                        "{}",
                        said.map_err(|error| CliError::Usage(error.message()))?
                    );
                }
            }
            crate::space::keep(node, config, size.as_deref(), order.as_deref(), &only)
        }
        Command::Pledge { size } => crate::space::pledge(node, config, &size),
        Command::Folder { path, .. } => crate::files::folder_of(node, config, path.as_deref()),
        _ => unreachable!("only what `is_done_here` names comes here"),
    }
}

/// The words typed, for the daemon to read: a path is made whole, or it would
/// be looked for from where the daemon was started.
pub(crate) fn typed(command: &Command) -> Vec<String> {
    let given = std::env::args_os()
        .skip(1)
        .map(|word| word.into_string().ok());
    let mut words: Vec<String> = given.collect::<Option<_>>().unwrap_or_default();
    if let Command::Folder {
        path: Some(path), ..
    } = command
        && let Ok(whole) = std::path::absolute(path)
        && let Some(whole) = whole.to_str()
    {
        words = vec!["folder".to_owned(), "--".to_owned(), whole.to_owned()];
    }
    words
}

#[cfg(test)]
mod tests;
