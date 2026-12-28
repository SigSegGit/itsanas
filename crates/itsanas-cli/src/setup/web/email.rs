//! The account's email address (`/api/email`): read, bound, confirmed by the
//! code mailed there, and removed. Once verified, a recovery from the
//! passphrase asks for a mailed code too: so whoever binds or removes one
//! proves who they are first, in the system's own window.

use std::sync::Arc;

use super::{
    Context, Mode, Request, Response, after_proof, asked,
    json::{field, object, parse_form, quote},
    ok_json,
};
use crate::desk::Ask;

/// `GET` looks; `POST` takes `action`, `set`, `confirm` or `remove`, and what
/// was `typed`: the address, or the code.
///
/// `/api/recovery-code` is the setup page's, the rest is Settings'.
pub(super) fn api(ctx: &Arc<Context>, request: &Request) -> Response {
    let mailing = request.path == "/api/recovery-code" && request.method == "POST";
    match ctx.mode {
        Mode::Setup if mailing => return mail_code(ctx, request),
        Mode::Settings if request.path == "/api/email" => {}
        _ => return Response::refuse(404, "no such action"),
    }
    if request.method == "GET" {
        return asked(ctx, &Ask::new("email", &[]));
    }
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let typed = field(&form, "typed").unwrap_or_default().to_owned();
    let what = match field(&form, "action") {
        Some("confirm") => return asked(ctx, &Ask::new("email.confirm", &[("typed", &typed)])),
        Some("set") if !typed.contains('@') => {
            return Response::refuse(400, "that is no email address");
        }
        Some("set") => "email.set",
        Some("remove") => "email.remove",
        _ => return Response::refuse(400, "the action is set, confirm or remove"),
    };
    after_proof(
        ctx,
        Ask::new(what, &[("typed", &typed)]),
        (
            "email",
            "who you are, to change the email address",
            "to change the email address of the account",
        ),
    )
}

/// `POST /api/recovery-code`, before there is an account here: have the
/// coordinator mail the code that restoring `username` from its passphrase
/// needs. Answered the same whether or not a mail went.
fn mail_code(ctx: &Context, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let named = field(&form, "coordinator").map(|address| {
        let pin = super::super::pinned_for(address);
        (address.to_owned(), pin.map(str::to_owned))
    });
    let (Some(username), Some((address, device))) = (
        field(&form, "username"),
        ctx.backends.fixed_coordinator.clone().or(named),
    ) else {
        return Response::refuse(400, "Choose a username.");
    };
    match crate::email::mail_recovery_code(&address, device.as_deref(), username) {
        Ok(said) => ok_json(object(&[("said", quote(said))])),
        Err(error) => Response::refuse(502, &error.to_string()),
    }
}
