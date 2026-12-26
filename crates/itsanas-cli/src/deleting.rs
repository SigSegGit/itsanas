//! What a delete does, from a terminal and from the page (HANDOVER §8 13): the
//! trash of this machine and of the account, and the rules each machine follows.
//!
//! One module for the command and the page, so the two cannot disagree on what
//! a rule means. The rules themselves are `itsanas_store::deletion`.

use clap::Subcommand;
use itsanas_node::Node;
use itsanas_store::deletion::{self, Mode, Receive, Rules};
use itsanas_store::traces::{self, Keep};
use serde_json::json;

use crate::failure::Failure;

/// `itsanas trash ...`.
#[derive(Subcommand, Debug)]
pub enum TrashAction {
    /// List what is in the trash and when each file is really deleted.
    List,
    /// Bring a file back; in the account's trash, on every machine.
    Restore { path: String },
    /// Delete files of the trash for good, from every machine.
    Delete { paths: Vec<String> },
    /// Delete everything in the trash for good.
    Empty,
    /// Set how many days a deleted file waits here; 0 turns the trash off.
    Days { days: u64 },
    /// Show the rules of this machine, of the account and of every machine.
    Rules,
    /// What a delete made here does: trash, direct or local.
    Mode {
        mode: String,
        /// Set it for the whole account, every machine following it.
        #[arg(long)]
        all: bool,
    },
    /// What a direct delete from another machine does here: protect or apply.
    Receive {
        rule: String,
        #[arg(long)]
        all: bool,
    },
    /// Whether a definitive delete asks who you are first: on or off.
    Ask {
        on: String,
        #[arg(long)]
        all: bool,
    },
    /// Whether a delete asks "are you sure" first: on or off.
    Confirm {
        on: String,
        #[arg(long)]
        all: bool,
    },
    /// Follow the account's rules again, this machine's own taken away.
    Follow,
    /// How long the traces of deleted files are kept, for the whole account:
    /// a number of days, or `never` to keep them for ever; nothing shows it.
    Traces { keep: Option<String> },
}

fn usage(text: impl Into<String>) -> Failure {
    Failure::Usage(text.into())
}

fn switch(word: &str) -> Result<bool, Failure> {
    match word {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(usage(format!("`{word}`: say on or off"))),
    }
}

/// The rules of this machine, of the account and of every machine, as the page
/// shows them.
///
/// # Errors
///
/// When the store cannot be read.
pub fn rules_json(node: &Node) -> Result<String, Failure> {
    let here = deletion::rules_here(&node.store, &node.vault)?;
    let (account, machines) = deletion::all_rules(&node.store, &node.vault)?;
    let me = node.store.device_id().to_hex();
    let rows: Vec<_> = machines
        .iter()
        .map(|(device, rules)| {
            json!({ "device": device, "me": *device == me, "rules": rules_value(rules) })
        })
        .collect();
    Ok(json!({
        "here": rules_value(&here),
        "own": machines.contains_key(&me),
        "account": rules_value(&account),
        "machines": rows,
    })
    .to_string())
}

/// How long the traces of deleted files are kept, for a person to read.
fn traces_words(keep: Keep) -> String {
    match keep {
        Keep::For(days) => format!("kept {days} days"),
        Keep::Forever => "kept for ever".to_owned(),
    }
}

/// `GET /api/traces`: the account's choice, and the durations offered.
///
/// # Errors
///
/// When the store cannot be read.
pub fn traces_json(node: &Node) -> Result<String, Failure> {
    let keep = traces::account(&node.store, &node.vault)?;
    Ok(json!({
        "days": match keep { Keep::For(days) => Some(days), Keep::Forever => None },
        "forever": keep == Keep::Forever,
        "choices": traces::CHOICES,
        "default": traces::DEFAULT_DAYS,
    })
    .to_string())
}

/// A choice as typed or sent: `never`, or a number of days.
///
/// # Errors
///
/// When it is neither.
pub fn traces_from(word: &str) -> Result<Keep, Failure> {
    Keep::from_word(word.trim()).ok_or_else(|| usage("say a number of days, at least 1, or never"))
}

