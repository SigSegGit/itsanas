//! The account's exact duplicates (`/api/duplicates`): read from the
//! account's log, so opening the section dials nobody and removes nothing; a
//! button puts the copies in the account's trash. See [`crate::duplicates`].
//! And the account as it was at a time (`/api/rewind`).

use super::{Context, Request, Response, asked, json::field, json::parse_form};
use crate::desk::Ask;

pub(super) fn duplicates_view(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("duplicates", &[]))
}

/// `POST /api/duplicates`: the copies of one file (`keep`) or of every photo,
/// film and recording into the account's trash; `stamp` names the list shown.
pub(super) fn duplicates_remove(ctx: &Context, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    if field(&form, "stamp").is_none_or(str::is_empty) {
        return Response::refuse(400, "which list was shown (`stamp`) is missing");
    }
    asked(ctx, &Ask::of_form("duplicates.remove", form))
}

/// `/api/proof`: the last files read back from the other machines; posted, a
/// few more now.
pub(super) fn proof(ctx: &Context, go: bool) -> Response {
    asked(ctx, &Ask::new(if go { "proof.go" } else { "proof" }, &[]))
}

/// `POST /api/activity`: which machine changed what in `folder`, these last
/// `days` days.
pub(super) fn activity(ctx: &Context, request: &Request) -> Response {
    match parse_form(&request.body) {
        Ok(form) => asked(ctx, &Ask::of_form("activity", form)),
        Err(why) => Response::refuse(400, &why),
    }
}

/// `POST /api/sizes`: what takes the space in `folder`, `path` sent away first
/// when there is one.
pub(super) fn sizes(ctx: &Context, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let what = match field(&form, "path") {
        Some(_) => "sizes.remove",
        None => "sizes",
    };
    asked(ctx, &Ask::of_form(what, form))
}

/// `/api/always`: what is always on this machine; posted, `path` one of them
/// or, `off`, no longer.
pub(super) fn always(ctx: &Context, request: &Request) -> Response {
    if request.method == "GET" {
        return asked(ctx, &Ask::new("always", &[]));
    }
    match parse_form(&request.body) {
        Ok(form) if field(&form, "path").is_some_and(|path| !path.trim().is_empty()) => {
            asked(ctx, &Ask::of_form("always.set", form))
        }
        Ok(_) => Response::refuse(400, "name a file or a folder of the account"),
        Err(why) => Response::refuse(400, &why),
    }
}

/// `POST /api/rewind`: what changed in `folder` since `at`; with `go`, the next
/// stretch of putting it back, `added` for the files added since too.
pub(super) fn rewind(ctx: &Context, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let what = if field(&form, "go") == Some("true") {
        "rewind.go"
    } else {
        "rewind"
    };
    asked(ctx, &Ask::of_form(what, form))
}
