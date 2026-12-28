//! The account's email address (`/api/email`): read, bound, confirmed by the
//! code mailed there, and removed. Once verified, a recovery from the
//! passphrase asks for a mailed code too: so whoever binds or removes one
//! proves who they are first, in the system's own window.

use std::sync::Arc;

use super::{
    Context, Request, Response, after_proof, asked,
    json::{field, parse_form},
};
use crate::desk::Ask;

/// `GET` looks; `POST` takes `action`, `set`, `confirm` or `remove`, and what
/// was `typed`: the address, or the code.
pub(super) fn api(ctx: &Arc<Context>, request: &Request) -> Response {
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
