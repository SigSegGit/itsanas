//! Where the account's machines are (`/api/places`): the list, and what this
//! machine says of itself. The choice is this machine's alone: no route turns
//! it on anywhere else.

use itsanas_node::config::Locate;

use super::{
    Context,
    http::{Request, Response},
    json::{self, field},
    node_call,
};
use crate::failure::Failure;
use crate::locating;

pub(super) fn places(ctx: &Context) -> Response {
    node_call(ctx, |node| Ok(locating::list(node)?.to_string()))
}

/// Ask `device`, another live machine of this account, where it is now: the
/// list comes back with the ask pending beside it.
pub(super) fn places_ask(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let Some(device) = field(&form, "device").map(str::to_owned) else {
        return Response::refuse(400, "which machine to ask");
    };
    node_call(ctx, |node| {
        locating::ask::ask(node, &device).map_err(|why| Failure::Usage(why.to_string()))?;
        Ok(locating::list(node)?.to_string())
    })
}

/// `choice` (`off`, `approximate`, `exact`), then a position written by hand
/// (`lat`, `lon`) or `by=system`, which takes it back, `trouble` in the answer
/// says why the system gives no position.
pub(super) fn places_save(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let choice = field(&form, "choice").map(Locate::parse);
    if choice == Some(None) {
        return Response::refuse(400, "that is not one of the choices offered");
    }
    let degrees = |key| field(&form, key).map(|text| text.trim().replace(',', ".").parse::<f64>());
    let point = match (degrees("lat"), degrees("lon")) {
        (None, None) => None,
        (Some(Ok(lat)), Some(Ok(lon))) => Some((lat, lon)),
        _ => return Response::refuse(400, "a latitude and a longitude, in degrees"),
    };
    let back = field(&form, "by") == Some("system");
    let answer = match field(&form, "answer") {
        None => None,
        Some("on") => Some(true),
        Some("off") => Some(false),
        Some(_) => return Response::refuse(400, "answer is on or off"),
    };
    let mut waits = false;
    let mut response = node_call(ctx, |node| {
        if let Some(choice) = choice.flatten()
            && choice != node.config.locate
        {
            node.choose_locate(choice)?;
        }
        if let Some((lat, lon)) = point {
            locating::write(node, lat, lon).map_err(|why| Failure::Usage(why.to_string()))?;
        } else if back {
            node.place_typed(None)?;
        }
        if let Some(on) = answer {
            locating::ask::answer(node, on).map_err(|why| Failure::Usage(why.to_string()))?;
        }
        waits = locating::wants_reading(node).map_err(|why| Failure::Usage(why.to_string()))?;
        Ok(locating::list(node)?.to_string())
    });
    // A phone's app asks its system itself, told below.
    if response.status == 200 && waits && !cfg!(target_os = "android") {
        // Outside the node: the system may be asking the person.
        let read = locating::read_now();
        response = node_call(ctx, |node| {
            let trouble =
                locating::take(node, read).map_err(|why| Failure::Usage(why.to_string()))?;
            let mut reply = locating::list(node)?;
            reply["trouble"] = trouble.into();
            Ok(reply.to_string())
        });
    }
    if response.status == 200
        && let Some(choice) = choice.flatten()
    {
        ctx.backends.host.event("locate", choice.name());
    }
    response
}
