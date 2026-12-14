//! The account's exact duplicates (`/api/duplicates`): read from the
//! account's log, so opening the section dials nobody and removes nothing.
//! See [`crate::duplicates`].

use super::{Context, asked, http::Response};
use crate::desk::Ask;

pub(super) fn duplicates_view(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("duplicates", &[]))
}
