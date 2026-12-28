//! Inviting somebody and being invited (`/api/invite`, `/api/invited`). See
//! [`crate::inviting`].

use super::{Context, Mode, Request, Response, asked, json::field, json::parse_form, ok_json};
use crate::config::Config;
use crate::desk::Ask;
use crate::inviting::{Reader, look};
use crate::node::Node;

pub(super) fn api(ctx: &Context, request: &Request) -> Response {
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    match (request.method.as_str(), request.path.as_str(), ctx.mode) {
        ("GET", "/api/invite", Mode::Settings) => asked(ctx, &Ask::new("invitations", &[])),
        ("POST", "/api/invite", Mode::Settings) => {
            asked(ctx, &Ask::of_form("invitations.save", form))
        }
        ("POST", "/api/invited", Mode::Settings) => asked(ctx, &Ask::of_form("invited", form)),
        // Before an account: read here, and nothing is done with it.
        ("POST", "/api/invited", Mode::Setup) => {
            let config = Config::load(&Node::config_path(&ctx.home)).ok();
            let reader = Reader {
                config: config.as_ref(),
                me: None,
                only: ctx.backends.fixed_coordinator.as_ref(),
            };
            let text = field(&form, "text").unwrap_or_default();
            ok_json(look(text, reader, itsanas_discover::now_unix()).to_string())
        }
        _ => Response::refuse(404, "no such action"),
    }
}
