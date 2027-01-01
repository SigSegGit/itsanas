//! What the running version brought (`/api/news`): shown once after an
//! update, then on request; and the account's machines in one look
//! (`/api/machines`). See [`crate::news`] and [`crate::machines`].

use itsanas_release::Version;

use super::{
    Context, asked,
    http::{Request, Response},
    json, ok_json,
};
use crate::desk::Ask;

pub(super) fn news_view(ctx: &Context) -> Response {
    ok_json(crate::news::to_json(&ctx.home, Version::running()).to_string())
}

/// The person has read it: not shown by itself again on this machine.
pub(super) fn news_seen(ctx: &Context) -> Response {
    crate::news::note(&ctx.home, Version::running(), false);
    news_view(ctx)
}

/// Change another machine of the account, or let the others change this one.
pub(super) fn tend(ctx: &Context, request: &Request) -> Response {
    match json::parse_form(&request.body) {
        Ok(form) => asked(ctx, &Ask::of_form("tend.save", form)),
        Err(why) => Response::refuse(400, &why),
    }
}

pub(super) fn machines_view(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("machines", &[]))
}
