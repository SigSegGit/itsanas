//! `itsanas email`: the address bound to the account, and the code a
//! recovery from the passphrase asks once that address is verified.

use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::path::Path;

use itsanas_node::coordinator;

use clap::Subcommand;

use crate::{CliError, Result, open};

/// What `itsanas email` does; with none, it shows the address bound.
#[derive(Debug, Subcommand)]
pub(crate) enum EmailAction {
    /// Bind ADDRESS to the account: the coordinator mails a code, and once
    /// it comes back a recovery from the passphrase also needs a mailed code.
    Set { address: String },
    /// Give back the code `set` had mailed.
    Confirm { code: String },
    /// Let the address go: a recovery from the passphrase needs no code.
    Remove,
    /// Have the coordinator mail the account name bound to ADDRESS, for a
    /// machine with no account yet.
    Remind {
        address: String,
        /// The coordinator, host:port.
        #[arg(long)]
        coordinator: String,
        /// The device that coordinator must prove itself to be.
        #[arg(long)]
        device: Option<String>,
    },
    /// Have the coordinator mail the code that restoring USERNAME needs, if
    /// its account has an address: for a machine with no terminal to ask in.
    Code {
        username: String,
        /// The coordinator, host:port, when it is not the usual one.
        #[arg(long)]
        coordinator: Option<String>,
        /// The device that coordinator must prove itself to be.
        #[arg(long, requires = "coordinator")]
        device: Option<String>,
    },
}

/// Where a recovery reads the mailed code when there is no terminal.
pub const EMAIL_CODE_ENV: &str = "ITSANAS_EMAIL_CODE";

pub(crate) fn email_command(home: &Path, action: Option<EmailAction>) -> Result<()> {
    match action {
        None => show(home),
        Some(EmailAction::Set { address }) => set(home, &address),
        Some(EmailAction::Confirm { code }) => {
            let node = open(home)?;
            coordinator::confirm_email(&node, &code)?;
            println!("Address verified.");
            println!("Recovering this account from its passphrase now also needs a code mailed");
            println!("there. The 24 words never do.");
            Ok(())
        }
        Some(EmailAction::Remove) => {
            let node = open(home)?;
            coordinator::bind_email(&node, None)?;
            println!("No address any more: a recovery from the passphrase needs no mailed code.");
            Ok(())
        }
        Some(EmailAction::Remind {
            address,
            coordinator: at,
            device,
        }) => {
            let expect = device
                .as_deref()
                .map(coordinator::parse_device)
                .transpose()?;
            coordinator::remind_username(&at, expect, &address)?;
            println!("If an account's verified address is {address}, its name was mailed there.");
            Ok(())
        }
        Some(EmailAction::Code {
            username,
            coordinator: at,
            device,
        }) => {
            let at = at.unwrap_or_else(|| coordinator::DEFAULT_COORDINATOR.to_owned());
            let device = device.or_else(|| coordinator::pinned_for(&at).map(str::to_owned));
            println!("{}", mail_recovery_code(&at, device.as_deref(), &username)?);
            Ok(())
        }
    }
}

/// The address for the page: `address` or null, whether it is `verified`, and
/// what was `said`.
fn to_json(node: &itsanas_node::Node, said: &str) -> crate::failure::Answer {
    let status = coordinator::email_status(node)?;
    let verified = status.as_ref().is_some_and(|status| status.verified);
    let address = status.map(|status| status.address);
    Ok(serde_json::json!({ "address": address, "verified": verified, "said": said }).to_string())
}

/// What Settings asks: `email` alone looks, `email.set` binds `typed`,
/// `email.confirm` gives back the code `typed`, `email.remove` unbinds. The
/// sentence alone when `saying`.
pub(crate) fn answer(
    node: &itsanas_node::Node,
    what: &str,
    typed: &str,
    saying: bool,
) -> crate::failure::Answer {
    let typed = typed.trim();
    let said = match what {
        "email.set" => {
            coordinator::bind_email(node, Some(typed))?;
            "A code was mailed there. Type it below within 15 minutes."
        }
        "email.confirm" => {
            coordinator::confirm_email(node, typed)?;
            "Address verified."
        }
        "email.remove" => {
            coordinator::bind_email(node, None)?;
            "No address any more: a recovery from the passphrase needs no mailed code."
        }
        _ => "",
    };
    if saying {
        return Ok(said.to_owned());
    }
    to_json(node, said)
}

fn show(home: &Path) -> Result<()> {
    let node = open(home)?;
    match coordinator::email_status(&node)? {
        None => println!("No address. `itsanas email set <address>` binds one."),
        Some(status) if status.verified => println!("{} (verified)", status.address),
        Some(status) => {
            println!("{} (waiting for its code)", status.address);
            println!("`itsanas email confirm <code>` with the code mailed there.");
        }
    }
    Ok(())
}

