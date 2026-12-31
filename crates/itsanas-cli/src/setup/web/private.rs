//! The private folders of the page (`docs/PRIVATE-FOLDERS.md`). What opens a
//! folder is in this server's memory ([`kept`]); its password is typed in the
//! system's window, except the one of a hidden folder, which the page takes in
//! its search because that is where a person who hides a folder types it.

use std::io::Write as _;
use std::sync::Arc;

use itsanas_crypto::folder::RandomId;
use itsanas_store::now_unix;
use itsanas_store::private::{id_from, id_text};
use serde_json::{Value, json};

use super::{
    Context, asked,
    http::{Request, Response},
    json::{field, parse_form},
    lock, media, ok_json, start_boxed, told,
};
use crate::desk::Ask;
use crate::error::CliError;
use crate::failure::{Answer, Failure};
use crate::private::{self, Coming, File, Moved, Open, kept, searching};
use crate::setup::SecretPrompt;
use crate::setup::secrets::{FolderPassword, Secret};

pub(super) const HTML: &str = include_str!("private/private.html");
pub(super) const CSS: &str = include_str!("private/private.css");
pub(super) const JS: &str = concat!(
    include_str!("app/page.js"),
    include_str!("app/hidden.js"),
    include_str!("private/folders.js"),
    include_str!("private/files.js"),
    include_str!("private/adding.js"),
    include_str!("private/start.js"),
);

/// The files being sent by the page at once, each with its address.
const MOST_COMING: usize = 8;

/// What the page sends into folders, piece by piece.
pub(super) type Sent = Vec<(String, RandomId, Coming)>;

type Form = [(String, String)];
type Result<T> = std::result::Result<T, Failure>;

fn usage(why: &str) -> Failure {
    Failure::Usage(why.to_owned())
}

fn need<'f>(form: &'f Form, key: &str) -> Result<&'f str> {
    field(form, key).ok_or_else(|| usage(&format!("`{key}` is missing")))
}

fn id(form: &Form) -> Result<RandomId> {
    id_from(need(form, "id")?).ok_or_else(|| usage("that is no private folder"))
}

fn is(form: &Form, key: &str) -> bool {
    field(form, key) == Some("true")
}

/// `POST /api/private...`.
pub(super) fn api(ctx: &Arc<Context>, request: &Request) -> Response {
    let act = request.path.strip_prefix("/api/private").unwrap_or("");
    if let Some(word) = act.strip_prefix("/piece/") {
        return answer(piece(ctx, word, &request.body));
    }
    let form = match parse_form(&request.body) {
        Ok(form) => form,
        Err(why) => return Response::refuse(400, &why),
    };
    match act {
        "/default" => return asked(ctx, &Ask::of_form("private.new", form)),
        "/new" | "/open" | "/password" | "/erase" | "/take" => {
            return job(ctx, act, form).unwrap_or_else(|why| answer(Err(why)));
        }
        "/read" => return answer(read(ctx, &form)),
        _ => {}
    }
    answer(done(ctx, act, &form))
}

fn answer(answer: Answer) -> Response {
    match answer {
        Ok(json) => ok_json(json),
        Err(failure) => Response::refuse(409, &failure.message()),
    }
}

