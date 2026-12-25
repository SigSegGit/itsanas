//! The page's Trash section (HANDOVER §8 13): the list, restore and delete for
//! good, and the rules a delete follows, here or for the whole account.
//!
//! What keeps less than what applies now (a delete for good, a rule that keeps
//! less, a question turned off) runs as a job: the person proves who they are
//! in the system's own window first ([`crate::setup::keys::prove_identity`]),
//! one proof for the whole selection, and the page follows it through
//! `/api/state`. Everything else is done at once.

use std::sync::Arc;

use super::{Context, Request, Response, asked, asked_after_proof, json::field, json::parse_form};
use crate::{deleting, desk::Ask};

/// The routes of this section.
pub(super) fn api(ctx: &Arc<Context>, request: &Request) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/trash") => trash_list(ctx),
        ("POST", "/api/trash") => trash_change(ctx, request),
        ("GET", "/api/deletion") => rules(ctx),
        ("POST", "/api/deletion") => rules_change(ctx, request),
        ("GET", "/api/traces") => traces(ctx),
        ("POST", "/api/traces") => traces_change(ctx, request),
        _ => Response::refuse(404, "no such action"),
    }
}

/// `GET /api/trash`.
fn trash_list(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("trash", &[]))
}

/// `POST /api/trash`: `restore` a path, `delete` paths (one a line) or `empty`.
fn trash_change(ctx: &Arc<Context>, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let paths = field(&form, "paths").unwrap_or_default().trim().to_owned();
    let empty = match field(&form, "action") {
        Some("restore") => return asked(ctx, &Ask::new("trash.restore", &[("paths", &paths)])),
        Some("delete") if paths.is_empty() => {
            return Response::refuse(400, "no file was named");
        }
        Some("delete") => "false",
        Some("empty") => "true",
        _ => return Response::refuse(400, "the action is restore, delete or empty"),
    };
    let purge = Ask::new("trash.purge", &[("paths", &paths), ("empty", empty)]);
    asked_after_proof(
        ctx,
        &Ask::new("trash.asks", &[]),
        purge,
        (
            "purge",
            "who you are, to delete for good",
            "to delete files for good",
        ),
    )
}

/// `GET /api/traces`: how long the account keeps the traces of deleted files.
fn traces(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("traces", &[]))
}

/// `POST /api/traces`: `keep`, a number of days or `never`, for the whole
/// account. Keeping less than now asks who is there first, as the trash's own
/// rules do.
fn traces_change(ctx: &Arc<Context>, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    match field(&form, "keep").map(deleting::traces_from) {
        Some(Ok(_)) => {}
        Some(Err(failure)) => return Response::refuse(400, &failure.message()),
        None => return Response::refuse(400, "`keep` is missing"),
    }
    asked_after_proof(
        ctx,
        &Ask::of_form("traces.asks", form.clone()),
        Ask::of_form("traces.set", form),
        (
            "traces",
            "who you are, to keep the traces of deletes for less time",
            "to keep the traces of deletes for less time",
        ),
    )
}

/// `GET /api/deletion`: the rules of this machine, of the account and of every
/// machine.
fn rules(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("rules", &[]))
}

/// `POST /api/deletion`: `scope` here, all or follow, and every rule.
fn rules_change(ctx: &Arc<Context>, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let set = Ask::of_form("rules.set", form.clone());
    if let Err(failure) = set.rules() {
        return Response::refuse(400, &failure.message());
    }
    asked_after_proof(
        ctx,
        &Ask::of_form("rules.asks", form),
        set,
        (
            "rules",
            "who you are, to keep less of what is deleted",
            "to change what a delete keeps",
        ),
    )
}