/// Whether choosing `next` asks who is there first: it keeps less than now,
/// and this machine asks before a file is deleted for good.
///
/// # Errors
///
/// When the store cannot be read.
pub fn traces_need_identity(node: &Node, next: Keep) -> Result<bool, Failure> {
    let rules = deletion::rules_here(&node.store, &node.vault)?;
    let now = traces::account(&node.store, &node.vault)?;
    Ok(rules.ask_auth && now.loosened_by(next))
}

/// Make `keep` the account's choice; says what it is now.
///
/// # Errors
///
/// When the store cannot be written.
pub fn set_traces(node: &Node, keep: Keep) -> Result<String, Failure> {
    traces::set(&node.store, &node.vault, keep)?;
    Ok(format!(
        "Traces of deleted files are {} on every machine of the account.",
        traces_words(keep)
    ))
}

fn rules_value(rules: &Rules) -> serde_json::Value {
    json!({
        "mode": rules.mode.word(),
        "receive": rules.receive.word(),
        "days": rules.days,
        "ask_auth": rules.ask_auth,
        "confirm": rules.confirm,
    })
}

/// Read rules sent by the page: every field, or the request is refused.
///
/// # Errors
///
/// When a field is missing or not understood.
pub fn rules_from(value: &serde_json::Value) -> Result<Rules, Failure> {
    let word = |key: &str| {
        value[key]
            .as_str()
            .ok_or_else(|| usage(format!("`{key}` is missing")))
    };
    let flag = |key: &str| {
        value[key]
            .as_bool()
            .ok_or_else(|| usage(format!("`{key}` is missing")))
    };
    Ok(Rules {
        mode: Mode::from_word(word("mode")?)
            .ok_or_else(|| usage("mode: trash, direct or local"))?,
        receive: Receive::from_word(word("receive")?)
            .ok_or_else(|| usage("receive: protect or apply"))?,
        days: value["days"]
            .as_u64()
            .filter(|days| (1..=itsanas_store::trash::MAX_DAYS).contains(days))
            .ok_or_else(|| usage("days: from 1 to 9999"))?,
        ask_auth: flag("ask_auth")?,
        confirm: flag("confirm")?,
    })
}

/// Who a change of rules is set for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// This machine only.
    Here,
    /// The account's default, every machine following it.
    All,
    /// This machine follows the account again.
    Follow,
}

/// Whether a change asks who the person is first: it keeps less than what
/// applies now, or turns the question off ([`Rules::loosened_by`]).
///
/// # Errors
///
/// When the store cannot be read.
pub fn needs_identity(node: &Node, scope: Scope, next: &Rules) -> Result<bool, Failure> {
    let now = deletion::rules_here(&node.store, &node.vault)?;
    let next = match scope {
        Scope::Here | Scope::All => *next,
        Scope::Follow => deletion::account_rules(&node.store, &node.vault)?,
    };
    let (_, machines) = deletion::all_rules(&node.store, &node.vault)?;
    // Applied to all, every machine's own rules go: one that kept more loosens.
    let others_loosen = scope == Scope::All && machines.values().any(|own| own.loosened_by(&next));
    Ok(now.ask_auth && (now.loosened_by(&next) || others_loosen))
}

/// Set the rules; says what changed.
///
/// # Errors
///
/// When the store cannot be written.
pub fn set_rules(node: &Node, scope: Scope, rules: &Rules) -> Result<String, Failure> {
    match scope {
        Scope::Here => {
            deletion::set_rules_here(&node.store, &node.vault, Some(rules))?;
            Ok("This machine's rules are set.".to_owned())
        }
        Scope::All => {
            deletion::apply_to_all(&node.store, &node.vault, rules)?;
            Ok("Every machine of the account follows these rules on its next round.".to_owned())
        }
        Scope::Follow => {
            deletion::set_rules_here(&node.store, &node.vault, None)?;
            Ok("This machine follows the account's rules.".to_owned())
        }
    }
}

/// Delete files of the trash for good, the shared ones from every machine. A
/// path that is not in the trash is refused, all of them before any is
/// deleted: the page and the command delete out of the trash, never around it.
///
/// # Errors
///
/// When a path is not in the trash, or the store cannot be written.
pub fn purge(node: &Node, paths: &[String]) -> Result<String, Failure> {
    let inside = everything(node)?;
    if let Some(stray) = paths.iter().find(|path| !inside.contains(path)) {
        return Err(usage(format!("{stray} is not in the trash")));
    }
    if paths.is_empty() {
        return Ok("The trash is empty.".to_owned());
    }
    crate::phone::trash_delete_many(node, paths)?;
    Ok(match paths.len() {
        1 => format!("{} is deleted for good.", paths[0]),
        count => format!("{count} files are deleted for good."),
    })
}