fn done(ctx: &Context, act: &str, form: &Form) -> Answer {
    let door = |ask: &Ask| told(ctx, ask);
    let empty = || Ok("{}".to_owned());
    match act {
        "" => folders(ctx),
        "/look" => {
            let typed = need(form, "words")?;
            searching::typed(&ctx.home, &door, typed, now_unix())
        }
        "/search" => {
            if let Some(private) = field(form, "private") {
                let keep = field(form, "keep") == Some("true");
                searching::choose(&ctx.home, private == "true", keep, now_unix())?;
            }
            Ok(searching::to_json(&ctx.home, now_unix()))
        }
        "/close" => {
            kept::close(&ctx.home, id_from(field(form, "id").unwrap_or("")).as_ref());
            empty()
        }
        "/chosen" => Ok(json!({ "chosen": kept::chosen() }).to_string()),
        "/level" => private::level(&door, field(form, "at").unwrap_or("")),
        "/files" => files(ctx, form),
        "/copies" => {
            let paths = every(&door, form)?;
            let paths: Vec<&str> = paths.iter().map(|(from, _)| &**from).collect();
            let said = private::Copies::of(&door, &paths)?.said();
            Ok(json!({ "said": said }).to_string())
        }
        "/destroy" => told(ctx, &Ask::new("private.destroy", &[])),
        "/begin" => begin(ctx, form),
        "/end" => {
            let (open, coming) = sent(ctx, need(form, "word")?)?;
            Ok(json!({ "name": open.end(&door, coming)? }).to_string())
        }
        "/set" => {
            let open = kept::get(&ctx.home, &id(form)?)?;
            if let Err(why) = open.still(&door) {
                kept::close(&ctx.home, Some(open.id()));
                return Err(why);
            }
            let next = open.change(&door, need(form, "title")?, is(form, "hidden"), None)?;
            kept::keep(&ctx.home, next);
            empty()
        }
        "/back" | "/move" | "/rename" | "/trash" | "/restore" | "/delete" => change(ctx, act, form),
        _ => Err(usage("no such action")),
    }
}

/// The folders shown, and the hidden ones that are open.
fn folders(ctx: &Context) -> Answer {
    let door = |ask: &Ask| told(ctx, ask);
    let (known, hides_new) = private::all(&door)?;
    let open = kept::open_here(&ctx.home);
    let rows = known.iter().filter_map(|folder| {
        let opened = open.iter().find(|open| *open.id() == folder.id);
        if folder.is_hidden() && opened.is_none() {
            return None;
        }
        let title = opened.map(|open| open.title.clone());
        Some(json!({
            "id": id_text(&folder.id),
            "title": title.or_else(|| folder.title.clone()),
            "hidden": folder.is_hidden(),
            "open": opened.is_some(),
            "files": folder.files,
            "bytes": folder.bytes,
        }))
    });
    let rows: Vec<Value> = rows.collect();
    // An iPhone's web view keeps no download, and a phone's Files screen has
    // what is moved out.
    let saves = !ctx.backends.phone;
    Ok(json!({ "folders": rows, "hides_new": hides_new, "saves": saves }).to_string())
}

fn files(ctx: &Context, form: &Form) -> Answer {
    let door = |ask: &Ask| told(ctx, ask);
    let open = kept::get(&ctx.home, &id(form)?)?;
    open.empty_old(&door)?;
    let row = |file: &File| {
        json!([
            id_text(&file.id),
            file.name,
            file.size,
            file.modified,
            file.here,
            file.trashed,
        ])
    };
    let files: Vec<Value> = open.files(&door)?.iter().map(row).collect();
    Ok(json!({ "title": open.title, "hidden": open.hidden, "files": files }).to_string())
}

