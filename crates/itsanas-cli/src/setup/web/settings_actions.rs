//! The settings of this machine: the shell's own settings, files, start at
//! login, the machines to sync with, hosting, steering and disk work.

use super::{
    super::ServiceControl,
    Context, asked,
    features::Features,
    hosting,
    http::{Request, Response},
    json::{self, field, object, quote},
    ok_json,
};
use crate::{desk::Ask, node::Node};
use itsanas_placement::{CopiesWhere, HostTier};

/// What a shell without [`Features::phone_folders`] is told it lacks.
const FOLDERS: &str = "folder sent by itself";

/// What a shell without [`Features::roll`] is told it lacks.
const LIBRARY: &str = "photo library to send";

/// How old a photo is, in months, to leave an iPhone: `index.html`'s choices.
const MONTHS: [&str; 4] = ["0", "1", "6", "12"];

/// The rows of a phone's list of what its background needs that have a button,
/// by the names `Upkeep.kt` and `app/upkeep.js` give them.
const UPKEEP: [&str; 6] = [
    "restricted",
    "battery",
    "autostart",
    "maker",
    "unused",
    "recents",
];

/// A setting only the shell can keep (the fingerprint, mobile data): the page
/// says it, the shell is told. Refused where the shell has no such thing.
pub(super) fn host_setting(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let features = ctx.backends.features;
    // Not a setting: a phone's shell asks GitHub, a computer runs `itsanas update`.
    if let Some(name @ ("update" | "update-open")) = field(&form, "name") {
        if let Some(refusal) = Features::refuse(features.update_check, "update check") {
            return refusal;
        }
        ctx.backends.host.event(name, "check");
        return ok_json(object(&[("name", quote(name))]));
    }
    // An invitation the app was opened with is answered: it is not offered again.
    if field(&form, "name") == Some("invitation") {
        ctx.backends.host.event("invitation", "answered");
        return ok_json(object(&[("name", quote("invitation"))]));
    }
    // A message to send, by the system's own sheet: who receives it is chosen
    // there.
    if field(&form, "name") == Some("share") {
        if let Some(refusal) = Features::refuse(features.share, "sheet to send a message") {
            return refusal;
        }
        ctx.backends
            .host
            .event("share", field(&form, "value").unwrap_or_default());
        return ok_json(object(&[("name", quote("share"))]));
    }
    // Folders: the shell opens the system's picker, at the folder named if one
    // is, stops one it named, or asks for the library's permission.
    if let Some(name @ ("folder-add" | "folder-stop" | "media-ask")) = field(&form, "name") {
        if let Some(refusal) = Features::refuse(features.phone_folders, FOLDERS) {
            return refusal;
        }
        let id = field(&form, "value").unwrap_or_default();
        if name == "folder-stop" && id.is_empty() {
            return Response::refuse(400, "which folder to stop");
        }
        ctx.backends.host.event(name, id);
        return ok_json(object(&[("name", quote(name))]));
    }
    // An iPhone's library: what was taken so many months ago leaves it, or iOS's
    // own settings open where the person allows it.
    if let Some(name @ ("roll-free" | "roll-allow")) = field(&form, "name") {
        if let Some(refusal) = Features::refuse(features.roll, LIBRARY) {
            return refusal;
        }
        let months = field(&form, "value").unwrap_or_default();
        if name == "roll-free" && !MONTHS.contains(&months) {
            return Response::refuse(400, "the months are 0, 1, 6 or 12");
        }
        ctx.backends.host.event(name, months);
        return ok_json(object(&[("name", quote(name))]));
    }
    // What the phone's system allows is changed in its own settings, which the
    // shell opens at the right page.
    if field(&form, "name") == Some("permission") {
        if let Some(refusal) = Features::refuse(features.metered, "permission to change") {
            return refusal;
        }
        let Some(which @ ("place" | "notify" | "install")) = field(&form, "value") else {
            return Response::refuse(400, "the permission is place, notify or install");
        };
        ctx.backends.host.event("permission", which);
        return ok_json(object(&[("name", quote("permission"))]));
    }
    // What the phone must allow for its background to go on (`Upkeep.kt`): the
    // shell opens the phone's page for a row, or hears that it is done.
    if let Some(name @ ("upkeep" | "upkeep-done")) = field(&form, "name") {
        if let Some(refusal) = Features::refuse(features.metered, "background to allow") {
            return refusal;
        }
        let Some(row) = field(&form, "value").filter(|row| UPKEEP.contains(row)) else {
            return Response::refuse(400, "no such row");
        };
        ctx.backends.host.event(name, row);
        return ok_json(object(&[("name", quote(name))]));
    }
    let (name, enabled, what) = match field(&form, "name") {
        Some("biometric") => (
            "biometric",
            features.biometric,
            "fingerprint or face unlock",
        ),
        Some("metered") => ("metered", features.metered, "choice about mobile data"),
        // Only a shell whose background works locked keeps a key for it.
        Some("background-key") => (
            "background-key",
            features.metered,
            "choice to keep the passphrase for the background",
        ),
        Some("roll") => ("roll", features.roll, LIBRARY),
        // The system's file picker is Android's; a computer has a folder instead.
        Some("outside") => ("outside", features.phone_folders, "file picker"),
        Some("folder-line") => ("folder-line", features.phone_folders, FOLDERS),
        _ => return Response::refuse(400, "no such setting"),
    };
    if let Some(refusal) = Features::refuse(enabled, what) {
        return refusal;
    }
    let Some(value @ ("on" | "off")) = field(&form, "value") else {
        return Response::refuse(400, "the value is on or off");
    };
    ctx.backends.host.event(name, value);
    // As it is now: a computer has asked the person by then, who may have said
    // no; a phone, which is told apart by its mobile data, asks after.
    let is = ctx.backends.host.value(name);
    let is = is.filter(|_| name == "biometric" && !features.metered);
    let value = is.as_deref().unwrap_or(value);
    ok_json(object(&[("name", quote(name)), ("value", quote(value))]))
}

