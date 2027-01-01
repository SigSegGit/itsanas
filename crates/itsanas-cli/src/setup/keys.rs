//! Showing the 24 words again, and changing the passphrase, from Settings.
//!
//! Both start from the passphrase the person types in a native window, never in
//! the page: what comes back to the page is a sentence, not a secret. The words
//! are shown by the same window that showed them when the account was made.

use std::path::Path;

use itsanas_node::{coordinator::set_escrow_as, node::Identity};

use super::{SecretPrompt, ServiceControl, forgot, sign};
use crate::{
    error::{CliError, Result},
    node::Node,
};

/// Make sure the person at this machine is the account's, before a delete that
/// cannot be undone or a rule that keeps less (HANDOVER §8 13): the system's
/// own check when the passphrase is sealed behind it (Windows Hello, Touch ID),
/// the passphrase in a native window otherwise. Refused, nothing is done.
///
/// # Errors
///
/// When nobody answers, the system refuses, or the passphrase is wrong.
pub(crate) fn prove_identity(home: &Path, prompt: &mut dyn SecretPrompt, why: &str) -> Result<()> {
    let passphrase = if super::unlock::is_on(home) {
        super::unlock::opened(home, super::unlock::platform_gate).map_err(CliError::Usage)?
    } else {
        prompt.passphrase(&sign::account_purpose(home, why))?
    };
    Identity::secrets(home, &passphrase)?;
    Ok(())
}

/// Ask the passphrase, then show the account's 24 words in the prompt's window.
pub(crate) fn show_words(home: &Path, prompt: &mut dyn SecretPrompt) -> Result<String> {
    if !Node::exists(home) {
        return Err(CliError::NoNode(home.to_path_buf()));
    }
    let passphrase = prompt.passphrase(&sign::account_purpose(home, "to show its 24 words"))?;
    // Wrong passphrase: refused here, with nothing shown.
    let phrase = Identity::recovery_phrase(home, &passphrase)?;
    prompt.show_words(phrase.as_str())?;
    Ok("The 24 words were shown in the window. Nothing was kept anywhere new.".to_owned())
}

/// Keep a recovery copy of the account at its coordinator, sealed under the
/// passphrase of this machine, or take it back (`keep` false).
///
/// With it a machine joins from the account's name and that passphrase alone,
/// which is what a machine with no screen has. Beside the daemon: the keystore
/// and the configuration, never the store.
pub(crate) fn recovery_copy(
    home: &Path,
    prompt: &mut dyn SecretPrompt,
    keep: bool,
) -> Result<String> {
    if !Node::exists(home) {
        return Err(CliError::NoNode(home.to_path_buf()));
    }
    let why = if keep {
        "to keep a recovery copy"
    } else {
        "to take its recovery copy back"
    };
    let passphrase = prompt.passphrase(&sign::account_purpose(home, why))?;
    let secrets = Identity::secrets(home, &passphrase)?;
    let identity = Identity::open(home, &passphrase)?;
    let sealed = keep.then_some(passphrase.as_str());
    set_escrow_as(
        &identity.config,
        &identity.device,
        sealed,
        secrets.as_bytes(),
    )?;
    Ok(if keep {
        "The recovery copy is kept. Another machine joins with the account's name and this passphrase."
    } else {
        "The recovery copy is removed. Another machine joins with the 24 words."
    }
    .to_owned())
}

/// Change the passphrase of this machine's keystore: the current one is asked
/// first and proven, then the new one (asked again when refused), and the copy
/// the service reads is renewed when there was one. The same re-sealing
/// `itsanas passphrase` does.
pub(crate) fn change_passphrase(
    home: &Path,
    prompt: &mut dyn SecretPrompt,
    service: &dyn ServiceControl,
) -> Result<String> {
    if !Node::exists(home) {
        return Err(CliError::NoNode(home.to_path_buf()));
    }
    let current = prompt.passphrase(&sign::account_purpose(home, "to change it"))?;
    Identity::secrets(home, &current)?;
    let new = forgot::new_passphrase(prompt, service)?;
    let stored = service.stored_passphrase().is_some();
    super::unlock::changing(home, &new, super::unlock::platform_gate, || {
        Node::change_passphrase(home, &current, &new)
    })?;
    // A phone says it holds none while a finger or an option guards its copy:
    // it is told all the same, and keeps what the person lets it keep.
    if stored || service.holds_the_store_itself() {
        // Otherwise the service would start next time with a passphrase that
        // opens nothing.
        service.store_passphrase(&new)?;
    }
    Ok(if stored {
        "The passphrase is changed, and the background service has the new one.".to_owned()
    } else {
        "The passphrase is changed.".to_owned()
    })
}
