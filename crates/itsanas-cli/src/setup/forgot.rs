//! "I forgot my passphrase": the 24 words replace the keys on this machine.
//!
//! Reachable before unlocking, which is the point: nothing here needs the old
//! passphrase, only the words the account was made with. The new keystore is
//! sealed under a passphrase chosen now; the account is the same, the device is
//! a new one (a device key is made with the node), so the old device is asked to
//! be forgotten once the new one is enrolled.
//!
//! Order matters, because a mistake here destroys the only copy of the keys:
//! everything that can refuse (the words, whose account they open, the new
//! passphrase) is settled before anything is touched; the old node is set aside
//! rather than deleted, put back if the new one cannot be made, and kept until
//! every file it alone held is in the new one ([`crate::replaced`]).

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use itsanas_crypto::{DeviceId, DeviceKeys, MasterSecret, UserKeys};
use itsanas_node::node::VAULT_MARKER;

use super::{OwnerCheck, Secret, SecretPrompt, ServiceControl, service, wait_until};
use crate::{
    config::Config,
    error::{CliError, Result},
    node::Node,
    replaced::Came,
};

/// How many times the new passphrase is asked for before the whole thing stops.
const ATTEMPTS: usize = 3;

/// Replace the node in `home` with one made from the words the prompt is given,
/// sealed under a new passphrase. Says what was done.
///
/// `owner_check` asks the coordinator whose account the name is: words of another
/// account are refused, and a coordinator that cannot be asked does not stop a
/// person from recovering their own.
pub(crate) fn forgot(
    home: &Path,
    prompt: &mut dyn SecretPrompt,
    service: &dyn ServiceControl,
    owner_check: OwnerCheck,
) -> Result<Forgotten> {
    if !Node::exists(home) {
        return Err(CliError::NoNode(home.to_path_buf()));
    }
    let config = Config::load(&Node::config_path(home))?;

    let (words, master) = super::words::ask(prompt, |_| {})?;
    refuse_words_of_another_account(&config, &master, owner_check)?;
    let passphrase = new_passphrase(prompt, service)?;

    let old_device = std::fs::read_to_string(vault_marker(home, &config))
        .ok()
        .and_then(|text| text.trim().parse::<DeviceId>().ok());

    // Nothing can refuse from here on but the disk. The service is stopped so
    // the store can move; it is started again whatever happens.
    let managed = service.installed();
    if managed {
        service.stop()?;
    }
    let wait = if managed { 20 } else { 0 };
    let free = wait_until(Duration::from_secs(wait), || {
        !itsanas_store::Store::is_locked(Node::store_path(home))
    });
    if let Err(error) = refuse_what_cannot_move(home, &master, free) {
        if managed {
            let _ = service.start();
        }
        return Err(error);
    }
    let sealed = super::unlock::is_on(home) || super::unlock::was_on(home);
    let result = replace(home, &config, &words, &passphrase, old_device);
    if managed {
        // The new passphrase, where the service reads it: the old one opens
        // nothing now. Protected as the old one was, or, that refused, in clear.
        let gate = super::unlock::platform_gate;
        let again = || super::unlock::seal_again(home, &passphrase, gate).is_ok();
        if result.is_ok() && !(sealed && again()) {
            let _ = service.store_passphrase(&passphrase);
        }
        let _ = service.start();
    }
    result
}

/// What came of replacing the keys of a machine from the 24 words.
#[derive(Clone, Debug)]
pub struct Forgotten {
    /// The account, the same as before.
    pub username: String,
    /// The files that were on this machine alone.
    pub came: Came,
    /// The old device is on the account's list until the network is reached.
    pub still_listed: bool,
}

impl fmt::Display for Forgotten {
    /// A sentence a line, what varies at its end: the page translates what is
    /// before it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The keys on this machine are replaced, under the new passphrase. The account is the same: {}",
            self.username
        )?;
        if self.came.brought > 0 {
            write!(
                f,
                "\nFiles that were only on this machine and are still in the account: {}",
                self.came.brought
            )?;
        }
        match self.came.left {
            Some(0) => {}
            Some(left) => write!(
                f,
                "\nFiles that could not be brought over yet, tried again each time ITSaNAS starts: {left}"
            )?,
            None => f.write_str(
                "\nWhat the old keys kept here could not be read: files that were only on this machine may be missing.",
            )?,
        }
        if let Some(kept) = &self.came.kept_in {
            write!(f, "\nThe old data is kept in: {}", kept.display())?;
        }
        if self.still_listed {
            f.write_str(
                "\nThe old device is still on the account's list: it leaves it once the network is reached.",
            )?;
        }
        Ok(())
    }
}

