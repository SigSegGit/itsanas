//! The account's exact duplicates (`/api/duplicates`): read from the
//! account's log, so opening the section dials nobody and removes nothing.
//! See [`crate::duplicates`].

use super::{Context, http::Response, node_call};
use crate::duplicates;

pub(super) fn duplicates_view(ctx: &Context) -> Response {
    node_call(ctx, |node| {
        Ok(duplicates::to_json(&duplicates::duplicates(node)?).to_string())
    })
}
