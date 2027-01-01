//! One connection, read under a deadline, and the table that sends each
//! request to its handler, behind the page key, the origin check and the
//! features the shell has.

use std::{
    io::Read as _,
    net::{Shutdown, TcpStream},
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use super::{
    APP_CSS, APP_JS, CONNECTION_DEADLINE, Context, I18N_JS, ICON_PNG, INDEX_HTML, LEGAL_NOTICE,
    LEGAL_PRIVACY, LEGAL_TERMS, Mode, READ_TIMEOUT, TEXT,
    account_actions::{
        another_account, delete_account, devices_list, remove_account, remove_check, sign_out,
        withdraw_device,
    },
    asked, deletion,
    desktop::{open_folder, pick},
    duplicates::{activity, always, duplicates_remove, duplicates_view, proof, rewind, sizes},
    email,
    features::Features,
    holdings::holdings_view,
    http::{self, Request, Response},
    inviting,
    json::{self, field, object, quote},
    lock, media,
    news::{machines_view, news_seen, news_view, tend},
    ok_json, photos,
    places::{name_save, places, places_ask, places_save},
    preferences::{choose_language, choose_theme, page_html},
    private,
    rooms::{market_save, market_view, rooms_save, rooms_view},
    settings_actions::{
        autostart_change, autostart_json, copies_save, copies_values, disk_job, files_change, held,
        host_setting, hosting_save, hosting_values, keep_save, machine_save, peers_change,
        peers_list, steer,
    },
    setup_run::{keep_copy, start_forgot, start_passphrase, start_run, start_words},
    sharing::{shared_save, shared_view},
    state::{check_name, free_space, plan_json, space_default, state_json, suggest},
    usb::{copy_state, key_check, keys, start_copy},
};

/// Reads from a stream, refusing to go past an absolute instant: each read
/// waits at most what is left, so dripping bytes cannot extend the life of a
/// connection the way they extend a per-read timeout.
pub(super) struct Deadline<'a> {
    stream: &'a TcpStream,
    until: Instant,
}

impl std::io::Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left.min(READ_TIMEOUT)))?;
        std::io::Read::read(&mut &*self.stream, buf)
    }
}

const HTML: &str = "text/html; charset=utf-8";

/// Read one request, answer it, close.
pub(super) fn handle(ctx: &Arc<Context>, mut stream: TcpStream) {
    let until = Instant::now() + CONNECTION_DEADLINE;
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    let number = ctx.is_read(&stream);
    let read = http::read_request(&mut Deadline {
        stream: &stream,
        until,
    });
    ctx.was_read(number);
    let response = match read {
        Ok(request) if request.path.starts_with("/media/") => {
            return media::serve(ctx, &request, &mut stream);
        }
        Ok(request) => route(ctx, &request),
        Err(status) => Response::refuse(
            status,
            "refused: the request was too large, too slow or malformed",
        ),
    };
    let _ = http::write_response(&mut stream, &response);
    let _ = stream.shutdown(Shutdown::Write);
    // Read a little of what is left before closing, so the close is not a
    // reset that destroys the answer before the client reads it. Bounded in
    // bytes and time: an oversized body is still never read whole.
    let mut drain = Deadline {
        stream: &stream,
        until: until.min(Instant::now() + Duration::from_millis(200)),
    };
    let _ = std::io::copy(
        &mut (&mut drain).take(http::MAX_BODY as u64),
        &mut std::io::sink(),
    );
}

