//! Where the account's machines are (`/api/places`): the list, and what this
//! machine says of itself. The choice is this machine's alone: no route turns
//! it on anywhere else.

use itsanas_node::config::Locate;

use super::{
    Context, asked,
    http::{Request, Response},
    json::{self, field},
    node_call,
};
use crate::desk::Ask;
use crate::failure::Failure;
use crate::locating;

pub(super) fn places(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("places", &[]))
}

/// Call `device`, this machine or another of the account, `name`; an empty
/// one takes the name back. Every machine of the account then shows it.
pub(super) fn name_save(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let (Some(device), Some(name)) = (field(&form, "device"), field(&form, "name")) else {
        return Response::refuse(400, "which machine, and what to call it");
    };
    asked(
        ctx,
        &Ask::new("name", &[("device", device), ("name", name)]),
    )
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
    asked(ctx, &Ask::new("places.ask", &[("device", &device)]))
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
    let mut told = form.clone();
    told.retain(|(key, _)| matches!(key.as_str(), "choice" | "by" | "answer"));
    if let Some((lat, lon)) = point {
        told.push(("lat".to_owned(), lat.to_string()));
        told.push(("lon".to_owned(), lon.to_string()));
    }
    if let Some(answer) = ctx.backends.nodes.ask(&Ask::of_form("places.save", told)) {
        return saved_by_the_daemon(answer, choice.flatten(), back);
    }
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

/// What the daemon kept. It reads the system's position itself as it starts
/// again; the page asks the system too, only to say why there is none.
fn saved_by_the_daemon(
    answer: crate::failure::Answer,
    choice: Option<Locate>,
    back: bool,
) -> Response {
    let mut shown: serde_json::Value = match answer.map(|text| serde_json::from_str(&text)) {
        Ok(Ok(shown)) => shown,
        Ok(Err(error)) => return Response::refuse(500, &error.to_string()),
        Err(failure) => return Response::refuse(409, &failure.message()),
    };
    let typed = shown["machines"][0]["place"]["typed"] == true;
    if (back || choice.is_some_and(|choice| choice != Locate::Off))
        && !typed
        && let Err(why) = locating::read_now()
    {
        shown["trouble"] = why.into();
    }
    super::ok_json(shown.to_string())
}
