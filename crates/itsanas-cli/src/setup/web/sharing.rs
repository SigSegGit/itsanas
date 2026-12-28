//! Folders shared with other accounts (`/api/shared`): given, offered,
//! accepted and stopped. See [`crate::sharing`].

use super::{Context, Request, Response, asked, json::parse_form};
use crate::desk::Ask;

pub(super) fn shared_view(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("shared", &[]))
}

/// `POST /api/shared`: `action` is `give` (`folder`, `name`, `rights`: `edit`
/// or `read`), `album` (`album`, `name`, `can_add`), `files` (`paths`, one a
/// line, and `name`), `from` (`name`), or `accept`, `refuse`, `stop` or `delete`
/// (`id`, and `count`, the number of deletes the page showed).
pub(super) fn shared_save(ctx: &Context, request: &Request) -> Response {
    match parse_form(&request.body) {
        Ok(form) => asked(ctx, &Ask::of_form("shared.save", form)),
        Err(why) => Response::refuse(400, &why),
    }
}
