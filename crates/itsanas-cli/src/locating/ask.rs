//! Asking another machine of the account where it is, now, and this
//! machine's answer: `itsanas locate ask`, `itsanas locate answer`, the
//! Settings button, and the daemon reading past `SPACING` once when it was
//! asked. Who may ask and what an ask is: [`itsanas_node::places::asks`].

use itsanas_node::config::Locate;

use crate::device_command::resolve_device;
use crate::error::{CliError, Result};
use crate::node::Node;

/// What a person reads once a machine is asked.
pub(crate) const ASKED: &str = concat!(
    "It answers at its next round that meets this ask, if it allows it: ",
    "the ask holds 24 hours."
);

/// Ask the live machine of this account `typed` names (its id or the start
/// of it, as `itsanas locate` lists it) where it is now, and have a round
/// carry the ask at once. Returns the machine asked.
pub(crate) fn ask(node: &Node, typed: &str) -> Result<itsanas_crypto::DeviceId> {
    let me = node.store.device_id();
    let listed: Vec<_> = node
        .store
        .members()?
        .into_iter()
        .filter(|device| *device != me)
        .map(|device| (device, String::new()))
        .collect();
    let asked = resolve_device(typed.trim(), &listed)?;
    if !node.place_ask(&asked, itsanas_discover::now_unix())? {
        return Err(CliError::Usage(
            "only another live machine of this account can be asked where it is".to_owned(),
        ));
    }
    round_now(node);
    Ok(asked)
}

/// Whether this machine answers when another asks where it is. Only while
/// it says where it is at all.
pub(crate) fn answer(node: &mut Node, on: bool) -> Result<()> {
    if on && node.config.locate == Locate::Off {
        return Err(CliError::Usage(
            "this machine says nothing of where it is: choose approximate or exact first"
                .to_owned(),
        ));
    }
    node.choose_answer_locate(on)?;
    Ok(())
}

/// A daemon asked where it is: read the system past `SPACING` once and keep
/// the answer. `true` once it is written, for a round to carry it at once.
pub(crate) fn answer_asked(node: &Node) -> bool {
    let now = itsanas_discover::now_unix();
    if !super::SYSTEM_KNOWS || !node.place_asked(now) {
        return false;
    }
    super::system::ask_aside(true).is_some_and(|place| node.place_read(place, now).unwrap_or(false))
}

/// Ask a running daemon for a round now, as `itsanas sync-now` does; with
/// none running, the ask leaves at the next start.
fn round_now(node: &Node) {
    if let Ok(mut control) = crate::control::Control::read(&node.home) {
        control.sync_asked = Some(itsanas_discover::now_unix());
        let _ = control.write(&node.home);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine is asked by the start of its id, and the one asked hears it
    /// through an exchange; this machine and a stranger are not asked.
    /// Sabotage: ignore what `place_ask` answers.
    #[test]
    fn red_team_a_machine_is_asked_by_its_id_and_only_one_of_the_account() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (laptop, phrase) = Node::create(
            &dir.path().join("laptop"),
            crate::testing::PASSPHRASE,
            "camille",
        )
        .expect("create");
        let phone = Node::restore(
            &dir.path().join("phone"),
            crate::testing::PASSPHRASE,
            "camille",
            &phrase.0,
        )
        .expect("restore");
        let now = itsanas_discover::now_unix();
        laptop
            .admit_roster(&[phone.claim_bytes(now)])
            .expect("admit");
        phone
            .admit_roster(&[laptop.claim_bytes(now)])
            .expect("admit");
        let mine = laptop.store.device_id().to_string();
        assert!(ask(&laptop, &mine).is_err(), "this machine asked itself");
        let stranger = itsanas_crypto::DeviceId::from_bytes([7; 32]).to_string();
        assert!(ask(&laptop, &stranger).is_err(), "a stranger asked");
        assert_eq!(laptop.place_asks(now).expect("asks").len(), 0);
        let short = phone.store.device_id().short();
        assert_eq!(ask(&laptop, &short).expect("ask"), phone.store.device_id());
        phone
            .take_places(&laptop.place_rows().expect("rows"))
            .expect("take");
        let held = phone.place_asks(now).expect("asks");
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].asked, phone.store.device_id());
        assert_eq!(held[0].asker, laptop.store.device_id());
    }
}
