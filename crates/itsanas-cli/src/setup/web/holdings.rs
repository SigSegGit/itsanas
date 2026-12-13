//! Which machine holds what, for whom (`/api/holdings`): read from what this
//! node keeps, so opening the section dials nobody. See [`crate::holdings`].

use super::{Context, asked, http::Response};
use crate::desk::Ask;

pub(super) fn holdings_view(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("holdings", &[]))
}
