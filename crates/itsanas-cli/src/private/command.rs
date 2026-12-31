//! `itsanas private`: the private folders from a terminal.

use std::cell::RefCell;
use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Subcommand;
use itsanas_store::now_unix;
use itsanas_store::private::{id_from, id_text};
use zeroize::Zeroizing;

use super::{Copies, Door, File, Locked, Moved, Open, all, create, kept, usage};
use crate::desk::Ask;
use crate::error::{CliError, Result};
use crate::failure::{Answer, Failure};
use crate::node::{Identity, Node};

/// Where the password comes from when there is no terminal.
const PASSWORD_ENV: &str = "ITSANAS_PRIVATE_PASSWORD";

#[derive(Debug, Subcommand)]
pub(crate) enum PrivateAction {
    /// The private folders that are not hidden.
    List {
        /// Those that are hidden too, by their number, once the passphrase of
        /// the account is given.
        #[arg(long)]
        hidden: bool,
    },
    /// Make a private folder.
    New {
        title: String,
        /// Say nowhere that it is there: `-` and its password open it.
        #[arg(long, conflicts_with = "shown")]
        hidden: bool,
        /// Show its title.
        #[arg(long)]
        shown: bool,
    },
    /// What is in a private folder: its title, or `-` for a hidden one.
    Ls { folder: String },
    /// Move files of the account in.
    Add {
        folder: String,
        #[arg(required = true)]
        paths: Vec<String>,
        /// Even when the same content stays elsewhere, or another account has it.
        #[arg(long)]
        anyway: bool,
    },
    /// Put a file of this machine in, which stays where it is.
    Put {
        folder: String,
        source: PathBuf,
        /// What it is called there.
        name: Option<String>,
    },
    /// Write a file of a private folder to this machine, in clear.
    Get {
        folder: String,
        name: String,
        destination: PathBuf,
    },
    /// Move a file out: an ordinary file of the account again.
    Out {
        folder: String,
        name: String,
        /// Where; under its name otherwise.
        to: Option<String>,
    },
    /// Give a file another name or folder.
    Mv {
        folder: String,
        name: String,
        to: String,
    },
    /// Put a file in the folder's trash, for 30 days.
    Rm {
        folder: String,
        name: String,
        /// Delete it for good.
        #[arg(long)]
        now: bool,
    },
    /// Take a file out of the folder's trash.
    Restore { folder: String, name: String },
    /// Change what a private folder is called, whether it is hidden, its password.
    Set {
        folder: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, conflicts_with = "shown")]
        hidden: bool,
        #[arg(long)]
        shown: bool,
        /// Ask for another password.
        #[arg(long)]
        password: bool,
    },
    /// Whether folders made from now on are `hidden` or `shown`.
    Default { how: String },
    /// Destroy on this machine the old copies of what went into the private
    /// folders, which the account opens without their password. A machine that
    /// was away and still needs one has it no more from here.
    Destroy,
    /// Delete a folder nobody has the password of, with all that is in it.
    Forgotten {
        /// Its title, or its number in `itsanas private list --hidden`.
        folder: String,
    },
}

fn refused(failure: &Failure) -> CliError {
    CliError::Usage(failure.message())
}

fn read(what: &str) -> Result<Zeroizing<String>> {
    if let Ok(value) = std::env::var(PASSWORD_ENV) {
        return Ok(Zeroizing::new(value));
    }
    if !std::io::stdin().is_terminal() {
        return Err(CliError::Usage(format!(
            "no terminal to ask on. Set {PASSWORD_ENV}, which any program able to read this one's environment can then read"
        )));
    }
    rpassword::prompt_password(format!("{what}: "))
        .map(Zeroizing::new)
        .map_err(|source| CliError::Io {
            path: PathBuf::from("<terminal>"),
            source,
        })
}

fn new_password() -> Result<Zeroizing<String>> {
    let password = read("Password of the private folder")?;
    super::check_password(&password).map_err(|why| refused(&why))?;
    if read("The same again")? != password {
        return Err(CliError::Usage("the two are not the same".to_owned()));
    }
    Ok(password)
}

/// The passphrase of the account, for what a hidden folder does not say.
fn owner(home: &Path) -> Result<()> {
    let passphrase = crate::opening::passphrase(false)?;
    Identity::secrets(home, &passphrase)?;
    Ok(())
}

struct At<'a> {
    home: &'a Path,
    door: Door<'a>,
}

pub(crate) fn run(home: &Path, action: Option<PrivateAction>) -> Result<()> {
    if !Node::exists(home) {
        return Err(CliError::NoNode(home.to_path_buf()));
    }
    let opened: RefCell<Option<Node>> = RefCell::new(None);
    let door = |ask: &Ask| -> Answer {
        let mut opened = opened.borrow_mut();
        if opened.is_none()
            && let Some(answer) = crate::desk::ask(home, ask)
        {
            return answer;
        }
        let node = match &mut *opened {
            Some(node) => node,
            none => none.insert(
                crate::opening::open(home).map_err(|error| Failure::Usage(error.to_string()))?,
            ),
        };
        ask.on(node)
    };
    let at = At { home, door: &door };
    let said = at.act(action.unwrap_or(PrivateAction::List { hidden: false }))?;
    println!("{said}");
    Ok(())
}