/// Free a file of the synced folder here, or keep it here again
/// ([`crate::freeing`]); answers the list as it now stands.
pub(super) fn files_change(ctx: &Context, request: &Request) -> Response {
    const ACTIONS: &str = "the action is free, keep, everywhere, versions, restore or rename";
    let form = json::parse_form(&request.body).unwrap_or_default();
    // A search is a question, in the body all the same: a name is not left in
    // an address.
    if field(&form, "action") == Some("find") {
        return asked(ctx, &Ask::of_form("files", form));
    }
    let (Some(action), Some(_)) = (field(&form, "action"), field(&form, "path")) else {
        return Response::refuse(400, &format!("{ACTIONS}, with a path"));
    };
    let missing = |key| field(&form, key).is_none_or(str::is_empty);
    match action {
        "restore" if missing("id") => {
            return Response::refuse(400, "restore needs id");
        }
        "rename" if missing("to") => {
            return Response::refuse(400, "rename needs to");
        }
        "free" | "keep" | "everywhere" | "versions" | "restore" | "rename" => {}
        _ => return Response::refuse(400, ACTIONS),
    }
    asked(ctx, &Ask::of_form("files.change", form))
}

/// Whether this account's background service starts at login, and the switch.
/// The service is this instance's own, so one account's choice leaves the others'.
pub(super) fn autostart_change(ctx: &Context, request: &Request) -> Response {
    let form = json::parse_form(&request.body).unwrap_or_default();
    let on = match field(&form, "on") {
        Some("true") => true,
        Some("false") => false,
        _ => return Response::refuse(400, "on is true or false"),
    };
    let service = (ctx.backends.service)();
    if !service.installed() {
        return Response::refuse(
            409,
            "no background service runs this account here: the setup offers one",
        );
    }
    match service.set_autostart(on) {
        Ok(()) => ok_json(autostart_json(
            service.as_ref(),
            if on {
                "It starts when you log in."
            } else {
                "It no longer starts when you log in. It runs until it is stopped."
            },
        )),
        Err(error) => Response::refuse(500, &error.to_string()),
    }
}

pub(super) fn autostart_json(service: &dyn ServiceControl, said: &str) -> String {
    let installed = service.installed();
    let on = if installed { service.autostart() } else { None };
    object(&[
        ("installed", installed.to_string()),
        (
            "on",
            on.map_or_else(|| "null".to_owned(), |on| on.to_string()),
        ),
        ("said", quote(said)),
    ])
}

