//! The photo gallery, a page of its own on this same server (`/photos`): what
//! an Android phone draws itself, for a computer and an iPhone. What it shows
//! and does is the phone's own code (`crate::phone`), asked through the
//! daemon; the small pictures are drawn by the browser and kept sealed.

use std::sync::Arc;

use serde_json::json;

use super::{
    Context, Request, Response, asked,
    json::parse_form,
    media::{self, by_the_daemon},
    ok_json,
};
use crate::{
    desk::{Ask, STILL},
    failure::Failure,
};

pub(super) const HTML: &str = include_str!("photos/photos.html");
pub(super) const CSS: &str = include_str!("photos/photos.css");
/// The page's script: the helpers of Settings, then one concern per file,
/// one function between them as `app.js` is.
pub(super) const JS: &str = concat!(
    include_str!("app/page.js"),
    include_str!("app/hidden.js"),
    include_str!("photos/grid.js"),
    include_str!("photos/pictures.js"),
    include_str!("photos/viewer.js"),
    include_str!("photos/albums.js"),
    include_str!("photos/sharing.js"),
    include_str!("photos/alike.js"),
    include_str!("photos/importing.js"),
    include_str!("photos/start.js"),
);

/// `POST /api/photos...`: each a question of `desk/photos.rs`.
pub(super) fn api(ctx: &Arc<Context>, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let what = match request.path.as_str() {
        "/api/photos/open" => return media::open(ctx, request),
        "/api/photos" => "photos",
        "/api/photos/thumbs" => "photo-thumbs",
        "/api/photos/drawn" => "photo-drawn",
        // An iPhone, whose node is here, does a change itself (`asked`).
        "/api/photos/album" => return asked(ctx, &Ask::of_form("photos.album", form)),
        // As every delete of this page: where the machine asks the person
        // first, the daemon does not do it on the word of a file.
        "/api/photos/trash" => return asked(ctx, &Ask::of_form("photos.trash", form)),
        "/api/photos/import" => "photo-import",
        "/api/photos/import/go" => "photos.import",
        "/api/photos/alike" => "alike",
        "/api/photos/looked" => "alike-looked",
        "/api/photos/keep" => "alike-keep",
        _ => return Response::refuse(404, "no such action"),
    };
    let ask = Ask::of_form(what, form);
    let answer = if what == "photos.import" {
        crate::importing::until_answered(|| by_the_daemon(ctx, &ask), Failure::message)
    } else {
        by_the_daemon(ctx, &ask)
    };
    match answer {
        Ok(answer) => ok_json(answer),
        // A look at a slow disk outlasts an answer, and a browser's patience.
        Err(failure) if what == "photo-import" && failure.message().contains(STILL) => {
            ok_json(json!({ "still": true }).to_string())
        }
        Err(failure) => Response::refuse(409, &failure.message()),
    }
}
