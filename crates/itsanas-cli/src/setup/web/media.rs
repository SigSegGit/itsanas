//! A photo or a film of the account, given to the page's `<img>` and
//! `<video>`, which cannot send the page's key: the page asks for the file
//! with its key and gets an address nobody can guess, good for that file and
//! for as long as this server lives.
//!
//! A film goes in parts, as the player asks for them; a file is never whole
//! in memory. What is sent is only ever called a picture, a film or bytes: a
//! file of the account that is a web page must not run as one of ours.

use std::{
    collections::{HashMap, VecDeque},
    fmt::Write as _,
    net::TcpStream,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use itsanas_crypto::folder::RandomId;
use itsanas_store::private::id_text;
use serde_json::{Value, json};

use super::{
    Context,
    http::{self, Request, Response},
    json::{field, parse_form},
    lock, ok_json,
};
use crate::{
    desk::{Ask, PART, part_of},
    failure::{Answer, Failure},
    private::{File, Open, kept},
};

/// Addresses kept at once; past it the first given is no longer good.
const MOST: usize = 2000;

/// How long the page waits for a file to come from another machine before it
/// is told that it is still coming.
const PATIENCE: Duration = Duration::from_secs(8);

pub(super) const NOT_RUNNING: &str =
    "ITSaNAS is not running on this machine. Start it, then open the photos again.";

/// One file the page may read, at `/media/<word>`.
#[derive(Debug)]
struct Media {
    word: String,
    path: String,
    size: u64,
    /// The private folder it is in, and which file it is there.
    of: Option<(RandomId, File)>,
}

/// How long a failure nobody waited for is worth saying.
const LATE: Duration = Duration::from_secs(60);

/// The files the page may read, and what could not come after it stopped
/// waiting: without it the page would be told for ever that it is coming.
#[derive(Debug, Default)]
pub(super) struct Given(VecDeque<Arc<Media>>, HashMap<String, (Instant, String)>);

impl Given {
    /// The address of `path`, the one given before when nothing changed.
    fn give(
        &mut self,
        path: &str,
        size: u64,
        of: Option<(RandomId, File)>,
    ) -> std::result::Result<String, Failure> {
        let one = |of: &Option<(RandomId, File)>| of.as_ref().map(|(id, file)| (*id, file.id));
        let same = |it: &&Arc<Media>| it.path == path && it.size == size && one(&it.of) == one(&of);
        let known = self.0.iter().find(same);
        if let Some(known) = known {
            return Ok(known.word.clone());
        }
        let word = super::secret_word()
            .map_err(|error| Failure::Usage(format!("no randomness for an address: {error}")))?;
        if self.0.len() >= MOST {
            self.0.pop_front();
        }
        self.0.push_back(Arc::new(Media {
            word: word.clone(),
            path: path.to_owned(),
            size,
            of,
        }));
        Ok(word)
    }

    fn failed(&mut self, path: &str, why: String) {
        self.1.retain(|_, (at, _)| at.elapsed() < LATE);
        self.1.insert(path.to_owned(), (Instant::now(), why));
    }

    /// Why `path` did not come, said once.
    fn why(&mut self, path: &str) -> Option<String> {
        let (at, why) = self.1.remove(path)?;
        (at.elapsed() < LATE).then_some(why)
    }

    fn find(&self, word: &str) -> Option<Arc<Media>> {
        let same = |it: &&Arc<Media>| http::same_secret(word.as_bytes(), it.word.as_bytes());
        self.0.iter().find(same).cloned()
    }
}

/// Have the daemon answer beside its rounds. The gallery asks many times a
/// second: opening the account for each, as the other sections do where
/// nothing runs, would ask for the passphrase as often.
pub(super) fn by_the_daemon(ctx: &Context, what: &Ask) -> Answer {
    ctx.backends
        .nodes
        .ask(what)
        .unwrap_or_else(|| Err(Failure::Usage(NOT_RUNNING.to_owned())))
}

/// `POST /api/photos/open`: `path`, brought here if it is elsewhere. Answers
/// where to read it, or that it is still coming.
pub(super) fn open(ctx: &Arc<Context>, request: &Request) -> Response {
    let form = parse_form(&request.body).unwrap_or_default();
    let Some(path) = field(&form, "path").map(str::to_owned) else {
        return Response::refuse(400, "`path` is missing");
    };
    if let Some(why) = lock(&ctx.given).why(&path) {
        return Response::refuse(409, &why);
    }
    let (done, wait) = mpsc::channel();
    let (worker, asked) = (Arc::clone(ctx), Ask::new("photo-open", &[("path", &path)]));
    let fetched = path.clone();
    // On its own: a film takes longer to come than a browser waits.
    let started = std::thread::Builder::new()
        .name("photo-open".to_owned())
        .spawn(move || {
            let answer = by_the_daemon(&worker, &asked);
            // Past the daemon's patience the file is still coming.
            if let Err(mpsc::SendError(Err(failure))) = done.send(answer)
                && !failure.message().contains(crate::desk::STILL)
            {
                lock(&worker.given).failed(&fetched, failure.message());
            }
        });
    if started.is_err() {
        return Response::refuse(409, "could not start");
    }
    let still = || ok_json(json!({ "coming": true }).to_string());
    let answer = match wait.recv_timeout(PATIENCE) {
        Ok(Ok(answer)) => serde_json::from_str::<Value>(&answer).unwrap_or_default(),
        Ok(Err(failure)) => return Response::refuse(409, &failure.message()),
        Err(_) => return still(),
    };
    let Some(size) = answer["bytes"].as_u64() else {
        return still();
    };
    match address(ctx, &path, size, None) {
        Ok(json) => ok_json(json),
        Err(failure) => Response::refuse(409, &failure.message()),
    }
}

fn address(ctx: &Context, path: &str, size: u64, of: Option<(RandomId, File)>) -> Answer {
    let word = lock(&ctx.given).give(path, size, of)?;
    Ok(json!({ "url": format!("/media/{word}"), "bytes": size }).to_string())
}

/// [`open`], for `file` of the private folder `id`. The address opens nothing
/// once the folder is closed.
pub(super) fn open_private(ctx: &Arc<Context>, id: RandomId, file: File) -> Answer {
    let of = id_text(&file.id);
    if let Some(why) = lock(&ctx.given).why(&of) {
        return Err(Failure::Usage(why));
    }
    if !file.here {
        let (done, wait) = mpsc::channel();
        let (worker, wanted) = (Arc::clone(ctx), file.clone());
        let started = std::thread::Builder::new()
            .name("private-open".to_owned())
            .spawn(move || {
                let brought = Open::bring(&|ask: &Ask| super::told(&worker, ask), &wanted);
                if let Err(mpsc::SendError(Err(failure))) = done.send(brought)
                    && !failure.message().contains(crate::desk::STILL)
                {
                    lock(&worker.given).failed(&of, failure.message());
                }
            });
        started.map_err(|_| Failure::Usage("could not start".to_owned()))?;
        match wait.recv_timeout(PATIENCE) {
            Ok(brought) => brought?,
            Err(_) => return Ok(json!({ "coming": true }).to_string()),
        }
    }
    address(ctx, &file.name.clone(), file.size, Some((id, file)))
}

/// What a file is sent as, by its name. Never a page, a script or a drawing
/// that holds one.
fn content_type(path: &str) -> &'static str {
    let ending = path.rsplit_once('.').map_or("", |(_, ending)| ending);
    match ending.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "heic" | "heif" => "image/heic",
        // A `.mov` of a phone is an MP4 in all but name, which the browsers
        // that refuse its own type play.
        "mp4" | "m4v" | "mov" => "video/mp4",
        "webm" | "mkv" => "video/webm",
        "3gp" => "video/3gpp",
        _ => "application/octet-stream",
    }
}