/// The files named one a line in `files`, by their numbers.
fn named(files: Vec<File>, form: &Form) -> Result<Vec<File>> {
    let asked: Vec<RandomId> = need(form, "files")?.lines().filter_map(id_from).collect();
    let files = files.into_iter().filter(|file| asked.contains(&file.id));
    let files: Vec<File> = files.collect();
    if files.is_empty() {
        return Err(usage("this file is gone from the private folder"));
    }
    Ok(files)
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn under(folder: &str, name: &str) -> String {
    match folder.trim_matches('/') {
        "" => name.to_owned(),
        folder => format!("{folder}/{name}"),
    }
}

fn change(ctx: &Context, act: &str, form: &Form) -> Answer {
    let door = |ask: &Ask| told(ctx, ask);
    let open = kept::get(&ctx.home, &id(form)?)?;
    let files = named(open.files(&door)?, form)?;
    let with = |name: &dyn Fn(&File) -> String| -> Vec<(File, String)> {
        files
            .iter()
            .map(|file| (file.clone(), name(file)))
            .collect()
    };
    let same = |file: &File| file.name.clone();
    match act {
        "/back" => {
            let into = field(form, "into").unwrap_or("");
            let files = with(&|file| under(into, &file.name));
            return Ok(moved_json(&open.give_back(&door, &files)?));
        }
        "/delete" => open.delete(&door, &files)?,
        "/trash" => open.rename(&door, &with(&same), Some(now_unix()))?,
        "/restore" => open.rename(&door, &with(&same), None)?,
        "/move" => {
            let into = field(form, "into").unwrap_or("");
            // A folder ticked goes whole: only what it lies in is left behind.
            let from = field(form, "from").unwrap_or("");
            let below = |file: &File| -> String {
                let rest = file.name.strip_prefix(from);
                let rest = rest.and_then(|rest| rest.strip_prefix('/'));
                let whole = if from.is_empty() {
                    Some(&*file.name)
                } else {
                    rest
                };
                under(into, whole.unwrap_or_else(|| last(&file.name)))
            };
            open.rename(&door, &with(&below), None)?;
        }
        _ => {
            let name = need(form, "name")?.to_owned();
            open.rename(&door, &with(&|_| name.clone())[..1], None)?;
        }
    }
    Ok("{}".to_owned())
}

fn moved_json(moved: &Moved) -> String {
    json!({ "done": moved.done, "failed": moved.failed }).to_string()
}

/// Where the page reads a file of a folder, once it is here.
fn read(ctx: &Arc<Context>, form: &Form) -> Answer {
    let id = id(form)?;
    let open = kept::get(&ctx.home, &id)?;
    let door = |ask: &Ask| told(ctx, ask);
    let mut files = named(open.files(&door)?, form)?;
    media::open_private(ctx, id, files.swap_remove(0))
}

fn begin(ctx: &Context, form: &Form) -> Answer {
    let id = id(form)?;
    let open = kept::get(&ctx.home, &id)?;
    let made = field(form, "made").and_then(|made| made.parse().ok());
    let coming = open.begin(&ctx.home, need(form, "name")?, made)?;
    let word = super::secret_word().map_err(|error| usage(&error.to_string()))?;
    let mut sent = lock(&ctx.sent);
    if sent.len() >= MOST_COMING {
        // The oldest: a page closed before its end leaves one.
        drop(sent.remove(0));
    }
    sent.push((word.clone(), id, coming));
    Ok(json!({ "word": word }).to_string())
}

fn piece(ctx: &Context, word: &str, body: &[u8]) -> Answer {
    let gone = || usage("this file is not being sent any more: send it again");
    let mut sent = lock(&ctx.sent);
    let coming = sent.iter_mut().find(|(known, _, _)| known == word);
    let (_, id, coming) = coming.ok_or_else(gone)?;
    kept::get(&ctx.home, id)?;
    let written = coming.into.write_all(body);
    written.map_err(|error| usage(&error.to_string()))?;
    Ok("{}".to_owned())
}

fn sent(ctx: &Context, word: &str) -> Result<(Arc<Open>, Coming)> {
    let mut sent = lock(&ctx.sent);
    let at = sent.iter().position(|(known, _, _)| known == word);
    let at = at.ok_or_else(|| usage("this file is not being sent any more: send it again"))?;
    let (_, id, coming) = sent.remove(at);
    drop(sent);
    Ok((kept::get(&ctx.home, &id)?, coming))
}

fn cli(failure: &Failure) -> CliError {
    CliError::Usage(failure.message())
}

fn new_password(prompt: &mut dyn SecretPrompt, title: &str) -> crate::error::Result<Secret> {
    let password = prompt.folder_password(title, FolderPassword::New)?;
    private::check_password(&password).map_err(|why| cli(&why))?;
    let again = prompt.folder_password(title, FolderPassword::Again)?;
    if again != password {
        return Err(CliError::Usage("the two are not the same".to_owned()));
    }
    Ok(password)
}

/// What asks for a password, or is long: the page follows it.
fn job(ctx: &Arc<Context>, act: &str, form: Vec<(String, String)>) -> Result<Response> {
    const WAITS: &str = "the password of the private folder";
    if act == "/new" {
        need(&form, "title")?;
        return Ok(start_boxed(
            ctx,
            "private-new",
            WAITS,
            Box::new(move |worker, prompt, _| {
                let title = field(&form, "title").unwrap_or_default();
                let password = new_password(prompt, title)?;
                let door = |ask: &Ask| told(worker, ask);
                let made = private::create(&door, title, is(&form, "hidden"), &password);
                kept::keep(&worker.home, made.map_err(|why| cli(&why))?);
                Ok("The private folder is made.".to_owned())
            }),
        ));
    }
    let id = id(&form)?;
    let door = |ask: &Ask| told(ctx, ask);
    if act == "/open" || act == "/erase" {
        let known = private::all(&door)?.0;
        // A hidden one is not told apart from none.
        let known = known
            .into_iter()
            .find(|one| one.id == id && !one.is_hidden());
        let known = known.ok_or_else(|| usage("no such private folder"))?;
        if act == "/open" {
            return Ok(start_boxed(
                ctx,
                "private-open",
                WAITS,
                Box::new(move |worker, prompt, _| {
                    let title = known.title.as_deref().unwrap_or_default();
                    let password = prompt.folder_password(title, FolderPassword::Open)?;
                    kept::unlock(&worker.home, &known, &password).map_err(|why| cli(&why))?;
                    Ok("The private folder is open.".to_owned())
                }),
            ));
        }
        if known.title.as_deref().unwrap_or_default() != field(&form, "title").unwrap_or_default() {
            return Err(usage("type the title of the folder to delete it"));
        }
        return Ok(start_boxed(
            ctx,
            "private-erase",
            "your passphrase, to delete the private folder",
            Box::new(move |worker, prompt, _| {
                let why = "to delete a private folder and all that is in it";
                crate::setup::keys::prove_identity(&worker.home, prompt, why)?;
                let ask = Ask::new("private.erase", &[("id", &id_text(&known.id))]);
                told(worker, &ask).map_err(|why| cli(&why))?;
                kept::close(&worker.home, Some(&known.id));
                Ok("The private folder is deleted.".to_owned())
            }),
        ));
    }
    let open = kept::get(&ctx.home, &id)?;
    if act == "/password" {
        return Ok(start_boxed(
            ctx,
            "private-password",
            WAITS,
            Box::new(move |worker, prompt, _| {
                let password = new_password(prompt, &open.title)?;
                let door = |ask: &Ask| told(worker, ask);
                let next = open.change(&door, &open.title, open.hidden, Some(&password));
                kept::keep(&worker.home, next.map_err(|why| cli(&why))?);
                Ok(private::CHANGED.to_owned())
            }),
        ));
    }
    need(&form, "paths")?;
    Ok(start_boxed(
        ctx,
        "private-take",
        "the files to be sealed",
        Box::new(move |worker, _, _| {
            let door = |ask: &Ask| told(worker, ask);
            take(&door, &open, &form).map_err(|why| cli(&why))
        }),
    ))
}

/// The files, those of each folder too, that are named one a line in `paths`.
fn every(door: private::Door<'_>, form: &Form) -> Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    for path in need(form, "paths")?.lines() {
        files.extend(private::expand(door, path)?);
    }
    Ok(files)
}