pub(super) fn route(ctx: &Arc<Context>, request: &Request) -> Response {
    if !http::host_allowed(request, ctx.port) {
        return Response::refuse(
            403,
            &format!(
                "this page answers only at http://127.0.0.1:{}/ on this machine",
                ctx.port
            ),
        );
    }
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/" | "/index.html") => {
            Response::new(200, HTML, page_html(ctx, request, INDEX_HTML))
        }
        ("GET", "/photos") if ctx.backends.features.photos => {
            Response::new(200, HTML, page_html(ctx, request, photos::HTML))
        }
        ("GET", "/private") if ctx.mode == Mode::Settings => {
            Response::new(200, HTML, page_html(ctx, request, private::HTML))
        }
        ("GET", "/private.css") => Response::new(200, "text/css; charset=utf-8", private::CSS),
        ("GET", "/private.js") => Response::new(200, "text/javascript; charset=utf-8", private::JS),
        ("GET", "/photos.css") => Response::new(200, "text/css; charset=utf-8", photos::CSS),
        ("GET", "/photos.js") => Response::new(200, "text/javascript; charset=utf-8", photos::JS),
        ("GET", "/app.css") => Response::new(200, "text/css; charset=utf-8", APP_CSS),
        ("GET", "/app.js") => Response::new(200, "text/javascript; charset=utf-8", APP_JS),
        ("GET", "/i18n.js") => Response::new(200, "text/javascript; charset=utf-8", I18N_JS),
        ("GET", "/icon.png") => Response::new(200, "image/png", ICON_PNG),
        ("GET", "/legal/notice") => Response::new(200, TEXT, LEGAL_NOTICE),
        ("GET", "/legal/privacy") => Response::new(200, TEXT, LEGAL_PRIVACY),
        ("GET", "/legal/terms") => Response::new(200, TEXT, LEGAL_TERMS),
        (_, path) if path.starts_with("/api/") => api(ctx, request),
        ("GET", _) => Response::refuse(404, "no such page"),
        _ => Response::refuse(405, "not here"),
    }
}