/// The part a player asks for: the first byte and the one after the last, or
/// everything. `Err` when it is past the end.
fn range(asked: Option<&str>, size: u64) -> std::result::Result<Option<(u64, u64)>, ()> {
    let Some(span) = asked.and_then(|asked| asked.strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Several parts in one answer: everything is an answer too.
    let Some((from, to)) = span.split_once('-').filter(|_| !span.contains(',')) else {
        return Ok(None);
    };
    let (from, to) = match (from.trim().parse::<u64>(), to.trim().parse::<u64>()) {
        (Ok(from), Ok(to)) if to >= from => (from, to.saturating_add(1).min(size)),
        (Ok(from), Err(_)) if to.trim().is_empty() => (from, size),
        (Err(_), Ok(last)) if from.trim().is_empty() && last > 0 => {
            (size.saturating_sub(last), size)
        }
        _ => return Ok(None),
    };
    if from >= size {
        return Err(());
    }
    // A player given less than it asked for asks again.
    Ok(Some((from, to.min(from.saturating_add(PART as u64)))))
}

/// The name a download is saved under.
fn saved_as(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut header = "attachment; filename*=UTF-8''".to_owned();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
            header.push(char::from(byte));
        } else {
            let _ = write!(header, "%{byte:02X}");
        }
    }
    header
}

fn read(ctx: &Context, media: &Media, at: u64) -> std::result::Result<Vec<u8>, Failure> {
    *lock(&ctx.last_action) = Instant::now();
    if let Some((id, file)) = &media.of {
        let open = kept::get(&ctx.home, id)?;
        return open.read(&|ask: &Ask| super::told(ctx, ask), file, at);
    }
    let form = [("path", media.path.as_str()), ("at", &at.to_string())];
    let part = part_of(&by_the_daemon(ctx, &Ask::new("photo-part", &form))?)?;
    if part.is_empty() && at < media.size {
        return Err(Failure::Usage(
            "this photo changed: open it again".to_owned(),
        ));
    }
    Ok(part)
}

