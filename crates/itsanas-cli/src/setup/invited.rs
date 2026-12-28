//! Setup by an invitation: it names the coordinator, so nothing of it is
//! asked, and the room is taken once the account is registered. Kept in the
//! home until then: a setup that stopped goes on with it.

use std::io::Write as _;
use std::path::PathBuf;

use itsanas_node::config::Config;
use itsanas_node::invited::Invitation;

use super::{Answers, CliError, Result, Setup};
use crate::inviting::{self, Reader};
use crate::node::Node;

/// The invitation of a setup under way.
const KEPT: &str = "invitation.txt";

fn refused(why: impl std::fmt::Display) -> CliError {
    CliError::Usage(why.to_string())
}

/// The text given, or the one a setup that stopped left, when it still counts.
pub(super) fn text(home: &std::path::Path, answers: &Answers) -> Option<String> {
    answers.invitation.clone().or_else(|| {
        let kept = std::fs::read_to_string(home.join(KEPT)).ok()?;
        let now = itsanas_discover::now_unix();
        Invitation::read(&kept)
            .is_ok_and(|read| read.until > now)
            .then_some(kept)
    })
}

/// Whether `answers` say where to join otherwise than `kept`, the message a
/// setup that stopped left: a code of their own, or a coordinator that is
/// neither its own nor the one every page proposes.
fn choose_otherwise(answers: &Answers, kept: &Invitation) -> bool {
    let usual = itsanas_node::coordinator::DEFAULT_COORDINATOR;
    let elsewhere = |at: &String| *at != kept.coordinator && at != usual;
    answers.invite.is_some() || answers.coordinator.as_ref().is_some_and(elsewhere)
}

/// `answers`, joining where the invitation says. An account that is on that
/// network already keeps its coordinator as it has it.
pub(super) fn follow(home: &std::path::Path, mut answers: Answers) -> Answers {
    let text = text(home, &answers);
    if let Some(read) = text.as_deref().and_then(|text| Invitation::read(text).ok()) {
        let config = Config::load(&Node::config_path(home)).unwrap_or_default();
        let read = itsanas_node::invited::placed(Some(&config), read);
        if answers.invitation.is_none() && choose_otherwise(&answers, &read) {
            return answers;
        }
        if config.coordinator.is_some() && itsanas_node::invited::same_coordinator(&config, &read) {
            answers.coordinator = config.coordinator;
            answers.coordinator_device = config.coordinator_device;
        } else {
            answers.coordinator = Some(read.coordinator.clone());
            answers.coordinator_device = Some(read.device.to_hex());
        }
        answers.invite = read.code.as_ref().map(crate::coordinator::encode_secret);
    }
    answers.invitation = text;
    answers
}

impl Setup<'_> {
    fn kept_invitation(&self) -> PathBuf {
        self.home.join(KEPT)
    }

    /// Refuse an invitation this machine cannot use, asking nobody.
    pub(super) fn invitation_fits(&self) -> Result<()> {
        let Some(text) = &self.answers.invitation else {
            return Ok(());
        };
        let read = Invitation::read(text).map_err(refused)?;
        let config = Config::load(&Node::config_path(&self.home)).unwrap_or_default();
        if config.coordinator.is_some() && !itsanas_node::invited::same_coordinator(&config, &read)
        {
            return Err(refused(concat!(
                "this invitation is for another network than the one this account is on. ",
                "Nothing was changed."
            )));
        }
        Ok(())
    }

    /// The invitation, its inviter known to the network it names.
    pub(super) fn checked_invitation(&self) -> Result<Option<Invitation>> {
        let Some(text) = &self.answers.invitation else {
            return Ok(None);
        };
        let config = Config::load(&Node::config_path(&self.home)).ok();
        let reader = Reader {
            config: config.as_ref(),
            ..Reader::default()
        };
        inviting::checked(text, reader, itsanas_discover::now_unix())
            .map(Some)
            .map_err(|failure| CliError::Usage(failure.message()))
    }

    /// Whether `username` is somebody's already where the invitation leads,
    /// asked of the machine it names.
    pub(super) fn taken_there(invitation: &Invitation, username: &str) -> Result<bool> {
        itsanas_node::coordinator::name_owner_at(
            &invitation.coordinator,
            Some(invitation.device),
            username,
        )
        .map(|owner| owner.is_some())
    }

    /// Leave the invitation in the home just made.
    pub(super) fn leave_invitation(&self) -> Result<()> {
        let Some(text) = &self.answers.invitation else {
            return Ok(());
        };
        let path = self.kept_invitation();
        crate::jobs::private_file(&path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(|source| CliError::Io { path, source })
    }

    /// Follow the message no more: joined without it, or its code is spent.
    /// Kept, it would send every later setup where nobody lets it in.
    pub(super) fn drop_invitation(&self) {
        let _ = std::fs::remove_file(self.kept_invitation());
    }

    /// Take the room of the invitation, for an account just registered.
    pub(super) fn take_invitation(&self, node: &Node) -> Result<String> {
        let Some(read) = self
            .answers
            .invitation
            .as_deref()
            .and_then(|text| Invitation::read(text).ok())
        else {
            self.drop_invitation();
            return Ok(String::new());
        };
        inviting::keep(node, &read).map_err(|failure| CliError::Usage(failure.message()))?;
        self.drop_invitation();
        Ok(if read.room.is_some() {
            format!("; {} gives this account room", read.name)
        } else {
            String::new()
        })
    }
}