/// Every path in the trash, of every kind.
///
/// # Errors
///
/// When the store cannot be read.
pub fn everything(node: &Node) -> Result<Vec<String>, Failure> {
    let hidden = crate::phone::purged_trash(node)?;
    let mut paths: Vec<String> = hidden.into_keys().collect();
    paths.extend(deletion::protected(node.store.root()).into_keys());
    paths.sort();
    paths.dedup();
    Ok(paths)
}

fn rules_text(node: &Node) -> Result<String, Failure> {
    use std::fmt::Write as _;
    let here = deletion::rules_here(&node.store, &node.vault)?;
    let (account, machines) = deletion::all_rules(&node.store, &node.vault)?;
    let me = node.store.device_id().to_hex();
    let show = |rules: &Rules| {
        format!(
            "{} · {} · {} days · identity {} · confirm {}",
            rules.mode.word(),
            rules.receive.word(),
            rules.days,
            if rules.ask_auth { "asked" } else { "not asked" },
            if rules.confirm { "on" } else { "off" }
        )
    };
    let mut out = String::new();
    let _ = writeln!(out, "this machine:  {}", show(&here));
    let _ = writeln!(out, "the account:   {}", show(&account));
    for (device, rules) in &machines {
        let mark = if *device == me { " (this one)" } else { "" };
        let _ = writeln!(out, "  {}{mark}: {}", &device[..12], show(rules));
    }
    Ok(out)
}

/// What `itsanas trash` lists, here or in the daemon.
fn list_text(node: &Node) -> Result<String, Failure> {
    use std::fmt::Write as _;
    let hidden = crate::phone::purged_trash(node)?;
    let rows = crate::phone::trash_rows(node, &hidden)?;
    let now = itsanas_store::now_unix();
    let empty = Vec::new();
    let listed = rows["trashed"].as_array().unwrap_or(&empty);
    let mut out = String::new();
    if listed.is_empty() {
        let _ = writeln!(out, "the trash is empty");
    }
    for row in listed {
        let due = row["due"].as_u64().unwrap_or(0);
        let path = row["path"].as_str().unwrap_or_default();
        let kind = row["kind"].as_str().unwrap_or_default();
        if kind == "waiting" {
            let _ = writeln!(
                out,
                "   to confirm  {path}  (`itsanas trash delete` deletes it everywhere)"
            );
        } else {
            let days = due.saturating_sub(now).div_ceil(itsanas_store::trash::DAY);
            let _ = writeln!(out, "{days:>4} days  {kind:<9}  {path}");
        }
    }
    Ok(out)
}

/// `itsanas trash` as words, the way the terminal typed them: what travels
/// to a running daemon in a job's name, one word per tab.
fn words(action: &TrashAction) -> Vec<String> {
    let with_all = |word: &str, value: &str, all: bool| {
        let mut said = vec![word.to_owned(), value.to_owned()];
        if all {
            said.push("--all".to_owned());
        }
        said
    };
    match action {
        TrashAction::List => vec!["list".to_owned()],
        TrashAction::Rules => vec!["rules".to_owned()],
        TrashAction::Empty => vec!["empty".to_owned()],
        TrashAction::Follow => vec!["follow".to_owned()],
        TrashAction::Restore { path } => vec!["restore".to_owned(), "--".to_owned(), path.clone()],
        TrashAction::Delete { paths } => ["delete", "--"]
            .into_iter()
            .map(str::to_owned)
            .chain(paths.iter().cloned())
            .collect(),
        TrashAction::Days { days } => vec!["days".to_owned(), days.to_string()],
        TrashAction::Mode { mode, all } => with_all("mode", mode, *all),
        TrashAction::Receive { rule, all } => with_all("receive", rule, *all),
        TrashAction::Ask { on, all } => with_all("ask", on, *all),
        TrashAction::Confirm { on, all } => with_all("confirm", on, *all),
        TrashAction::Traces { keep } => std::iter::once("traces".to_owned())
            .chain(keep.iter().cloned())
            .collect(),
    }
}

/// The trash's words read back, as the terminal would have.
#[derive(clap::Parser)]
#[command(name = "trash")]
struct Words {
    #[command(subcommand)]
    action: TrashAction,
}