/// Move the files and the folders named one a line in; what a person reads.
fn take(door: private::Door<'_>, open: &Open, form: &Form) -> Answer {
    /// A few at a time: what is in is in, whatever becomes of the next.
    const AT_ONCE: usize = 50;
    let into = field(form, "into").unwrap_or("");
    let files = every(door, form)?.into_iter();
    let files: Vec<_> = files
        .map(|(from, name)| (from, under(into, &name)))
        .collect();
    let paths: Vec<&str> = files.iter().map(|(from, _)| &**from).collect();
    let copies = private::Copies::of(door, &paths)?;
    if let Some(said) = copies.said().filter(|_| !is(form, "known")) {
        return Err(usage(&said));
    }
    let mut all = Moved::default();
    for some in files.chunks(AT_ONCE) {
        let moved = open.take_known(door, some, &copies)?;
        all.done += moved.done;
        all.failed.extend(moved.failed);
    }
    let mut said = vec![format!("Files in the private folder now: {}", all.done)];
    let failed = all.failed.iter().take(20);
    said.extend(failed.map(|(name, why)| format!("Not moved: {name} ({why})")));
    if all.done == 0 && !all.failed.is_empty() {
        return Err(usage(&said[1..].join("\n")));
    }
    Ok(said.join("\n"))
}