pub(super) fn api(ctx: &Arc<Context>, request: &Request) -> Response {
    let token_ok = request.count("x-itsanas-token") == 1
        && request
            .header("x-itsanas-token")
            .is_some_and(|given| http::same_secret(given.as_bytes(), ctx.token.as_bytes()));
    if !token_ok {
        return Response::refuse(
            403,
            "this page's key is missing or wrong: open the address the command printed",
        );
    }
    if !http::origin_allowed(request, ctx.port) {
        return Response::refuse(403, "refused: this request came from another site");
    }
    let (method, path) = (request.method.as_str(), request.path.as_str());
    // Polls are not actions: a forgotten tab polls too.
    if !matches!((method, path), ("GET", "/api/state" | "/api/copy-to-key")) {
        *lock(&ctx.last_action) = Instant::now();
    }
    if let Some(refusal) = gate(ctx.backends.features, path, request) {
        return refusal;
    }
    match (method, path) {
        ("GET", "/api/state") => ok_json(state_json(ctx)),
        ("GET", "/api/keys") if ctx.mode == Mode::Settings => keys(ctx),
        ("POST", "/api/keys") if ctx.mode == Mode::Settings => key_check(ctx, request),
        ("GET", "/api/copy-to-key") if ctx.mode == Mode::Settings => copy_state(ctx),
        ("POST", "/api/copy-to-key") if ctx.mode == Mode::Settings => start_copy(ctx, request),
        ("GET", "/api/plan") => ok_json(plan_json(ctx)),
        ("POST", "/api/run") => start_run(ctx, request),
        ("POST", "/api/control") if ctx.mode == Mode::Settings => steer(ctx, request),
        ("GET", "/api/hosting") if ctx.mode == Mode::Settings => hosting_values(ctx),
        ("POST", "/api/hosting") if ctx.mode == Mode::Settings => hosting_save(ctx, request),
        ("POST", "/api/machine") if ctx.mode == Mode::Settings => machine_save(ctx, request),
        ("POST", "/api/keep") if ctx.mode == Mode::Settings => keep_save(ctx, request),
        ("GET", "/api/copies") if ctx.mode == Mode::Settings => copies_values(ctx),
        ("POST", "/api/copies") if ctx.mode == Mode::Settings => copies_save(ctx, request),
        ("GET", "/api/places") if ctx.mode == Mode::Settings => places(ctx),
        ("POST", "/api/places") if ctx.mode == Mode::Settings => places_save(ctx, request),
        ("GET", "/api/news") if ctx.mode == Mode::Settings => news_view(ctx),
        ("POST", "/api/news") if ctx.mode == Mode::Settings => news_seen(ctx),
        (_, path) if of_machines(path) => about_machines(ctx, request),
        ("GET", "/api/holdings") if ctx.mode == Mode::Settings => holdings_view(ctx),
        ("GET", "/api/market") if ctx.mode == Mode::Settings => market_view(ctx),
        ("POST", "/api/market") if ctx.mode == Mode::Settings => market_save(ctx, request),
        ("GET", "/api/rooms") if ctx.mode == Mode::Settings => rooms_view(ctx),
        ("POST", "/api/rooms") if ctx.mode == Mode::Settings => rooms_save(ctx, request),
        (_, "/api/invite" | "/api/invited") => inviting::api(ctx, request),
        ("GET", "/api/shared") if ctx.mode == Mode::Settings => shared_view(ctx),
        ("POST", "/api/shared") if ctx.mode == Mode::Settings => shared_save(ctx, request),
        ("POST", "/api/held") if ctx.mode == Mode::Settings => held(ctx, request),
        (
            "GET" | "POST",
            "/api/proof" | "/api/activity" | "/api/rewind" | "/api/duplicates" | "/api/sizes"
            | "/api/always",
        ) if ctx.mode == Mode::Settings => about_files(ctx, request),
        ("POST", path) if own_page(path) => own(ctx, request),
        ("POST", "/api/signout") if ctx.mode == Mode::Settings => sign_out(ctx),
        ("POST", "/api/disk") if ctx.mode == Mode::Settings => disk_job(ctx, request),
        ("POST", "/api/name") if ctx.mode == Mode::Setup => check_name(ctx, request),
        ("POST", "/api/another") if ctx.mode == Mode::Setup => another_account(ctx, request),
        ("POST", "/api/language") => choose_language(ctx, request),
        ("POST", "/api/theme") => choose_theme(ctx, request),
        ("POST", "/api/host") => host_setting(ctx, request),
        ("POST", "/api/suggest") => suggest(ctx, request),
        ("POST", "/api/space-default") => space_default(ctx),
        ("POST", "/api/forgot") if ctx.mode == Mode::Settings => start_forgot(ctx),
        ("POST", "/api/words") if ctx.mode == Mode::Settings => start_words(ctx),
        ("POST", "/api/recovery-copy") if ctx.mode == Mode::Settings => keep_copy(ctx, true),
        ("POST", "/api/recovery-copy-off") if ctx.mode == Mode::Settings => keep_copy(ctx, false),
        ("POST", "/api/passphrase") if ctx.mode == Mode::Settings => start_passphrase(ctx),
        ("GET", "/api/devices") => devices_list(ctx),
        ("POST", "/api/withdraw") => withdraw_device(ctx, request),
        ("GET", "/api/remove") if ctx.mode == Mode::Settings => remove_check(ctx),
        ("POST", "/api/remove") if ctx.mode == Mode::Settings => remove_account(ctx, request),
        ("POST", "/api/delete") if ctx.mode == Mode::Settings => delete_account(ctx, request),
        ("GET" | "POST", "/api/email" | "/api/recovery-code") => email::api(ctx, request),
        (_, "/api/trash" | "/api/deletion" | "/api/traces") if ctx.mode == Mode::Settings => {
            deletion::api(ctx, request)
        }
        ("GET", "/api/files") if ctx.mode == Mode::Settings => {
            asked(ctx, &crate::desk::Ask::new("files", &[]))
        }
        ("POST", "/api/files") if ctx.mode == Mode::Settings => files_change(ctx, request),
        ("GET", "/api/autostart") if ctx.mode == Mode::Settings => {
            ok_json(autostart_json(&*(ctx.backends.service)(), ""))
        }
        ("POST", "/api/autostart") if ctx.mode == Mode::Settings => autostart_change(ctx, request),
        ("GET", "/api/peers") if ctx.mode == Mode::Settings => peers_list(ctx),
        ("POST", "/api/peers") if ctx.mode == Mode::Settings => peers_change(ctx, request),
        ("POST", "/api/free") => free_space(ctx, request),
        ("POST", "/api/pick") => pick(request),
        ("POST", "/api/open") => open_folder(ctx, request, false),
        ("POST", "/api/pin") => open_folder(ctx, request, true),
        ("POST", "/api/quit") => {
            ctx.quit.store(true, Ordering::SeqCst);
            ok_json(object(&[("said", quote("closed"))]))
        }
        _ => Response::refuse(404, "no such action"),
    }
}