/// Answer `GET /media/<word>`, or `/media/<word>/save` to keep the file.
pub(super) fn serve(ctx: &Context, request: &Request, stream: &mut TcpStream) {
    let refuse = |stream: &mut TcpStream, status, why: &str| {
        let _ = http::write_response(stream, &Response::refuse(status, why));
    };
    if !http::host_allowed(request, ctx.port) || !http::origin_allowed(request, ctx.port) {
        return refuse(stream, 403, "refused: this request came from another site");
    }
    let asked = request.path.strip_prefix("/media/").unwrap_or_default();
    let (word, save) = asked
        .strip_suffix("/save")
        .map_or((asked, false), |word| (word, true));
    let media = lock(&ctx.given).find(word);
    let Some(media) = media.filter(|_| request.method == "GET") else {
        return refuse(stream, 404, "no such photo");
    };
    let mut headers = vec![("Accept-Ranges", "bytes".to_owned())];
    if save {
        headers.push(("Content-Disposition", saved_as(&media.path)));
    }
    let Ok(range) = range(request.header("range"), media.size) else {
        headers.push(("Content-Range", format!("bytes */{}", media.size)));
        let _ = http::write_head(stream, 416, "text/plain", 0, &headers);
        return;
    };
    let (from, to) = range.unwrap_or((0, media.size));
    // The first part before any word of success.
    let mut part = match read(ctx, &media, from) {
        Ok(part) => part,
        Err(failure) => return refuse(stream, 409, &failure.message()),
    };
    if range.is_some() {
        let span = format!("bytes {from}-{}/{}", to - 1, media.size);
        headers.push(("Content-Range", span));
    }
    let status = if range.is_some() { 206 } else { 200 };
    let kind = content_type(&media.path);
    if http::write_head(stream, status, kind, to - from, &headers).is_err() {
        return;
    }
    let mut at = from;
    while at < to {
        let left = usize::try_from(to - at).unwrap_or(usize::MAX);
        part.truncate(left);
        if std::io::Write::write_all(stream, &part).is_err() {
            return;
        }
        at += part.len() as u64;
        if at < to {
            // Cut short, the browser sees a length it was not given: not a file.
            let Ok(next) = read(ctx, &media, at) else {
                return;
            };
            part = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sabotage: a part as long as asked for; or one past the end.
    #[test]
    fn a_player_gets_the_part_it_asks_for_and_never_more_than_one() {
        let part = PART as u64;
        for (asked, size, given) in [
            (None, 10, Ok(None)),
            (Some("bytes=0-1"), 10, Ok(Some((0, 2)))),
            (Some("bytes=0-"), 10, Ok(Some((0, 10)))),
            (Some("bytes=0-"), 10 * part, Ok(Some((0, part)))),
            (Some("bytes=4-99"), 10, Ok(Some((4, 10)))),
            (Some("bytes=-3"), 10, Ok(Some((7, 10)))),
            (Some("bytes=-30"), 10, Ok(Some((0, 10)))),
            (Some("bytes=10-"), 10, Err(())),
            (Some("bytes=0-"), 0, Err(())),
            (Some("bytes=5-4"), 10, Ok(None)),
            (Some("bytes=0-1,3-4"), 10, Ok(None)),
            (Some("lines=0-1"), 10, Ok(None)),
            (Some("bytes=18446744073709551615-"), 10, Err(())),
        ] {
            assert_eq!(range(asked, size), given, "{asked:?} of {size}");
        }
    }

    /// Sabotage: take the type from the file's name as it comes.
    #[test]
    fn red_team_no_file_of_the_account_is_sent_as_a_page_or_a_script() {
        for path in [
            "a.html",
            "a.svg",
            "a.js",
            "a.xml",
            "a.css",
            "a",
            "a.jpg.htm",
        ] {
            assert_eq!(content_type(path), "application/octet-stream", "{path}");
        }
        assert_eq!(content_type("Camera/A.JPG"), "image/jpeg");
    }

    /// A name goes into a header. Sabotage: as it is.
    #[test]
    fn red_team_a_file_s_name_cannot_write_a_header_of_its_own() {
        let header = saved_as("a/été\r\nX-Evil: 1\".jpg");
        assert_eq!(
            header,
            "attachment; filename*=UTF-8''%C3%A9t%C3%A9%0D%0AX-Evil%3A%201%22.jpg"
        );
    }

    #[test]
    fn the_first_address_given_goes_when_there_are_too_many() {
        let mut given = Given::default();
        let first = given.give("a", 1, None).expect("word");
        assert_eq!(
            given.give("a", 1, None).expect("word"),
            first,
            "opened again"
        );
        assert_ne!(given.give("a", 2, None).expect("word"), first, "it changed");
        for at in 0..MOST {
            given.give(&format!("b{at}"), 1, None).expect("word");
        }
        assert_eq!(given.0.len(), MOST);
        assert!(given.find(&first).is_none());
        assert!(given.find("").is_none());
        given.failed("a", "nobody holds it".to_owned());
        assert_eq!(given.why("b"), None);
        assert_eq!(given.why("a").as_deref(), Some("nobody holds it"));
        assert_eq!(given.why("a"), None, "it is tried again");
    }
}
