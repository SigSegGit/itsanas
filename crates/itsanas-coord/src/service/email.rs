//! The email messages: binding an address, its code, a recovery that needs a
//! mailed code once an address is verified, and a reminder of the name.
//!
//! What a stranger may ask ([`Request::AskRecovery`], [`Request::RemindUsername`])
//! is answered [`Response::Done`] whatever happens, and before any mail
//! leaves: the answer says nothing of the name or the address.

use std::net::IpAddr;
use std::sync::Mutex;
use std::time::Instant;

use itsanas_crypto::{DeviceId, UserId};

use super::CoordService;
use crate::directory::CodeCheck;
use crate::error::Result;
use crate::mail::{Mail, Purpose, fresh_code, plausible_address};
use crate::protocol::{EmailStatus, MAX_WIRE_EMAIL, MAX_WIRE_USERNAME, Request, Response};
use crate::service::limiter::EscrowLimiter;

/// What the member is told when this coordinator has no way to send mail.
pub const NO_MAIL: &str = "this coordinator sends no email; an address cannot be bound here";

const HELD: &str = "too many emails for now; try again in a few minutes, or tomorrow";

impl CoordService<'_> {
    /// Answer one of the email messages.
    pub(super) fn email(
        &self,
        request: &Request,
        (caller, from): (DeviceId, Option<IpAddr>),
        now_unix: u64,
        limiter: &Mutex<EscrowLimiter>,
        now: Instant,
    ) -> Result<Response> {
        match request {
            Request::BindEmail { address } => {
                let Some(owner) = self.member(caller, now_unix)? else {
                    return Ok(not_enrolled());
                };
                if let Some(address) = address {
                    self.bind((owner, from), address, now_unix)
                } else {
                    let before = self.directory.email_of(owner)?;
                    self.directory.unbind_email(owner)?;
                    self.say_replaced(owner, before, now_unix)?;
                    Ok(Response::Done)
                }
            }
            Request::ConfirmEmail { code } => {
                let Some(owner) = self.member(caller, now_unix)? else {
                    return Ok(not_enrolled());
                };
                let before = self.directory.email_of(owner)?;
                Ok(match self.directory.confirm_email(owner, code, now_unix)? {
                    CodeCheck::Accepted => {
                        self.say_replaced(owner, before, now_unix)?;
                        Response::Done
                    }
                    CodeCheck::Refused => Response::Refused(
                        "that is not the code, or it is over; `itsanas email set` sends another"
                            .to_owned(),
                    ),
                })
            }
            Request::Email => {
                let Some(owner) = self.member(caller, now_unix)? else {
                    return Ok(not_enrolled());
                };
                Ok(Response::Email(self.directory.email_of(owner)?.map(
                    |(address, verified)| EmailStatus { address, verified },
                )))
            }
            Request::AskRecovery { username } => {
                if username.len() <= MAX_WIRE_USERNAME {
                    self.mail_recovery_code(username, now_unix, from)?;
                }
                Ok(Response::Done)
            }
            Request::RecoverEscrow { username, code } => {
                self.recover((username, from), code, now_unix, limiter, now)
            }
            Request::RemindUsername { address } => {
                if address.len() <= MAX_WIRE_EMAIL {
                    self.remind(address, now_unix, from)?;
                }
                Ok(Response::Done)
            }
            _ => Ok(Response::Refused("not an email request".to_owned())),
        }
    }

    /// The account of an enrolled device.
    fn member(&self, caller: DeviceId, now_unix: u64) -> Result<Option<UserId>> {
        Ok(self
            .live_claim(caller, now_unix)?
            .map(|claim| claim.claim.owner))
    }

    fn bind(
        &self,
        (owner, from): (UserId, Option<IpAddr>),
        address: &str,
        now_unix: u64,
    ) -> Result<Response> {
        let Some(outbox) = self.outbox else {
            return Ok(Response::Refused(NO_MAIL.to_owned()));
        };
        if self.is_between_operators() {
            return Ok(Response::Refused(super::NOT_BETWEEN_OPERATORS.to_owned()));
        }
        if !plausible_address(address) {
            return Ok(Response::Refused(format!(
                "{address:?} is not an email address"
            )));
        }
        let code = fresh_code()?;
        let mail = Mail {
            to: address.to_owned(),
            subject: "ITSaNAS: your code".to_owned(),
            text: format!(
                "Your code is {code}. Type it where ITSaNAS asks for it; it works for 15 minutes.\n\nOnce this address is verified, recovering the account from its passphrase also needs a code sent here. The 24 words never need one.\n\nIf you did not ask for it, ignore this message: nothing is bound without the code."
            ),
        };
        // Said to whoever reads that mail and to nobody else: a refusal here told
        // any member which addresses of a list have an account.
        let taken = self
            .directory
            .owner_of_email(&address.to_lowercase())?
            .is_some_and(|other| other != owner);
        if taken {
            let mail = Mail {
                to: address.to_owned(),
                subject: "ITSaNAS: this address is in use".to_owned(),
                text: "Another ITSaNAS account asked to use this address, which is already an account's: each address names one. Nothing changed. If it was you, let the address go in the first account, or give another.".to_owned(),
            };
            return Ok(
                match outbox.send(Purpose::Verify, owner, mail, now_unix, from) {
                    Ok(()) => Response::Done,
                    Err(_) => Response::Refused(HELD.to_owned()),
                },
            );
        }
        // Mailed first, bound after: a code held by the budget must not
        // replace the one already in the member's inbox.
        let sent = outbox.send(Purpose::Verify, owner, mail, now_unix, from);
        if sent.is_err() {
            return Ok(Response::Refused(HELD.to_owned()));
        }
        match self.directory.bind_email(owner, address, &code, now_unix) {
            Ok(()) => Ok(Response::Done),
            Err(crate::error::CoordError::Rejected(why)) => Ok(Response::Refused(why.to_owned())),
            Err(error) => Err(error),
        }
    }

    /// Tell the address `owner` had verified `before` that another took its
    /// place, or that it was let go, which is the first half of it: whoever holds a machine of the account can change it.
    fn say_replaced(
        &self,
        owner: UserId,
        before: Option<(String, bool)>,
        now_unix: u64,
    ) -> Result<()> {
        let (Some(outbox), Some((address, true))) = (self.outbox, before) else {
            return Ok(());
        };
        let now_bound = self.directory.email_of(owner)?;
        let is_gone = now_bound.is_none();
        if now_bound.is_some_and(|(now, _)| now.to_lowercase() == address.to_lowercase()) {
            return Ok(());
        }
        let (subject, text) = if is_gone {
            (
                "ITSaNAS: your address was removed",
                "This address has just been removed from your ITSaNAS account: recovering it from its passphrase needs no code any more. If it was not you, somebody holds one of your machines: withdraw it in Settings, on another one, then give this address again.",
            )
        } else {
            (
                "ITSaNAS: your address was replaced",
                "Another address has just been verified in place of this one for your ITSaNAS account: codes to recover it go there now. If it was not you, somebody holds one of your machines: withdraw it in Settings, on another one, then give this address again.",
            )
        };
        let mail = Mail {
            to: address,
            subject: subject.to_owned(),
            text: text.to_owned(),
        };
        // The address is changed already: a full queue keeps nothing back.
        let _ = outbox.send(Purpose::Changed, owner, mail, now_unix, None);
        Ok(())
    }

    fn mail_recovery_code(
        &self,
        username: &str,
        now_unix: u64,
        from: Option<IpAddr>,
    ) -> Result<()> {
        let Some(outbox) = self.outbox else {
            return Ok(());
        };
        let Some(account) = self.directory.account(username)? else {
            return Ok(());
        };
        let owner = account.user.id;
        let Some((address, true)) = self.directory.email_of(owner)? else {
            return Ok(());
        };
        let code = fresh_code()?;
        let mail = Mail {
            to: address,
            subject: "ITSaNAS: recovering your account".to_owned(),
            text: format!(
                "Somebody is recovering the account {username} from its passphrase. If it is you, the code is {code}; it works for 15 minutes.\n\nIf it is not you, ignore this message: without this code and the passphrase nothing opens."
            ),
        };
        // Lodged only when it was queued: a code that was never mailed must
        // not replace one that was.
        if outbox
            .send(Purpose::Recover, owner, mail, now_unix, from)
            .is_ok()
        {
            self.directory.set_recovery_code(owner, &code, now_unix)?;
        } else {
            // Whoever knows the name spends the day's mails: its owner, every
            // machine lost, has the last code in the inbox, and it works.
            self.directory.renew_recovery_code(owner, now_unix)?;
        }
        Ok(())
    }

    fn recover(
        &self,
        (username, from): (&str, Option<IpAddr>),
        code: &str,
        now_unix: u64,
        limiter: &Mutex<EscrowLimiter>,
        now: Instant,
    ) -> Result<Response> {
        if username.len() > MAX_WIRE_USERNAME {
            return Ok(Response::Refused("username too long".to_owned()));
        }
        if !self.escrow_allowed(limiter, (username, from), now, now_unix)? {
            return Ok(Response::Refused(
                "too many recovery attempts for this account; try again later".to_owned(),
            ));
        }
        Ok(Response::Escrow(self.escrow_given(
            username,
            Some(code),
            now_unix,
        )?))
    }

    /// The container a recovery of `username` is handed: the real one, or the
    /// decoy when the account's verified address asks for a code and `code`
    /// is not the one waiting ([`Request::GetEscrow`] gives none).
    pub(super) fn escrow_given(
        &self,
        username: &str,
        code: Option<&str>,
        now_unix: u64,
    ) -> Result<Vec<u8>> {
        let gated = match self.directory.account(username)? {
            Some(account) => match self.directory.email_of(account.user.id)? {
                Some((_, true)) => Some(account.user.id),
                _ => None,
            },
            None => None,
        };
        if let Some(owner) = gated {
            let opened = match code {
                Some(code) if !code.trim().is_empty() => {
                    self.directory.take_recovery_code(owner, code, now_unix)? == CodeCheck::Accepted
                }
                _ => false,
            };
            if !opened {
                return self.directory.decoy_answer(username);
            }
        }
        self.directory.recovery_answer(username)
    }

    fn remind(&self, address: &str, now_unix: u64, from: Option<IpAddr>) -> Result<()> {
        let Some(outbox) = self.outbox else {
            return Ok(());
        };
        let Some(owner) = self.directory.owner_of_email(&address.to_lowercase())? else {
            return Ok(());
        };
        let Some(account) = self.directory.account_of(owner)? else {
            return Ok(());
        };
        let mail = Mail {
            to: address.to_owned(),
            subject: "ITSaNAS: your account name".to_owned(),
            text: format!(
                "The ITSaNAS account bound to this address is named {}.\n\nIf you did not ask, ignore this message.",
                account.username
            ),
        };
        let _ = outbox.send(Purpose::Remind, owner, mail, now_unix, from);
        Ok(())
    }
}

fn not_enrolled() -> Response {
    Response::Refused(
        "only an enrolled device of an account may bind its address; run `itsanas register` on this machine first".to_owned(),
    )
}