/// Whether `path` is asked by a page beside Settings.
fn own_page(path: &str) -> bool {
    ["/api/photos", "/api/private"]
        .iter()
        .any(|page| path.starts_with(page))
}

/// What the photo gallery and the private folders ask.
fn own(ctx: &Arc<Context>, request: &Request) -> Response {
    if ctx.mode != Mode::Settings {
        Response::refuse(404, "no such action")
    } else if request.path.starts_with("/api/photos") {
        photos::api(ctx, request)
    } else {
        private::api(ctx, request)
    }
}

/// Whether `path` is about the machines of the account.
fn of_machines(path: &str) -> bool {
    [
        "/api/machines",
        "/api/tend",
        "/api/names",
        "/api/places/ask",
    ]
    .contains(&path)
}

/// The machines of the account, and looking after one from another.
fn about_machines(ctx: &Context, request: &Request) -> Response {
    if ctx.mode != Mode::Settings {
        return Response::refuse(404, "no such action");
    }
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/api/machines") => machines_view(ctx),
        ("POST", "/api/tend") => tend(ctx, request),
        ("POST", "/api/names") => name_save(ctx, request),
        ("POST", "/api/places/ask") => places_ask(ctx, request),
        _ => Response::refuse(404, "no such action"),
    }
}

/// The sections of Settings about what became of the files.
fn about_files(ctx: &Context, request: &Request) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        (method, "/api/proof") => proof(ctx, method == "POST"),
        ("POST", "/api/activity") => activity(ctx, request),
        ("POST", "/api/rewind") => rewind(ctx, request),
        ("GET", "/api/duplicates") => duplicates_view(ctx),
        ("POST", "/api/sizes") => sizes(ctx, request),
        (_, "/api/always") => always(ctx, request),
        ("POST", "/api/duplicates") => duplicates_remove(ctx, request),
        _ => Response::refuse(404, "no such action"),
    }
}

/// The refusal for a route whose feature this shell lacks, before the route
/// runs. The page hides what is missing; this is what makes that more than looks.
pub(super) fn gate(features: Features, path: &str, request: &Request) -> Option<Response> {
    let (enabled, what) = match path {
        "/api/pick" => (features.folder, "folder to browse for"),
        "/api/open" | "/api/pin" => (features.folder, "synced folder"),
        "/api/disk" => (features.disks, "disk to move or back up to"),
        "/api/keys" | "/api/copy-to-key" => (features.usb_key, "USB key to copy to"),
        "/api/another" => (features.another_account, "second account beside this one"),
        "/api/forgot" => (
            features.forgot_in_settings,
            "way to replace the keys while the account is open: lock it, then choose I forgot",
        ),
        path if path.starts_with("/api/photos/import") => {
            (features.folder, "folder of this computer to import")
        }
        path if path.starts_with("/api/photos") => (
            features.photos,
            "photos on this page: the app has a screen of its own for them",
        ),
        "/api/trash" => (
            features.folder,
            "trash on this page: a phone has its own, on its Files screen",
        ),
        "/api/files" => (
            features.folder,
            "list of files to free or keep: a phone keeps by its limit",
        ),
        "/api/autostart" => (
            features.background_choice,
            "switch for starting at login: the system starts this app",
        ),
        "/api/peers" => (
            features.advanced,
            "machine to sync with, named by its address",
        ),
        "/api/remove" | "/api/delete" => (
            features.remove_account,
            "way to remove or delete the account from here",
        ),
        // Done beside a computer's rounds; a phone asks it of the others.
        "/api/tend" => {
            let form = json::parse_form(&request.body).unwrap_or_default();
            (
                features.advanced || field(&form, "allow").is_none(),
                "machine without a screen to look after",
            )
        }
        // Sync now stays: it is what a phone's own button does.
        "/api/control" => {
            let form = json::parse_form(&request.body).unwrap_or_default();
            match field(&form, "action") {
                Some("pause" | "resume") => (features.sync_controls, "pause for syncing"),
                Some("interval") => (features.pace, "schedule for syncing"),
                _ => (true, ""),
            }
        }
        _ => return None,
    };
    Features::refuse(enabled, what)
}
