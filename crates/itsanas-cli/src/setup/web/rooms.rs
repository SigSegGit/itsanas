//! Room given to other accounts and taken from them (`/api/rooms`): both
//! sides read from what this node keeps; a change asks the coordinator who
//! has the name typed. See [`crate::rooms`].

use super::{Context, Request, Response, asked, json::parse_form};
use crate::desk::Ask;

pub(super) fn rooms_view(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("rooms", &[]))
}

/// `POST /api/rooms`: `action` is `give` (`name`, `gb`, `days`), `from` or
/// `leave` (`name`).
pub(super) fn rooms_save(ctx: &Context, request: &Request) -> Response {
    match parse_form(&request.body) {
        Ok(form) => asked(ctx, &Ask::of_form("rooms.save", form)),
        Err(why) => Response::refuse(400, &why),
    }
}
