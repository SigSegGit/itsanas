//! Which machine holds what, for whom (`/api/holdings`): read from what this
//! node keeps, so opening the section dials nobody. See [`crate::holdings`].

use super::{Context, http::Response, node_call};
use crate::holdings;

pub(super) fn holdings_view(ctx: &Context) -> Response {
    node_call(ctx, |node| {
        Ok(holdings::holdings(node, itsanas_discover::now_unix())?
            .to_json()
            .to_string())
    })
}