/// The folder `said` names, by its title or its number.
pub(super) fn named<'f>(folders: &'f [Locked], said: &str) -> super::Result<&'f Locked> {
    let id = id_from(said);
    let named = |one: &&Locked| Some(one.id) == id || one.title.as_deref() == Some(said);
    let found: Vec<&Locked> = folders.iter().filter(named).collect();
    match found[..] {
        [one] => Ok(one),
        [] => Err(usage("no private folder is called that")),
        _ => {
            let numbers: Vec<String> = found.iter().map(|one| id_text(&one.id)).collect();
            Err(usage(format!(
                "several private folders are called that, say the number of one: {}",
                numbers.join(", ")
            )))
        }
    }
}

impl At<'_> {
    fn act(&self, action: PrivateAction) -> Result<String> {
        if let PrivateAction::List { hidden: true } | PrivateAction::Forgotten { .. } = action {
            owner(self.home)?;
        }
        self.done(action).map_err(|why| refused(&why))
    }

    fn done(&self, action: PrivateAction) -> super::Result<String> {
        match action {
            PrivateAction::List { hidden } => self.list(hidden),
            PrivateAction::New {
                title,
                hidden,
                shown,
            } => {
                let hidden = hidden || !shown && all(self.door)?.1;
                let password = new_password().map_err(usage)?;
                let made = create(self.door, &title, hidden, &password)?;
                Ok(format!("{} is a private folder now", made.title))
            }
            PrivateAction::Default { how } => {
                let hidden = match how.as_str() {
                    "hidden" => "true",
                    "shown" => "false",
                    _ => return Err(usage("a new private folder is hidden or shown")),
                };
                (self.door)(&Ask::new("private.new", &[("hidden", hidden)]))?;
                Ok(format!("a new private folder is {how}"))
            }
            PrivateAction::Forgotten { folder } => {
                let (folders, _) = all(self.door)?;
                let named = named(&folders, &folder)?;
                let ask = Ask::new("private.erase", &[("id", &id_text(&named.id))]);
                (self.door)(&ask)?;
                Ok("deleted, with all that was in it".to_owned())
            }
            PrivateAction::Ls { folder } => self.ls(&*self.open(&folder)?),
            PrivateAction::Destroy => {
                let told = (self.door)(&Ask::new("private.destroy", &[]))?;
                let told: serde_json::Value = serde_json::from_str(&told).map_err(usage)?;
                let freed = told["freed"].as_u64().unwrap_or(0);
                let freed = itsanas_node::config::format_size(freed);
                Ok(format!("destroyed on this machine: {freed}"))
            }
            PrivateAction::Add {
                folder,
                paths,
                anyway,
            } => {
                let named: Vec<&str> = paths.iter().map(String::as_str).collect();
                let copies = Copies::of(self.door, &named)?;
                if let Some(said) = copies.said().filter(|_| !anyway) {
                    return Err(usage(format!("{said}\nAdd --anyway to move them in")));
                }
                let files: Vec<(String, String)> = paths
                    .into_iter()
                    .map(|path| (path.clone(), last(&path).to_owned()))
                    .collect();
                moved(
                    &self.open(&folder)?.take_known(self.door, &files, &copies)?,
                    "in",
                )
            }
            PrivateAction::Put {
                folder,
                source,
                name,
            } => self.put(&folder, &source, name),
            other => self.on_file(other),
        }
    }

    fn on_file(&self, action: PrivateAction) -> super::Result<String> {
        match action {
            PrivateAction::Get {
                folder,
                name,
                destination,
            } => self.get(&folder, &name, &destination),
            PrivateAction::Out { folder, name, to } => {
                let open = self.open(&folder)?;
                let file = self.file(&open, &name, false)?;
                let to = to.unwrap_or(name);
                moved(&open.give_back(self.door, &[(file, to)])?, "out")
            }
            PrivateAction::Mv { folder, name, to } => {
                let open = self.open(&folder)?;
                let file = self.file(&open, &name, false)?;
                open.rename(self.door, &[(file, to.clone())], None)?;
                Ok(format!("{name} is now {to}"))
            }
            PrivateAction::Rm { folder, name, now } => {
                let open = self.open(&folder)?;
                let file = self.file(&open, &name, false)?;
                if now {
                    open.delete(self.door, &[file])?;
                    return Ok(format!("deleted {name}"));
                }
                open.rename(self.door, &[(file, name.clone())], Some(now_unix()))?;
                Ok(format!("{name} is in the trash of the folder for 30 days"))
            }
            PrivateAction::Restore { folder, name } => {
                let open = self.open(&folder)?;
                let file = self.file(&open, &name, true)?;
                open.rename(self.door, &[(file, name.clone())], None)?;
                Ok(format!("{name} is back"))
            }
            PrivateAction::Set {
                folder,
                title,
                hidden,
                shown,
                password,
            } => {
                let open = self.open(&folder)?;
                let title = title.unwrap_or_else(|| open.title.clone());
                let hidden = hidden || open.hidden && !shown;
                let password = password.then(new_password).transpose().map_err(usage)?;
                let password = password.as_deref().map(String::as_str);
                open.change(self.door, &title, hidden, password)?;
                Ok(if password.is_some() {
                    super::CHANGED.to_owned()
                } else {
                    "changed, on every machine".to_owned()
                })
            }
            _ => Err(usage("nothing to do")),
        }
    }

    fn list(&self, hidden: bool) -> super::Result<String> {
        let (folders, _) = all(self.door)?;
        let mut lines = Vec::new();
        for folder in &folders {
            let name = match &folder.title {
                Some(title) => title.clone(),
                None if hidden => id_text(&folder.id),
                None => continue,
            };
            let size = itsanas_node::config::format_size(folder.bytes);
            lines.push(format!("{name}  ({} files, {size})", folder.files));
        }
        if lines.is_empty() {
            return Ok("no private folder is shown".to_owned());
        }
        Ok(lines.join("\n"))
    }

    fn open(&self, folder: &str) -> super::Result<Arc<Open>> {
        let asked = || read("Password of the private folder").map_err(usage);
        if folder == "-" {
            let found = kept::look(self.home, self.door, &asked()?)?.map_err(|wait| {
                usage(format!(
                    "too many tries. Seconds to wait before the next: {wait}"
                ))
            })?;
            let first = found.into_iter().next();
            return first.ok_or_else(|| usage("no hidden folder opens with that"));
        }
        let (folders, _) = all(self.door)?;
        kept::unlock(self.home, named(&folders, folder)?, &asked()?)
    }

    fn file(&self, open: &Open, name: &str, trashed: bool) -> super::Result<File> {
        let mut files = open.files(self.door)?;
        files.retain(|file| file.name == name && file.trashed.is_some() == trashed);
        if files.len() > 1 && !trashed {
            return Err(usage(format!(
                "two machines gave that name to two files, rename one on the page: {name}"
            )));
        }
        // In the trash, the one that went last.
        files
            .into_iter()
            .max_by_key(|file| file.trashed)
            .ok_or_else(|| usage(format!("no such file in this private folder: {name}")))
    }

    fn ls(&self, open: &Open) -> super::Result<String> {
        open.empty_old(self.door)?;
        let line = |file: File| {
            let size = itsanas_node::config::format_size(file.size);
            let trash = file.trashed.map_or("", |_| "  (in the trash)");
            format!("{size:>10}  {}{trash}", file.name)
        };
        let lines: Vec<String> = open.files(self.door)?.into_iter().map(line).collect();
        Ok(if lines.is_empty() {
            "this private folder is empty".to_owned()
        } else {
            lines.join("\n")
        })
    }

    fn put(&self, folder: &str, source: &Path, name: Option<String>) -> super::Result<String> {
        let open = self.open(folder)?;
        let mut from = std::fs::File::open(source).map_err(usage)?;
        let called = source.file_name().map(|name| name.to_string_lossy());
        let name = name.or_else(|| called.map(std::borrow::Cow::into_owned));
        let name = name.ok_or_else(|| usage("that is no file"))?;
        let made = from.metadata().and_then(|meta| meta.modified()).ok();
        let made = made
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|at| at.as_secs());
        let mut coming = open.begin(self.home, &name, made)?;
        std::io::copy(&mut from, &mut coming.into).map_err(usage)?;
        let name = open.end(self.door, coming)?;
        Ok(format!(
            "{name} is in; {} stays as it was",
            source.display()
        ))
    }

    fn get(&self, folder: &str, name: &str, to: &Path) -> super::Result<String> {
        let open = self.open(folder)?;
        let file = self.file(&open, name, false)?;
        Open::bring(self.door, &file)?;
        let mut into = std::fs::File::create_new(to).map_err(usage)?;
        let mut at = 0;
        while at < file.size {
            let part = open.read(self.door, &file, at)?;
            into.write_all(&part).map_err(usage)?;
            at += part.len() as u64;
        }
        into.sync_all().map_err(usage)?;
        Ok(format!("{} is in clear on this machine", to.display()))
    }
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn moved(moved: &Moved, way: &str) -> super::Result<String> {
    let mut lines: Vec<String> = Vec::new();
    for (name, why) in &moved.failed {
        lines.push(format!("{name} stays where it is: {why}"));
    }
    lines.insert(0, format!("files moved {way}: {}", moved.done));
    if moved.done == 0 && !moved.failed.is_empty() {
        return Err(usage(lines.join("\n")));
    }
    Ok(lines.join("\n"))
}