/// Refuse a store another program holds, and one of another account: the
/// words are checked against the disk too, since nobody may have answered for
/// the name.
fn refuse_what_cannot_move(home: &Path, master: &MasterSecret, free: bool) -> Result<()> {
    if !free {
        return Err(CliError::Usage(
            "another ITSaNAS program still holds this node; nothing was changed".to_owned(),
        ));
    }
    let user = UserKeys::derive(master);
    let owner = user.user_id();
    let of = itsanas_store::Store::open(Node::store_path(home), user, DeviceKeys::generate()?)
        .and_then(|store| store.first_segment());
    match of {
        Ok(Some(segment)) if segment.owner != owner => Err(CliError::Usage(
            "these words are not the words of the account on this machine; nothing was changed"
                .to_owned(),
        )),
        _ => Ok(()),
    }
}

/// The account the name belongs to at the coordinator, when it answers, must be
/// the one the words open.
fn refuse_words_of_another_account(
    config: &Config,
    master: &MasterSecret,
    owner_check: OwnerCheck,
) -> Result<()> {
    let Some(address) = config.coordinator.as_deref() else {
        return Ok(());
    };
    if config.username.is_empty() {
        return Ok(());
    }
    if let Ok(Some(owner)) = owner_check(address, &config.username)
        && owner != UserKeys::derive(master).user_id()
    {
        return Err(CliError::Usage(format!(
            "these words are not the words of the account {:?}; nothing was changed",
            config.username
        )));
    }
    Ok(())
}