pub(super) fn peers_list(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("peers", &[]))
}

/// Add or forget a typed address: what `itsanas peer add` and `peer remove` do.
pub(super) fn peers_change(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    if field(&form, "action").is_none() || field(&form, "address").is_none() {
        return Response::refuse(400, "an action (add or forget) and an address are needed");
    }
    asked(ctx, &Ask::of_form("peers.change", form))
}

/// The switch and its settings, read from the file: asking must not disturb a
/// loop that is running.
pub(super) fn hosting_values(ctx: &Context) -> Response {
    if let Some(refusal) = Features::refuse(ctx.backends.features.hosting, "hosting") {
        return refusal;
    }
    match itsanas_node::config::Config::load(&Node::config_path(&ctx.home)) {
        Ok(config) => ok_json(hosting::to_json(&config)),
        Err(error) => Response::refuse(409, &error.to_string()),
    }
}

/// Save them, and the space offered with them (`pledgeGb`, in GB; empty or
/// not sent, it stays).
pub(super) fn hosting_save(ctx: &Context, request: &Request) -> Response {
    if let Some(refusal) = Features::refuse(ctx.backends.features.hosting, "hosting") {
        return refusal;
    }
    save_setting(ctx, request, "hosting.save")
}

/// The folder kept in step, and what a new version does.
pub(super) fn machine_save(ctx: &Context, request: &Request) -> Response {
    if let Some(refusal) = Features::refuse(ctx.backends.features.advanced, "setting of a computer")
    {
        return refusal;
    }
    save_setting(ctx, request, "machine.save")
}

/// How much of the account's files this machine keeps: `gb`, empty for all.
pub(super) fn keep_save(ctx: &Context, request: &Request) -> Response {
    save_setting(ctx, request, "keep")
}

fn save_setting(ctx: &Context, request: &Request, what: &str) -> Response {
    let mut form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    // A phone earns on what the whole account offers.
    form.retain(|(key, _)| key != "phone");
    form.push((
        "phone".to_owned(),
        (!ctx.backends.features.advanced).to_string(),
    ));
    asked(ctx, &Ask::of_form(what, form))
}

/// How available the hosts of this account's copies must be and where, and
/// what this machine says it keeps, with the choices offered: read from the file, so asking disturbs no running loop.
pub(super) fn copies_values(ctx: &Context) -> Response {
    asked(ctx, &Ask::new("copies", &[]))
}

/// `hosts`, a level's word (`cheapest`, `90` … `best`), and `where`, a place's
/// (`anywhere`, `near`, `2`, `3`), saved for the whole account; `declared`, a
/// level or `off`, for this machine, which no phone is asked. The next round
/// of each machine places by them. One not sent stays as it is.
pub(super) fn copies_save(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let hosts = field(&form, "hosts").map(HostTier::parse);
    let place = field(&form, "where").map(CopiesWhere::parse);
    let declared = field(&form, "declared").map(HostTier::parse_declared);
    if hosts == Some(None) || place == Some(None) || declared == Some(None) {
        return Response::refuse(400, "that is not one of the choices offered");
    }
    if declared.is_some()
        && let Some(refusal) = Features::refuse(
            ctx.backends.features.advanced,
            "availability to declare: a phone is not always on",
        )
    {
        return refusal;
    }
    asked(ctx, &Ask::of_form("copies.save", form))
}

/// Pause, resume, sync now, interval: the control file, through the same
/// function the commands use, so the page says the commands' words.
pub(super) fn steer(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let command = match field(&form, "action") {
        // A pause with an end ("for 1 hour", "for 8 hours") or until resumed;
        // the duration goes through the same parser as `itsanas pause --for`.
        Some("pause") => crate::Command::Pause {
            duration: field(&form, "for")
                .filter(|f| *f != "resume")
                .map(str::to_owned),
        },
        Some("resume") => crate::Command::Resume,
        Some("sync-now") => crate::Command::SyncNow,
        Some("interval") => crate::Command::Interval {
            every: Some(field(&form, "every").unwrap_or("auto").to_owned()),
        },
        _ => return Response::refuse(400, "no such action"),
    };
    match crate::steer_said(&ctx.home, &command) {
        Ok(said) => {
            // A phone with its app open keeps the pace itself: it is told, and
            // looks again at once.
            if let crate::Command::Interval { every: Some(every) } = &command {
                ctx.backends.host.event("pace", every);
            }
            ok_json(object(&[("said", quote(&said))]))
        }
        Err(error) => Response::refuse(409, &error.to_string()),
    }
}