/// Whether the trash's words, as a job carries them, delete for good or change
/// what a delete does (`jobs::needs_the_person`). Words that are no
/// command do nothing.
pub(crate) fn words_need_the_person(said: &str) -> bool {
    use clap::Parser as _;
    Words::try_parse_from(std::iter::once("trash").chain(said.split('\t'))).is_ok_and(|words| {
        !matches!(
            words.action,
            TrashAction::List
                | TrashAction::Rules
                | TrashAction::Restore { .. }
                | TrashAction::Traces { keep: None }
        )
    })
}

/// The words of one command as jobs of at most `room` bytes each, done one
/// after the other: a daemon still running the version before cuts a longer one
/// at the size it reads, deletes the files that fit and says it is done. Only a
/// list of files is ever that long, and each part is a command by itself.
fn in_parts(words: &[String], room: usize) -> Vec<String> {
    let whole = words.join("\t");
    let ["delete", "--", paths @ ..] = &*words.iter().map(String::as_str).collect::<Vec<_>>()
    else {
        return vec![whole];
    };
    let mut parts: Vec<String> = Vec::new();
    for path in paths {
        match parts.last_mut() {
            Some(part) if part.len() + 1 + path.len() <= room => {
                part.push('\t');
                part.push_str(path);
            }
            _ => parts.push(format!("delete\t--\t{path}")),
        }
    }
    if parts.is_empty() {
        parts.push(whole);
    }
    parts
}

