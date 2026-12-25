//! `itsanas signout` and `itsanas signin`: 0f's "Disconnect", from a terminal.
//!
//! Signing out is not leaving. The keys, the store and what this machine
//! holds for other members stay on this disk; only the passphrase file the
//! background service reads is deleted, and the service is stopped and kept
//! from starting at logon -- so nothing on this machine can unlock the
//! account until somebody types the passphrase again. That is what a person
//! lending the machine, or selling it next week, wants from "sign out".
//! Leaving the network for good is `itsanas leave`; removing everything is
//! `install/clean.*`.

use std::{path::Path, time::Duration};

use itsanas_node::node::Identity;

use super::{SecretPrompt, ServiceControl, secrets, service, wait_until};
use crate::{
    error::{CliError, Result},
    node::Node,
};

/// What signing out means for the others, in plain words. Said every time:
/// a person who signs out for a month should know whom it costs.
pub(crate) const SIGNED_OUT: &str = "Signed out. Your files, this machine's keys and what it \
     holds for the other members all stay on this disk. While signed out this machine neither \
     syncs nor answers the others' checks, so the copies it keeps for them stop counting until \
     you come back. Sign back in with `itsanas signin`.";

/// Stop the service, keep it from starting at logon, and delete the file it
/// reads the passphrase from. Returns what was done, for a terminal or a page.
pub(crate) fn sign_out(home: &Path, service: &dyn ServiceControl) -> Result<String> {
    if !Node::exists(home) {
        return Err(CliError::NoNode(home.to_path_buf()));
    }
    let mut done = Vec::new();
    if service.installed() {
        // Autostart off first: a service that restarts on failure would
        // otherwise be started again by its supervisor while the file goes.
        service.set_autostart(false)?;
        let _ = service.stop();
        done.push("the background service is stopped and will not start at logon");
    }
    let store = Node::store_path(home);
    // The service manager is not enough: on Windows ending the logon task
    // leaves its PowerShell wrapper and the daemon running (hand test,
    // 2026-10-22). The daemon is asked directly as well; a stop exits 0,
    // which no supervisor restarts.
    if !service.holds_the_store_itself()
        && !wait_until(Duration::from_secs(20), || {
            !itsanas_store::Store::is_locked(&store)
        })
        && !crate::lifecycle::stop_and_wait(home)
    {
        return Err(CliError::Usage(
            "a daemon still holds this node two minutes after being asked to stop (one \
             started by hand, or an older version that does not know the request): stop \
             itsanas.exe in the Task Manager or Activity Monitor, then sign out again. The \
             passphrase file was left in place"
                .to_owned(),
        ));
    }
    done.push(service.forget_passphrase()?);
    if super::unlock::is_on(home) {
        // Before the seal goes: signing in again seals it again.
        super::unlock::note_was_on(home, true)?;
        super::unlock::forget(home)?;
        done.push("its sealed copy is deleted too; signing in again seals it as before");
    } else {
        super::unlock::note_was_on(home, false)?;
    }
    Ok(done.join("; "))
}

/// Ask the passphrase, prove it opens this machine's keys, write it back
/// where the service reads it, and start the service.
pub(crate) fn sign_in(
    home: &Path,
    service: &dyn ServiceControl,
    prompt: &mut dyn SecretPrompt,
) -> Result<String> {
    sign_in_with(home, service, prompt, super::unlock::platform_gate)
}

/// [`sign_in`], `gate` asking the person when the passphrase is sealed here.
pub(crate) fn sign_in_with(
    home: &Path,
    service: &dyn ServiceControl,
    prompt: &mut dyn SecretPrompt,
    gate: super::unlock::Gate,
) -> Result<String> {
    if !Node::exists(home) {
        return Err(CliError::NoNode(home.to_path_buf()));
    }
    let passphrase = prompt.passphrase(&account_purpose(home, "to sign it back in"))?;
    // Checked before anything is written: a mistyped passphrase saved for
    // the service is a daemon that fails at every logon, silently.
    Identity::open(home, &passphrase)?;
    let kept = if super::unlock::is_on(home) || super::unlock::was_on(home) {
        // In clear beside its seal, the seal would protect nothing.
        super::unlock::seal_again(home, &passphrase, gate).map_err(|why| {
            CliError::Usage(format!(
                "nothing was changed: the passphrase is sealed here and could not be sealed again ({why}); `itsanas signout`, twice if it speaks of the seal, goes without it"
            ))
        })?;
        super::unlock::note_was_on(home, false)?;
        "the passphrase is sealed as before".to_owned()
    } else {
        service.store_passphrase(&passphrase)?
    };
    if !service.installed() {
        return Ok(format!(
            "signed in: {kept}. No background service is installed; `itsanas setup` installs \
             one, or start the node with `itsanas daemon`"
        ));
    }
    service.set_autostart(true)?;
    service.start()?;
    Ok("signed in: the background service runs again and starts at logon".to_owned())
}

/// `itsanas signout --everywhere`: each account this machine runs, what an
/// uninstall asks before the program goes. One that refuses stops no other.
pub(crate) fn signout_everywhere(homes: &[(String, std::path::PathBuf)]) -> Result<()> {
    let mut refused = None;
    for (name, home) in homes {
        let instance = (name != "(unnamed)").then_some(name.as_str());
        let platform = service::Platform::of_this_machine(home, instance);
        match sign_out(home, &platform) {
            Ok(done) => println!("{name}: {done}."),
            Err(error) => {
                eprintln!("{name}: {error}");
                refused = Some(error);
            }
        }
    }
    refused.map_or(Ok(()), Err)
}

/// `itsanas signout`.
pub(crate) fn signout(home: &Path, instance: Option<&str>) -> Result<()> {
    let platform = service::Platform::of_this_machine(home, instance);
    let done = sign_out(home, &platform)?;
    println!("{done}.");
    println!();
    println!("{SIGNED_OUT}");
    Ok(())
}

/// What a passphrase window says it is for: which account, which machine,
/// which passphrase, and that it is not the 24 words. "This machine's
/// passphrase" alone, on a laptop with three accounts, left the person
/// guessing whose (hand test, 2026-10-22).
pub(crate) fn account_purpose(home: &Path, why: &str) -> String {
    let account = crate::config::Config::load(&Node::config_path(home))
        .ok()
        .map(|config| config.username)
        .filter(|name| !name.is_empty())
        .map_or_else(|| home.display().to_string(), |name| format!("'{name}'"));
    format!(
        "The passphrase of the account {account} on this machine, {why}: the one chosen when \
         this account was set up here. Not the 24 recovery words."
    )
}

/// `itsanas signin`.
pub(crate) fn signin(home: &Path, instance: Option<&str>) -> Result<()> {
    let platform = service::Platform::of_this_machine(home, instance);
    let mut prompt = secrets::Native::new(secrets::choose()?);
    println!("{}", sign_in(home, &platform, &mut prompt)?);
    Ok(())
}