/// Move the vault, write or read a backup, make a portable copy: the first
/// three are done by the running daemon (`jobs.rs`), which has the keys
/// open, so this page never asks for the passphrase; the page follows the
/// job through `/api/state`.
pub(super) fn disk_job(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let path = std::path::PathBuf::from(field(&form, "path").unwrap_or_default().trim());
    let kind = match field(&form, "action") {
        Some("move-vault") => crate::jobs::Kind::MoveVault {
            same_disk: field(&form, "same_disk") == Some("true"),
        },
        Some("export") => crate::jobs::Kind::Export,
        Some("restore") => crate::jobs::Kind::Restore,
        Some("portable") => {
            return match crate::portable::make(&path) {
                Ok(said) => ok_json(object(&[("said", quote(&said))])),
                Err(error) => Response::refuse(409, &error.to_string()),
            };
        }
        Some("portable-update") => {
            return match crate::portable::refresh::update(None) {
                Ok(said) => ok_json(object(&[("said", quote(&said))])),
                Err(error) => Response::refuse(409, &error.to_string()),
            };
        }
        _ => return Response::refuse(400, "no such action"),
    };
    if !crate::daemon_holds(&ctx.home) {
        return Response::refuse(
            409,
            "the ITSaNAS service is not running on this machine: start it (Start ITSaNAS, or \
             `itsanas daemon`), or do this in a terminal with `itsanas vault --move` or \
             `itsanas backup`",
        );
    }
    match crate::jobs::ask(&ctx.home, kind, &path) {
        Ok(_) => ok_json(object(&[(
            "said",
            quote("asked; the service starts within two seconds"),
        )])),
        Err(why) => Response::refuse(409, &why),
    }
}

/// `POST /api/held`: what a person says about the many files a folder pass
/// held, `apply`, `undo`, or, when none was rewritten, `only-here` or `delete-gone`; the daemon is asked for a pass now. Or `meant`, about
/// those another machine changed ([`crate::elsewhere`]).
pub(super) fn held(ctx: &Context, request: &Request) -> Response {
    let form = match json::parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    let answer = match field(&form, "answer") {
        Some("apply") => itsanas_folder::Answer::Apply,
        Some("undo") => itsanas_folder::Answer::Undo,
        Some("only-here") => itsanas_folder::Answer::OnlyHere,
        Some("delete-gone") => {
            return answered(
                ctx,
                itsanas_folder::Held::delete_gone(&crate::node::Node::store_path(&ctx.home)),
            );
        }
        Some("meant") => {
            let by = field(&form, "by").unwrap_or_default();
            return match crate::elsewhere::answered(&ctx.home, by, itsanas_discover::now_unix()) {
                Ok(_) => ok_json("{}".to_owned()),
                Err(error) => Response::refuse(500, &error.to_string()),
            };
        }
        _ => return Response::refuse(400, "Say apply, undo, only-here, delete-gone or meant."),
    };
    answered(
        ctx,
        itsanas_folder::Held::answer(&crate::node::Node::store_path(&ctx.home), answer),
    )
}

fn answered(ctx: &Context, said: std::io::Result<bool>) -> Response {
    let held = || itsanas_folder::Held::read(&crate::node::Node::store_path(&ctx.home));
    match said {
        Ok(true) => {
            crate::setup::verify::ask_for_a_round(&ctx.home);
            ok_json("{}".to_owned())
        }
        Ok(false) if held().is_some() => Response::refuse(
            409,
            "Files were rewritten since you were asked. Look again before you answer.",
        ),
        Ok(false) => Response::refuse(409, "Nothing waits for an answer any more."),
        Err(error) => Response::refuse(500, &error.to_string()),
    }
}