/// `itsanas trash` handed to a running daemon that holds the store
/// (`jobs.rs`); what it printed.
fn handed(home: &std::path::Path, said: &str) -> Result<String, Failure> {
    let output = home.join(crate::jobs::JOB_OUTPUT);
    crate::ask_daemon(home, crate::jobs::Kind::Trash, &output, Some(said))
        .map_err(|error| usage(error.to_string()))?;
    let text = crate::taken_output(&output).map_err(|error| usage(error.to_string()))?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// A trash command the daemon was handed, done on the node it holds; what
/// it prints goes into the job's path.
///
/// # Errors
///
/// What the command says when it fails.
pub(crate) fn trash_job(node: &Node, job: &crate::jobs::Job) -> Result<String, String> {
    use clap::Parser as _;
    let words = job.name.as_deref().unwrap_or_default().split('\t');
    let action = Words::try_parse_from(std::iter::once("trash").chain(words))
        .map_err(|error| error.to_string())?
        .action;
    let text = run_on(node, action).map_err(|failure| failure.message())?;
    std::fs::write(&job.path, text)
        .map(|()| String::new())
        .map_err(|error| format!("could not write {}: {error}", job.path.display()))
}

fn changed(node: &Node, all: bool, change: impl FnOnce(&mut Rules)) -> Result<String, Failure> {
    let mut rules = if all {
        deletion::account_rules(&node.store, &node.vault)?
    } else {
        deletion::rules_here(&node.store, &node.vault)?
    };
    change(&mut rules);
    let scope = if all { Scope::All } else { Scope::Here };
    Ok(format!("{}\n", set_rules(node, scope, &rules)?))
}

/// `itsanas trash ...`. The terminal opened the node with the passphrase, so
/// who is there is already proved; a running daemon that holds the store
/// does it instead (2026-11-17), unless the passphrase is sealed and this
/// deletes for good or changes a rule (`jobs::needs_the_person`).
///
/// # Errors
///
/// When the node cannot be opened, or a value is not understood.
pub fn command(home: &std::path::Path, action: TrashAction) -> Result<(), Failure> {
    // Tabs between words: a name in the account holds none (the folder
    // refuses them), and the job's name is one line.
    let words = words(&action);
    let said = words.join("\t");
    let alone = crate::jobs::needs_the_person(home, crate::jobs::Kind::Trash, Some(&said));
    if !alone && crate::daemon_holds(home) {
        for said in in_parts(&words, crate::jobs::OLD_NAME_BYTES) {
            print!("{}", handed(home, &said)?);
        }
        return Ok(());
    }
    if let TrashAction::Days { days: 0 } = action
        && !alone
    {
        print!("{}", trash_off(home)?);
        return Ok(());
    }
    let node = crate::open(home).map_err(|error| usage(error.to_string()))?;
    print!("{}", run_on(&node, action)?);
    Ok(())
}

/// The trash off, as before the rules: a delete is written at once.
fn trash_off(home: &std::path::Path) -> Result<String, Failure> {
    itsanas_store::trash::set_days(&crate::trash::record_dir(home), 0)
        .map_err(|error| crate::phone::trash_failed(&error))?;
    Ok("the trash is off here: a delete is written at once\n".to_owned())
}

/// What `itsanas trash ...` does on an open node, and what it prints.
fn run_on(node: &Node, action: TrashAction) -> Result<String, Failure> {
    let home = &node.home;
    Ok(match action {
        TrashAction::List => list_text(node)?,
        TrashAction::Rules => rules_text(node)?,
        TrashAction::Restore { path } => {
            crate::phone::trash_restore_in(node, &path)?;
            format!("{path} is back\n")
        }
        TrashAction::Delete { paths } => format!("{}\n", purge(node, &paths)?),
        TrashAction::Empty => format!("{}\n", purge(node, &everything(node)?)?),
        TrashAction::Days { days: 0 } => trash_off(home)?,
        TrashAction::Days { days } => {
            itsanas_store::trash::set_days(&crate::trash::record_dir(home), days)
                .map_err(|error| crate::phone::trash_failed(&error))?;
            changed(node, false, |rules| {
                rules.days = days.min(itsanas_store::trash::MAX_DAYS);
            })?
        }
        TrashAction::Mode { mode, all } => {
            let mode = Mode::from_word(&mode).ok_or_else(|| usage("say trash, direct or local"))?;
            changed(node, all, |rules| rules.mode = mode)?
        }
        TrashAction::Receive { rule, all } => {
            let rule = Receive::from_word(&rule).ok_or_else(|| usage("say protect or apply"))?;
            changed(node, all, |rules| rules.receive = rule)?
        }
        TrashAction::Ask { on, all } => {
            let on = switch(&on)?;
            changed(node, all, |rules| rules.ask_auth = on)?
        }
        TrashAction::Confirm { on, all } => {
            let on = switch(&on)?;
            changed(node, all, |rules| rules.confirm = on)?
        }
        TrashAction::Follow => format!("{}\n", set_rules(node, Scope::Follow, &Rules::default())?),
        TrashAction::Traces { keep: None } => format!(
            "traces of deleted files: {}\n",
            traces_words(traces::account(&node.store, &node.vault)?)
        ),
        TrashAction::Traces { keep: Some(word) } => {
            format!("{}\n", set_traces(node, traces_from(&word)?)?)
        }
    })
}

#[cfg(test)]
mod tests {
    /// With the passphrase sealed, a line another program wrote in the trash
    /// record deletes nothing: it waits for the person. What this program put
    /// there still goes when it is due, and so does an older version's line
    /// where nothing is sealed. Sabotage: `due` without the proof; the lines
    /// proved on a sealed machine too.
    #[test]
    fn red_team_a_sealed_account_purges_no_line_another_program_wrote() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("me");
        let (node, _) = itsanas_node::Node::create(&home, "a passphrase", "camille").expect("node");
        for path in ["mine.txt", "kept.txt", "changed.txt"] {
            node.store.write_file(path, b"bytes").expect("write");
        }
        node.store.flush_segment().expect("flush");
        let there = |path: &str| node.store.stat(path).expect("stat").is_some();
        let record = node.store.root().join("trash");
        let seal = home.join("passphrase.sealed");
        std::fs::write(&seal, "sealed").expect("seal");

        itsanas_store::trash::put(&node.store, "mine.txt", 0, 1).expect("put");
        let mine = std::fs::read_to_string(&record).expect("record");
        let proof = mine.trim_end().rsplit('\t').next().expect("proof");
        let forged = format!("{mine}0\tkept.txt\n0\tchanged.txt\t{proof}\n");
        std::fs::write(&record, forged).expect("forge");
        let hidden = crate::phone::purged_trash(&node).expect("purge");
        assert!(!there("mine.txt"), "what this program put never leaves");
        assert!(
            there("kept.txt") && there("changed.txt"),
            "a line anybody can write deleted a file everywhere"
        );
        let rows = crate::phone::trash_rows(&node, &hidden).expect("rows");
        let rows = rows["trashed"].as_array().expect("rows");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row["kind"] == "waiting"), "{rows:?}");
        crate::phone::trash_restore_in(&node, "changed.txt").expect("restore");

        // The same record where nothing was ever sealed: an older version's.
        let (other, _) =
            itsanas_node::Node::create(&dir.path().join("other"), "a passphrase", "camille")
                .expect("node");
        other.store.write_file("old.txt", b"old").expect("write");
        std::fs::write(other.store.root().join("trash"), "0\told.txt\n").expect("record");
        crate::phone::purged_trash(&other).expect("purge");
        assert!(
            other.store.stat("old.txt").expect("stat").is_none(),
            "what an older version put in the trash never leaves"
        );
    }

    /// Second audit, 2026-12-26: a machine whose clock is two months late puts
    /// a file in the trash, for thirty days that were over before anybody saw
    /// it, and the next machine to look deleted it for good. The other way
    /// round, what this machine put there leaves on its day. Sabotage: go by
    /// the day the marker says.
    #[test]
    fn red_team_a_late_clock_does_not_empty_the_trash_of_the_others() {
        use itsanas_store::deletion;
        let dir = tempfile::tempdir().expect("tempdir");
        let pass = "a passphrase";
        let (late, phrase) =
            itsanas_node::Node::create(&dir.path().join("late"), pass, "camille").expect("node");
        let home = dir.path().join("me");
        let node = itsanas_node::Node::restore(&home, pass, "camille", &phrase.0).expect("node");
        let day = itsanas_store::trash::DAY;
        let now = itsanas_store::now_unix();
        late.store
            .write_file("theirs.txt", b"bytes")
            .expect("write");
        deletion::trash_shared(&late.store, "theirs.txt", now - 60 * day, 30).expect("trash");
        late.store.flush_segment().expect("flush");
        crate::testing::serving(&late, |at| {
            crate::daemon::sync_for_test(&node, &at.to_string(), itsanas_policy::Scope::Everything);
        });
        node.store.write_file("mine.txt", b"bytes").expect("write");
        deletion::trash_shared(&node.store, "mine.txt", now - 60 * day, 30).expect("trash");
        node.store.flush_segment().expect("flush");

        let there = |path: &str| node.store.stat(path).expect("stat").is_some();
        assert!(there("theirs.txt"), "it never came");
        crate::phone::purged_trash(&node).expect("purge");
        assert!(
            there("theirs.txt"),
            "gone before anybody saw it in the trash"
        );
        assert!(!there("mine.txt"), "what is due here never leaves");
        let due = |at| deletion::due_here(&node.store, &node.vault, at).expect("due");
        assert_eq!(due(now + 29 * day), [""; 0]);
        assert_eq!(due(now + 31 * day), ["theirs.txt"]);
    }

    /// Red team of the second audit: a phone that has a file as it was, and the
    /// log of its newer version alone. Put back from the trash there, the old
    /// one came over the new one everywhere; and a delete it had asked of the
    /// old one, confirmed, took the new one. Sabotages: write again what is
    /// here; compare with what is here.
    #[test]
    fn red_team_a_phone_behind_neither_puts_back_nor_deletes_the_older_file() {
        use itsanas_store::deletion;
        let dir = tempfile::tempdir().expect("tempdir");
        let pass = "a passphrase";
        let (desk, phrase) =
            itsanas_node::Node::create(&dir.path().join("desk"), pass, "camille").expect("node");
        let home = dir.path().join("phone");
        let phone = itsanas_node::Node::restore(&home, pass, "camille", &phrase.0).expect("node");
        let meet = |moves| {
            crate::testing::serving(&desk, |at| {
                crate::daemon::sync_for_test(&phone, &at.to_string(), moves);
            });
        };
        let write = |text: &[u8]| {
            for path in ["back.txt", "confirmed.txt"] {
                desk.store.write_file(path, text).expect("write");
            }
            desk.store.flush_segment().expect("flush");
        };
        write(b"first");
        meet(itsanas_policy::Scope::Everything);
        let now = itsanas_store::now_unix();
        itsanas_store::trash::put(&phone.store, "confirmed.txt", now, 30).expect("put");
        write(b"second, longer");
        deletion::trash_shared(&desk.store, "back.txt", now, 30).expect("trash");
        desk.store.flush_segment().expect("flush");
        meet(itsanas_policy::Scope::Metadata);
        let held = phone.store.read_file("back.txt").expect("read");
        assert_eq!(held.as_deref(), Some(&b"first"[..]), "it came whole");

        assert!(deletion::restore_shared(&phone.store, &phone.vault, "back.txt").expect("back"));
        let paths = ["confirmed.txt".to_owned()];
        crate::phone::trash_delete_many(&phone, &paths).expect("confirm");
        let held = phone.store.stat("confirmed.txt").expect("stat");
        assert!(held.is_some(), "a delete asked of another file was done");
        let second = *blake3::hash(b"second, longer").as_bytes();
        for path in ["back.txt", "confirmed.txt"] {
            let now = itsanas_store::newest_content(&phone.store, &phone.vault, path);
            assert_eq!(now.expect("read"), Some(second), "{path}");
        }
        meet(itsanas_policy::Scope::Everything);
        for path in ["back.txt", "confirmed.txt"] {
            let read = phone.store.read_file(path).expect("read");
            assert_eq!(read.as_deref(), Some(&b"second, longer"[..]), "{path}");
        }
    }

    /// A long list goes in jobs an older daemon reads whole, every file named
    /// once and in order; anything else goes as it is. Sabotage: one job.
    #[test]
    fn red_team_a_long_list_is_handed_in_parts_an_older_daemon_reads() {
        let paths: Vec<String> = (0..2_000).map(|n| format!("photos/{n:06}.jpg")).collect();
        let delete = super::TrashAction::Delete {
            paths: paths.clone(),
        };
        let parts = super::in_parts(&super::words(&delete), crate::jobs::OLD_NAME_BYTES);
        let mut named = Vec::new();
        for part in &parts {
            assert!(part.len() <= crate::jobs::OLD_NAME_BYTES, "cut by the old");
            let files = part.strip_prefix("delete\t--\t").expect("a command");
            named.extend(files.split('\t').map(str::to_owned));
        }
        assert_eq!(named, paths);
        let empty = super::words(&super::TrashAction::Empty);
        assert_eq!(super::in_parts(&empty, 1), ["empty"]);
    }

    /// Emptying many files out of the trash seals one segment, not two per
    /// file: a few hundred would push this device's chain past what a listing
    /// walks. Sabotage: `trash_delete_many` calling `trash_delete` per path.
    #[test]
    fn purging_many_from_the_trash_writes_one_segment() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("me");
        let (node, _) = itsanas_node::Node::create(&home, "a passphrase", "camille").expect("node");
        let paths: Vec<String> = (0..40).map(|n| format!("old/{n:02}.txt")).collect();
        for path in &paths {
            node.store.write_file(path, path.as_bytes()).expect("write");
        }
        node.store.flush_segment().expect("seal");
        itsanas_store::trash::delete_many(
            &node.store,
            &node.vault,
            &paths,
            itsanas_store::now_unix(),
        )
        .expect("into the trash");
        super::everything(&node).expect("the trash, read once");
        let before = node.store.segments().expect("segments").len();

        super::purge(&node, &paths).expect("purge");

        assert_eq!(
            node.store.segments().expect("segments").len(),
            before + 1,
            "each file purged sealed its own segments"
        );
        assert!(
            super::everything(&node).expect("the trash").is_empty(),
            "a purged file is still in the trash"
        );
        for path in &paths {
            assert!(
                node.store.tombstone(path).expect("read").is_some(),
                "{path} was not deleted for good"
            );
        }
    }

    /// A protected-files record that cannot be read stops a delete for good
    /// before anything goes: read as empty, it would send a file this machine
    /// keeps to the tombstones, and every machine would delete it. Sabotage:
    /// `trash_delete_many` reading the record with `deletion::protected`.
    #[test]
    fn red_team_an_unreadable_protected_record_deletes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("me");
        let (node, _) = itsanas_node::Node::create(&home, "a passphrase", "camille").expect("node");
        node.store
            .write_file("kept.txt", b"kept here")
            .expect("write");
        node.store.flush_segment().expect("seal");
        std::fs::write(node.store.root().join("protected"), [0xff; 7]).expect("garbage");

        let answer = crate::phone::trash_delete_many(&node, &["kept.txt".to_owned()]);

        assert!(answer.is_err(), "an unreadable record was read as empty");
        assert!(
            node.store.tombstone("kept.txt").expect("read").is_none(),
            "a file was deleted for good on every machine"
        );
    }
}