/// A new passphrase, asked again when it is refused.
pub(super) fn new_passphrase(
    prompt: &mut dyn SecretPrompt,
    service: &dyn ServiceControl,
) -> Result<Secret> {
    let mut last = None;
    for _ in 0..ATTEMPTS {
        let passphrase = prompt.new_passphrase()?;
        let refusal = crate::node::check_new_passphrase(&passphrase)
            .err()
            .or_else(|| {
                service
                    .installed()
                    .then(|| service::fits_service_file(std::env::consts::OS, &passphrase).err())
                    .flatten()
            });
        match refusal {
            None => return Ok(passphrase),
            Some(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| CliError::Usage("no passphrase was given".to_owned())))
}

/// The marker of the vault, read before anything moves: whose it is.
fn vault_marker(home: &Path, config: &Config) -> PathBuf {
    Node::vault_path(home, config).join(VAULT_MARKER)
}

/// In a node set aside, until the one that takes its place has its
/// configuration and its vault: the old device's id. Cut before, the next
/// opening goes on ([`finish`]).
const REPLACING: &str = "replacing";

/// Move the node at `home` beside it.
pub(super) fn set_aside(home: &Path, old_device: Option<DeviceId>) -> Result<PathBuf> {
    let aside = crate::replaced::beside(home, itsanas_discover::now_unix());
    let io = |path: PathBuf| move |source| CliError::Io { path, source };
    let old = old_device.map_or_else(String::new, |old| old.to_hex());
    std::fs::write(home.join(REPLACING), old).map_err(io(home.join(REPLACING)))?;
    std::fs::rename(home, &aside).map_err(io(home.to_path_buf()))?;
    Ok(aside)
}

/// Go on with a replacement that was cut: what was set up on the machine set
/// aside in `aside` is given to `node`, for its next opening. True once there is
/// nothing more to do of it; [`crate::replaced::bring`] brings the rest.
pub(crate) fn finish(node: &Node, aside: &Path) -> Result<bool> {
    let marker = aside.join(REPLACING);
    let Ok(old) = std::fs::read_to_string(&marker) else {
        return Ok(true);
    };
    let mut config = Config::load(&Node::config_path(aside))?;
    if config.username != node.config.username {
        // Another account was set up here since: none of this is for it.
        return Ok(false);
    }
    let mut done = true;
    if let Some(vault) = config.vault.clone() {
        if node.config.vault.as_ref() == Some(&vault) {
            // Used since this opening; what came before it is in the home.
            done = crate::replaced::bring_vault(node, &node.home.join("vault"))? == 0;
        } else {
            let at = vault.join(VAULT_MARKER);
            let mine = node.store.device_id().to_hex();
            let whose = std::fs::read_to_string(&at).unwrap_or_default();
            let is_ours = [old.trim(), &mine].contains(&whose.trim()) && !whose.trim().is_empty();
            if is_ours && node.config.vault.is_none() {
                std::fs::write(&at, mine).map_err(|source| CliError::Io { path: at, source })?;
                done = false;
            } else {
                // Its disk is not here, as in `make_anew`.
                config.vault = None;
                config.pledge_bytes = 0;
            }
        }
    }
    // What was chosen on this machine since comes first.
    let now = &node.config;
    config.coordinators.clone_from(&now.coordinators);
    if now.coordinator.is_some() {
        config.coordinator.clone_from(&now.coordinator);
        config
            .coordinator_device
            .clone_from(&now.coordinator_device);
    }
    if now.folder.is_some() {
        config.folder.clone_from(&now.folder);
    }
    if now.vault.is_some() {
        config.vault.clone_from(&now.vault);
    }
    if now.pledge_bytes > 0 {
        config.pledge_bytes = now.pledge_bytes;
    }
    config.save(&Node::config_path(&node.home))?;
    if done {
        let _ = std::fs::remove_file(marker);
    }
    Ok(done)
}

/// Set the old node aside, make the new one, bring what the old one alone
/// held; put the old back when the new could not be made.
fn replace(
    home: &Path,
    config: &Config,
    words: &str,
    passphrase: &Secret,
    old_device: Option<DeviceId>,
) -> Result<Forgotten> {
    let aside = set_aside(home, old_device)?;
    let node = match make_anew(home, &aside, config, words, passphrase, old_device) {
        Ok(node) => node,
        Err(error) => {
            put_back(home, &aside, config, old_device);
            return Err(error);
        }
    };
    let _ = std::fs::remove_file(aside.join(REPLACING));
    let came = crate::replaced::bring(&node, &aside);

    // Best effort, and last: the keys are replaced whether or not the network
    // answers, and what the old device wrote is said again by then. One that
    // cannot be withdrawn now is at a next opening.
    let now = itsanas_discover::now_unix();
    let still_listed = node.config.coordinator.is_some()
        && old_device.is_some_and(|old| {
            let told = crate::register_only(&node)
                .and_then(|()| crate::coordinator::forget_device(&node, old, now));
            if told.is_err() {
                crate::account::remember_to_withdraw(home, old, node.store.owner(), None);
            }
            told.is_err()
        });
    Ok(Forgotten {
        username: config.username.clone(),
        came,
        still_listed,
    })
}

/// The new node, over the vault of the old one: what it holds for the
/// account's other machines and for other people stays where it is, and the
/// space offered on the disk it was offered on.
fn make_anew(
    home: &Path,
    aside: &Path,
    config: &Config,
    words: &str,
    passphrase: &Secret,
    old_device: Option<DeviceId>,
) -> Result<Node> {
    let node = Node::restore(home, passphrase, &config.username, words)?;
    let device = node.store.device_id();
    drop(node);

    let mut config = config.clone();
    if config.vault.is_some() && old_device.is_none() {
        // Its disk is not here: nothing is offered on this one in its place.
        config.vault = None;
        config.pledge_bytes = 0;
    }
    let io = |path: &Path| {
        let path = path.to_owned();
        move |source| CliError::Io { path, source }
    };
    // Marked first: under the old device's name the vault opens for nobody, and
    // the run may be cut anywhere.
    if old_device.is_some() {
        let marker = vault_marker(if config.vault.is_none() { aside } else { home }, &config);
        std::fs::write(&marker, device.to_hex()).map_err(io(&marker))?;
    }
    if config.vault.is_none() && old_device.is_some() {
        let (old, new) = (aside.join("vault"), home.join("vault"));
        std::fs::remove_dir_all(&new).map_err(io(&new))?;
        std::fs::rename(&old, &new).map_err(io(&old))?;
    }
    config.save(&Node::config_path(home))?;
    let node = Node::open(home, passphrase)?;
    // What the old device signed of its holdings, no key here signs any more.
    for (owner, _) in node.vault.owners_told()? {
        node.vault.forget_held(owner)?;
    }
    Ok(node)
}

/// The old node where it was, with its vault.
fn put_back(home: &Path, aside: &Path, config: &Config, old_device: Option<DeviceId>) {
    let (old, new) = (aside.join("vault"), home.join("vault"));
    if !old.exists() && new.exists() && std::fs::rename(&new, &old).is_err() {
        // Nothing is deleted with that vault in it.
        return;
    }
    if let Some(device) = old_device {
        let _ = std::fs::write(vault_marker(aside, config), device.to_hex());
    }
    let _ = std::fs::remove_dir_all(home);
    if std::fs::rename(aside, home).is_ok() {
        let _ = std::fs::remove_file(home.join(REPLACING));
    }
}