fn set(home: &Path, address: &str) -> Result<()> {
    let node = open(home)?;
    println!("Once {address} is verified, recovering this account from its passphrase");
    println!("will also need a code mailed there: lose that mailbox and only the 24 words,");
    println!("which never need one, or another machine of the account, which can remove");
    println!("the address, get you back in. An address verified before stays until then.");
    coordinator::bind_email(&node, Some(address))?;
    println!();
    println!("A code was mailed to {address}.");
    if !std::io::stdin().is_terminal() {
        println!("`itsanas email confirm <code>` with it, within 15 minutes.");
        return Ok(());
    }
    let code = read_code("The code (Enter to type it later with `itsanas email confirm`): ")?;
    if code.is_empty() {
        return Ok(());
    }
    coordinator::confirm_email(&node, &code)?;
    println!("Address verified.");
    Ok(())
}

/// Ask the coordinator at `address`, pinned to `device`, to mail the code that
/// restoring `username` needs, and say so: the same words for everybody.
pub(crate) fn mail_recovery_code(
    address: &str,
    device: Option<&str>,
    username: &str,
) -> Result<&'static str> {
    let expect = device.map(coordinator::parse_device).transpose()?;
    coordinator::ask_recovery_code(address, expect, username)?;
    Ok("If this account has an email address, a code was just mailed to it.")
}

/// The mailed code a recovery from `address` needs for `username`: the
/// coordinator is asked to mail it (it says nothing of whether it did), then
/// it is read from the terminal, or from [`EMAIL_CODE_ENV`] without one.
/// Empty for an account with no address.
pub(crate) fn recovery_code(address: &str, device: Option<&str>, username: &str) -> Result<String> {
    if let Ok(code) = std::env::var(EMAIL_CODE_ENV) {
        return Ok(code.trim().to_owned());
    }
    if !std::io::stdin().is_terminal() {
        return Ok(String::new());
    }
    println!("{}", mail_recovery_code(address, device, username)?);
    read_code("The code (Enter if the account has no address): ")
}

fn read_code(prompt: &str) -> Result<String> {
    print!("{prompt}");
    std::io::stdout()
        .flush()
        .map_err(|error| CliError::Usage(error.to_string()))?;
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|error| CliError::Usage(error.to_string()))?;
    Ok(line.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::EmailAction;
    use crate::cli::Command;

    fn parsed(args: &[&str]) -> Option<EmailAction> {
        match crate::Cli::try_parse_from(args).expect("parses").command {
            Command::Email { action } => action,
            _ => panic!("{args:?} is not `email`"),
        }
    }

    #[test]
    fn every_email_command_reaches_its_action() {
        assert!(
            parsed(&["itsanas", "email"]).is_none(),
            "bare `email` shows the address"
        );
        assert!(matches!(
            parsed(&["itsanas", "email", "set", "a@b.example"]),
            Some(EmailAction::Set { address }) if address == "a@b.example"
        ));
        assert!(matches!(
            parsed(&["itsanas", "email", "confirm", "01234567"]),
            Some(EmailAction::Confirm { code }) if code == "01234567"
        ));
        assert!(matches!(
            parsed(&["itsanas", "email", "code", "camille"]),
            Some(EmailAction::Code { username, coordinator: None, device: None })
                if username == "camille"
        ));
        assert!(matches!(
            parsed(&["itsanas", "email", "remove"]),
            Some(EmailAction::Remove)
        ));
        assert!(matches!(
            parsed(&["itsanas", "email", "remind", "a@b.example", "--coordinator", "c.example:9898"]),
            Some(EmailAction::Remind { address, coordinator, device: None })
                if address == "a@b.example" && coordinator == "c.example:9898"
        ));
        assert!(
            crate::Cli::try_parse_from(["itsanas", "email", "remind", "a@b.example"]).is_err(),
            "a reminder names the coordinator: a machine with no account has none configured"
        );
    }
}

#[cfg(test)]
mod page {
    use serde_json::Value;

    use crate::desk::Ask;
    use crate::testing::{member, with_mail};

    /// The page binds an address with the code mailed there, and says what is
    /// so; a wrong code verifies nothing. Sabotage: say it verified as soon as
    /// it is bound.
    #[test]
    fn an_address_is_bound_by_the_page_once_its_code_comes_back() {
        with_mail(|coordinator, mails| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (node, _) = member(&dir.path().join("a"), coordinator, "alice", None, None);
            let ask = |what: &str, typed: &str| {
                let mut config = node.config.clone();
                let answer =
                    Ask::new(what, &[("typed", typed)]).answer_for_tests(&node, &mut config);
                answer.map(|text| serde_json::from_str::<Value>(&text).expect("json"))
            };
            assert_eq!(ask("email", "").expect("look")["address"], Value::Null);
            let bound = ask("email.set", " me@mail.example ").expect("bind");
            assert_eq!(
                (&bound["address"], &bound["verified"]),
                (&"me@mail.example".into(), &false.into())
            );
            assert!(ask("email.confirm", "00000000").is_err());
            let mail = mails.try_recv().expect("a mail").text;
            let at = mail.find("code is ").expect("a code") + "code is ".len();
            let done = ask("email.confirm", &mail[at..at + 8]).expect("confirm");
            assert_eq!(done["verified"], true, "{done}");
            assert_eq!(
                ask("email.remove", "").expect("remove")["address"],
                Value::Null
            );
        });
    }
}
