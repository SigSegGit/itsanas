//! What the running version brought (`/api/news`): shown once after an
//! update, then on request; and the account's machines in one look
//! (`/api/machines`). See [`crate::news`] and [`crate::machines`].

use itsanas_release::Version;

use super::{Context, asked, http::Response, ok_json};
use crate::desk::Ask;

pub(super) fn news_view(ctx: &Context) -> Response {
    ok_json(crate::news::to_json(&ctx.home, Version::running()).to_string())
}

/// The person has read it: not shown by itself again on this machine.
pub(super) fn news_seen(ctx: &Context) -> Response {
    crate::news::note(&ctx.home, Version::running(), false);
    news_view(ctx)
}

pub(super) fn machines_view(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("machines", &[]))
}
