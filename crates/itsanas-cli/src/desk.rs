//! Asking the running daemon something, and getting its answer at once.
//!
//! The daemon holds the store, and only one process may. Until 2026-12-13 a
//! Settings page that wanted the list of machines ended the daemon, opened
//! the store itself and started the daemon again: each look cut a round
//! short, and the next start checked the whole index, so on a laptop that
//! looked often no round ever finished. Now the daemon answers itself, beside
//! its rounds; what can be asked is the table of [`answers`].
//!
//! The asker listens on this computer's loopback and leaves a file in the
//! home ([`DESK`]): the port, a one-time word, the question. Writing there is
//! the right `control.rs` and `jobs.rs` already rest on. The daemon connects,
//! proves it read the file with the word, and does what is asked only once
//! the asker says it still waits: an asker that gave up does it another way,
//! and nothing is done twice. The answer (a position, a name) crosses the
//! loopback and is never written down.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use fs4::{FileExt, TryLockError};
use itsanas_node::config::Config;
use serde_json::{Value, json};

use crate::failure::{Answer, Failure};
use crate::jobs::{Job, Kind};
use crate::node::Node;

mod answers;
mod photos;
mod private;
mod tended;
mod unsaid;

pub(crate) use photos::{PART, part_of};
pub(crate) use private::staged;
pub(crate) use unsaid::Unsaid;

/// The words of a search, in the form of a question.
const FIND: &str = "find";

/// The question waiting, in the node's home.
pub(crate) const DESK: &str = "desk";
/// In the node's home, how its daemon stands towards questions.
const STANCE: &str = "desk-stance";
/// In the node's home, the lock its daemon holds while it lives ([`Presence`]).
const ALIVE: &str = "daemon-alive";
/// In the node's home, the lock of the one whose question waits: the pages and
/// the terminals of a person are programs of their own.
const TURN: &str = "desk-turn";

/// How long a daemon that answers is waited for, and one that starts.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });
/// How often the daemon looks for a question.
const LOOK: Duration = Duration::from_millis(400);
/// How often it looks, and for how long, after one: a page that draws photos
/// asks many in a row, each waiting for the one before to be taken.
const LOOK_AGAIN: Duration = Duration::from_millis(15);
const MORE_COMES: Duration = Duration::from_secs(5);
/// How long the asker waits for a daemon that does not say it answers; one
/// of an older version never comes.
const COMES: Duration = Duration::from_secs(4);
/// How long it waits for the answer: a withdrawal asks the coordinator.
pub(crate) const ANSWERS: Duration = Duration::from_secs(90);
/// What an asker is told past [`ANSWERS`]: it goes on, and its answer is lost.
pub(crate) const STILL: &str = "ITSaNAS is still doing it: look again in a moment";
/// How long a terminal waits, which stops waiting when its person says so.
const TERMINAL_WAITS: Duration = Duration::from_secs(60 * 60);
/// What a daemon says to a question of a later version.
pub(crate) const UNKNOWN: &str = "this version of ITSaNAS does not know that request";
/// The largest question and the largest answer read.
const MAX_QUESTION: u64 = 1024 * 1024;
const MAX_ANSWER: u64 = 1024 * 1024 * 1024;

/// One question: what is asked, and the form that goes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    what: String,
    form: Vec<(String, String)>,
    /// What goes with it and is never written in a file.
    unsaid: Option<Unsaid>,
}

impl Ask {
    pub(crate) fn new(what: &str, form: &[(&str, &str)]) -> Self {
        let form = form
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        Self::of_form(what, form)
    }

    pub(crate) fn of_form(what: &str, form: Vec<(String, String)>) -> Self {
        Self {
            what: what.to_owned(),
            form,
            unsaid: None,
        }
    }

    /// This question, with what must be in no file: handed to the daemon over
    /// the loopback connection once it proved it read the question.
    pub(crate) fn with_unsaid(self, unsaid: Unsaid) -> Self {
        Self {
            unsaid: Some(unsaid),
            ..self
        }
    }

    /// This question, answered by the sentence alone and not by the list the
    /// page would draw.
    pub(crate) fn saying(&self) -> Self {
        let mut next = self.clone();
        next.form.insert(0, ("said".to_owned(), "true".to_owned()));
        next
    }

    /// Whether the desk must not do this here. With the passphrase sealed, what
    /// deletes for good, keeps less, disconnects a machine or changes what a
    /// recovery asks for asks the person
    /// in the system's own window; a program that writes one file in the home
    /// must not get it done without them. With the passphrase in the service's
    /// file, whoever writes in the home can read that too.
    fn is_kept_from_the_desk(&self, home: &Path) -> bool {
        if let Some(job) = self.job() {
            return crate::jobs::needs_the_person(home, job.kind, job.name.as_deref());
        }
        let deletes = matches!(
            self.what.as_str(),
            "trash.purge"
                | "rules.set"
                | "traces.set"
                | "withdraw"
                | "duplicates.remove"
                | "sizes.remove"
                | "photos.trash"
                | "email.set"
                | "email.remove"
                | "private.take"
                | "private.erase"
                | "private.destroy"
        ) || (self.what == "files.change"
            && self
                .form
                .iter()
                .any(|(key, value)| key == "action" && value == "everywhere"))
            || self.words().is_some_and(crate::terminal::needs_the_person);
        deletes && crate::setup::unlock::needs_the_person(home)
    }

    /// Whether this may change what the loop looks at. The looks an open page
    /// asks for every few seconds do not, nor the questions asked before a
    /// change (`*.asks`): each would make the loop read the whole account
    /// again, and on a phone wait for the round to end.
    pub(crate) fn changes(&self) -> bool {
        if let Some(job) = self.job() {
            return job.changes();
        }
        if let Some(words) = self.words() {
            return crate::terminal::changes(words);
        }
        match self.what.split_once('.') {
            Some((_, act)) => act != "asks",
            None => matches!(self.what.as_str(), "keep" | "withdraw"),
        }
    }

    /// Whether this may change the configuration: one at a time.
    fn sets(&self) -> bool {
        self.what.contains(".save")
            || matches!(&*self.what, "keep" | "peers.change")
            || self.words().is_some_and(crate::terminal::sets)
    }

    /// The words of a command typed in a terminal ([`crate::terminal`]).
    fn words(&self) -> Option<&str> {
        self.field("words").filter(|_| self.what == "terminal")
    }

    /// A file command, asked here at once rather than between two rounds.
    pub(crate) fn of_job(kind: Kind, path: &Path, name: Option<&str>) -> Option<Self> {
        let mut form = vec![("kind", kind.name()), ("path", path.to_str()?)];
        form.extend(name.map(|name| ("name", name)));
        kind.is_file_command().then(|| Self::new("file", &form))
    }

    fn job(&self) -> Option<Job> {
        let kind = Kind::parse(self.field("kind")?)?;
        (self.what == "file" && kind.is_file_command()).then_some(Job {
            id: 0,
            kind,
            path: crate::jobs::check_path(Path::new(self.field("path")?)).ok()?,
            name: self.field("name").map(str::to_owned),
        })
    }

    pub(crate) fn waits(&self) -> Duration {
        match self.what.as_str() {
            "file" | "terminal" | "private.put" | "private.take" | "private.back" => TERMINAL_WAITS,
            _ => ANSWERS,
        }
    }

    fn to_json(&self) -> Value {
        json!({ "what": self.what, "form": self.form, "unsaid": self.unsaid.is_some() })
    }

    /// The words of a search are in no file either: one may be the password of
    /// a hidden folder.
    fn quietly(&self) -> Self {
        let mut next = self.clone();
        if next.unsaid.is_none()
            && let Some(at) = next.form.iter().position(|(key, _)| key == FIND)
        {
            let (_, words) = next.form.remove(at);
            next.unsaid = Some(Unsaid::new(&json!({ FIND: words })));
        }
        next
    }

    /// What the file of this question says.
    #[cfg(test)]
    pub(crate) fn written_for_tests(&self) -> String {
        self.quietly().to_json().to_string()
    }

    /// [`Self::quietly`], once heard.
    fn hearing(&mut self, unsaid: Unsaid) {
        match unsaid.value()[FIND].as_str() {
            Some(words) => self.form.push((FIND.to_owned(), words.to_owned())),
            None => self.unsaid = Some(unsaid),
        }
    }

    fn from_json(value: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        Some(Self {
            what: text(&value["what"])?,
            form: value["form"]
                .as_array()?
                .iter()
                .map(|pair| Some((text(&pair[0])?, text(&pair[1])?)))
                .collect::<Option<_>>()?,
            unsaid: None,
        })
    }
}

/// How the living daemon of this version stands towards questions, as it says
/// in its home. An older one says nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stance {
    /// It opens its store (minutes, after a computer lost its power), or
    /// works on it closed: a conversion, a move to another disk.
    Starting,
    /// It answers.
    Answering,
}

fn stance(home: &Path) -> Option<Stance> {
    if !alive(home) {
        return None;
    }
    match std::fs::read_to_string(home.join(STANCE)).ok()?.trim() {
        "answering" => Some(Stance::Answering),
        "starting" => Some(Stance::Starting),
        _ => None,
    }
}

/// A daemon's word that it lives, from its start to its end however it ends:
/// a lock the system lets go of with the process. The store's own lock says
/// less, since the daemon works with its store closed at times.
pub(crate) struct Presence {
    _lock: std::fs::File,
    stance: PathBuf,
}

impl Presence {
    /// `None` when another daemon has it: that one's word stands.
    pub(crate) fn take(home: &Path) -> Option<Self> {
        let lock = std::fs::File::create(home.join(ALIVE)).ok()?;
        // A look (`alive`) holds it for an instant.
        let mut tries = 0;
        while FileExt::try_lock(&lock).is_err() {
            tries += 1;
            if tries > 20 {
                return None;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let stance = home.join(STANCE);
        let _ = std::fs::write(&stance, "starting\n");
        Some(Self {
            _lock: lock,
            stance,
        })
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.stance);
    }
}

/// What `ask` shows, for a command: by the daemon while one holds the store.
///
/// # Errors
///
/// If it is refused, or the store cannot be opened.
pub(crate) fn shown(home: &Path, asked: &Ask) -> crate::error::Result<Value> {
    shown_on(home, &mut None, asked)
}

/// [`shown`], for a command that asks several times: the store it had to open
/// stays open in `opened`.
pub(crate) fn shown_on(
    home: &Path,
    opened: &mut Option<Node>,
    asked: &Ask,
) -> crate::error::Result<Value> {
    let by_daemon = if opened.is_none() {
        ask(home, asked)
    } else {
        None
    };
    let answered = match (by_daemon, opened) {
        (Some(answer), _) => answer,
        (None, Some(node)) => asked.on(node),
        (None, none) => asked.on(none.insert(crate::opening::open(home)?)),
    };
    let text = answered.map_err(|failure| crate::error::CliError::Usage(failure.message()))?;
    serde_json::from_str(&text).map_err(|error| crate::error::CliError::Usage(error.to_string()))
}

/// Whether a daemon of this version lives on `home`, its store open or not.
pub(crate) fn alive(home: &Path) -> bool {
    std::fs::File::open(home.join(ALIVE)).is_ok_and(|lock| {
        matches!(
            FileExt::try_lock_shared(&lock),
            Err(TryLockError::WouldBlock)
        )
    })
}

fn held(home: &Path) -> bool {
    itsanas_store::Store::is_locked(Node::store_path(home))
}

/// Why the daemon of `home` must not be ended now: it reads its data, and
/// ended it would begin again. Waits for it a while first; `None` when
/// nothing starts there.
pub(crate) fn must_wait(home: &Path) -> Option<Failure> {
    let until = Instant::now() + PATIENCE;
    while stance(home) == Some(Stance::Starting) {
        if Instant::now() >= until {
            return Some(Failure::Usage(
                "ITSaNAS is starting on this machine and checks its data first: try again in a minute"
                    .to_owned(),
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

/// A word nobody who did not read the file can say.
fn word() -> Option<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().fold(String::new(), |mut text, byte| {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// [`ask`], for a question the versions before this one do not know: `None`
/// too when the daemon is one of those.
pub(crate) fn ask_known(home: &Path, what: &Ask) -> Option<Answer> {
    ask(home, what)
        .filter(|answer| !matches!(answer, Err(Failure::Usage(why)) if why.as_str() == UNKNOWN))
}

/// Whether the daemon of `home` reads its data and answers nobody yet.
pub(crate) fn starts(home: &Path) -> bool {
    stance(home) == Some(Stance::Starting)
}

/// Ask the daemon that holds the store of `home`. `None` when there is none,
/// or none that does this: nothing was done, and the caller opens the store
/// itself.
pub(crate) fn ask(home: &Path, what: &Ask) -> Option<Answer> {
    if let Some(starting) = must_wait(home) {
        return Some(Err(starting));
    }
    if !held(home) || what.is_kept_from_the_desk(home) {
        return None;
    }
    let answers = stance(home) == Some(Stance::Answering);
    match reach(home, what, if answers { PATIENCE } else { COMES }) {
        Some(stream) => Some(listen(stream)),
        // One that answers and did not come is busy, not deaf: ended for
        // this, it would lose its round.
        None if answers && held(home) => Some(Err(Failure::Usage(
            "ITSaNAS is busy on this machine: try again in a moment".to_owned(),
        ))),
        None => None,
    }
}

/// Leave the question and wait for the daemon to come and carry it out.
fn reach(home: &Path, what: &Ask, patience: Duration) -> Option<BufReader<TcpStream>> {
    let what = &what.quietly();
    // The file holds one question, of this program or another. Let go of once
    // the daemon has taken it, so a long answer holds up no other; and of this
    // home alone, so a daemon that is deaf holds up no question to another's.
    let turn = std::fs::File::create(home.join(TURN)).ok()?;
    let until = Instant::now() + patience;
    while FileExt::try_lock(&turn).is_err() {
        if Instant::now() >= until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    listener.set_nonblocking(true).ok()?;
    let said = word()?;
    let question = json!({
        "port": listener.local_addr().ok()?.port(),
        "word": said,
        "ask": what.to_json(),
    })
    .to_string();
    let (file, staging) = (home.join(DESK), home.join(format!("{DESK}.{said}")));
    let left = std::fs::write(&staging, &question).and_then(|()| std::fs::rename(&staging, &file));
    if left.is_err() {
        let _ = std::fs::remove_file(&staging);
        return None;
    }
    let until = Instant::now() + patience;
    while Instant::now() < until {
        let Ok((stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        // Anything on this computer can connect; only what read the file
        // knows the word.
        if let Some(stream) = hear(stream, &said, what) {
            return Some(stream);
        }
    }
    // Nobody came: the question is taken back, unless another's took its place.
    if std::fs::read_to_string(&file).is_ok_and(|text| text == question) {
        let _ = std::fs::remove_file(&file);
    }
    None
}

/// Whether what connected knows the word; if so it is told to go on, and from
/// here the question is the daemon's to do, and no one else's.
fn hear(mut stream: TcpStream, said: &str, what: &Ask) -> Option<BufReader<TcpStream>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    let read = reader.by_ref().take(64).read_line(&mut first);
    read.ok().filter(|_| first.trim_end() == said)?;
    // On the handle that reads: Windows keeps a wait by handle, not by socket,
    // and an answer that took two seconds was "still being done".
    let reads = reader.get_ref();
    reads.set_read_timeout(Some(what.waits())).ok()?;
    stream.write_all(b"go\n").ok()?;
    if let Some(unsaid) = &what.unsaid {
        unsaid.send(&mut stream).ok()?;
    }
    Some(reader)
}

fn listen(reader: BufReader<TcpStream>) -> Answer {
    let mut answer = String::new();
    match reader.take(MAX_ANSWER).read_to_string(&mut answer) {
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            return Err(Failure::Usage(STILL.to_owned()));
        }
        Ok(read) if read as u64 == MAX_ANSWER => {
            return Err(Failure::Usage(
                "the answer is too long to be shown: ask for one folder, or for fewer files"
                    .to_owned(),
            ));
        }
        _ => {}
    }
    let parsed: Value = serde_json::from_str(&answer).unwrap_or_default();
    match (parsed["ok"].as_str(), parsed["refused"].as_str()) {
        (Some(done), _) => Ok(done.to_owned()),
        (None, Some(why)) => Err(Failure::Usage(why.to_owned())),
        (None, None) => Err(Failure::Usage(
            "the background service stopped before it answered: look again in a moment".to_owned(),
        )),
    }
}

/// The daemon's side, beside its rounds until `shutdown`: answer what is
/// asked, each question on a thread of its own, and between two looks do what
/// `between` says (a stop asked during a round). A change of configuration is
/// kept in its file, then `reload` has the run start again on it.
pub(crate) fn serve(
    node: &Node,
    shutdown: &AtomicBool,
    between: impl Fn(),
    reload: impl Fn() + Sync,
) {
    // A question asked while the run started again is still there and its
    // asker still waits; one whose asker is gone is dropped by `reply`.
    let _ = std::fs::write(node.home.join(STANCE), "answering\n");
    let one_change = Mutex::new(());
    std::thread::scope(|scope| {
        let mut asked: Option<Instant> = None;
        let mut tended = tended::Tended::default();
        while !shutdown.load(Ordering::SeqCst) {
            between();
            if tended.look(node, &one_change) {
                reload();
            }
            if let Some(question) = take(&node.home) {
                asked = Some(Instant::now());
                let (reload, one_change) = (&reload, &one_change);
                scope.spawn(move || {
                    if reply(node, &question, one_change) == Some(true) {
                        reload();
                    }
                });
            }
            let more = asked.is_some_and(|at| at.elapsed() < MORE_COMES);
            std::thread::sleep(if more { LOOK_AGAIN } else { LOOK });
        }
    });
    // Back in a moment if it starts again; gone with its `Presence` if not.
    let _ = std::fs::write(node.home.join(STANCE), "starting\n");
}

fn take(home: &Path) -> Option<Value> {
    let claimed = home.join(format!("{DESK}.taken"));
    std::fs::rename(home.join(DESK), &claimed).ok()?;
    let mut text = String::new();
    let read = std::fs::File::open(&claimed)
        .and_then(|file| file.take(MAX_QUESTION).read_to_string(&mut text));
    let _ = std::fs::remove_file(&claimed);
    read.ok()?;
    serde_json::from_str(&text).ok()
}

/// Answer one question; whether the run must start again for it, `None` when its
/// asker was gone and nothing was done.
fn reply(node: &Node, question: &Value, one_change: &Mutex<()>) -> Option<bool> {
    let port = u16::try_from(question["port"].as_u64()?).ok()?;
    let mut ask = Ask::from_json(&question["ask"])?;
    if ask.is_kept_from_the_desk(&node.home) {
        return None;
    }
    let mut stream =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(1))
            .ok()?;
    let short = Some(Duration::from_secs(5));
    stream.set_read_timeout(short).ok()?;
    stream.set_write_timeout(short).ok()?;
    stream
        .write_all(format!("{}\n", question["word"].as_str()?).as_bytes())
        .ok()?;
    let mut go = [0u8; 3];
    stream.read_exact(&mut go).ok()?;
    if &go != b"go\n" {
        return None;
    }
    if question["ask"]["unsaid"].as_bool() == Some(true) {
        ask.hearing(Unsaid::heard(&mut stream)?);
    }
    if let Some(job) = ask.job() {
        crate::jobs::clear_old(&node.home, job.path.as_path());
    }
    let (said, changed) = match carry_out(node, &ask, one_change) {
        Ok((done, changed)) => (json!({ "ok": done }), changed),
        Err(why) => (json!({ "refused": why.message() }), false),
    };
    if is_gone(&stream)
        && let Some(job) = ask.job()
    {
        crate::jobs::clear_ours(&node.home, &job.path);
    }
    let _ = stream.write_all(said.to_string().as_bytes());
    Some(changed)
}

/// Whether the asker closed its end: it was interrupted, and reads nothing.
fn is_gone(stream: &TcpStream) -> bool {
    let closed = stream.set_nonblocking(true).is_ok()
        && match stream.peek(&mut [0]) {
            Ok(read) => read == 0,
            Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
        };
    let _ = stream.set_nonblocking(false);
    closed
}

/// Answer `ask` on the daemon's node and keep the configuration it changed;
/// whether the run must start again on it. One change at a time, each starting from the file the one
/// before it kept; a look waits for none.
fn carry_out(node: &Node, ask: &Ask, one_change: &Mutex<()>) -> Result<(String, bool), Failure> {
    let _one = ask
        .sets()
        .then(|| one_change.lock().unwrap_or_else(PoisonError::into_inner));
    let path = Node::config_path(&node.home);
    let before = Config::load(&path)?;
    let mut config = before.clone();
    let done = ask.answer(node, &mut config);
    if ask.changes() {
        // Whatever it answered: a delete of two files may have done one.
        crate::daemon::note_asked(node);
    }
    let done = done?;
    if config == before {
        return Ok((done, false));
    }
    config.save(&path)?;
    // Read from its file at each daily look: no run starts again for it.
    let updates_alone = Config {
        updates: before.updates,
        ..config
    } == before;
    Ok((done, !updates_alone))
}

/// `what`, asked with no detail, carried out on `node`.
#[cfg(test)]
pub(crate) fn carry_out_for_tests(node: &Node, what: &str) -> Result<(String, bool), Failure> {
    carry_out(node, &Ask::new(what, &[]), &Mutex::new(()))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    const PASS: &str = "a passphrase for a test";

    fn node() -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) = Node::create(&dir.path().join("me"), PASS, "camille").expect("create");
        (dir, node)
    }

    fn living(node: &Node) -> Presence {
        Presence::take(&node.home).expect("the lock")
    }

    /// Wait for the daemon's thread to say it answers, as it does a moment
    /// after it starts.
    fn until_it_answers(home: &Path) {
        while stance(home) != Some(Stance::Answering) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The first word has two seconds to come, and on Windows the answer had no
    /// more: what took longer was said to be still being done. Sabotage: set
    /// the longer wait on the handle that writes.
    #[test]
    fn red_team_an_answer_longer_to_come_than_the_first_word_is_heard() {
        let door = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let address = door.local_addr().expect("address");
        let daemon = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).expect("connect");
            stream.write_all(b"word\n").expect("word");
            let mut go = [0; 3];
            stream.read_exact(&mut go).expect("go");
            std::thread::sleep(Duration::from_millis(2_600));
            stream.write_all(br#"{"ok":"done"}"#).expect("answer");
        });
        let (stream, _) = door.accept().expect("accept");
        let heard = hear(stream, "word", &Ask::new("private", &[])).expect("the word");
        assert_eq!(listen(heard).expect("an answer"), "done");
        daemon.join().expect("the daemon");
    }

    /// The bug of 2026-12-13: a look at the machines ended the daemon in the
    /// middle of a round. The daemon answers, and still holds its store.
    /// Sabotage: answer before the word is heard, or never look at the desk.
    #[test]
    fn red_team_a_look_at_the_machines_does_not_stop_the_daemon() {
        let (_dir, node) = node();
        let _alive = living(&node);
        let home = node.home.clone();
        let me = node.store.device_id().to_string();
        let shutdown = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| serve(&node, &shutdown, || {}, || {}));
            until_it_answers(&home);
            let named = ask(
                &home,
                &Ask::new("name", &[("device", &me), ("name", "  PC  du salon ")]),
            );
            let listed = ask(&home, &Ask::new("places", &[]));
            let stray = "ab".repeat(32);
            let wrong = ask(&home, &Ask::new("places.ask", &[("device", &stray)]));
            let held = held(&home);
            shutdown.store(true, Ordering::SeqCst);
            assert!(held, "the daemon let go of its store to answer");
            assert!(matches!(named, Some(Ok(_))), "no answer to the page");
            let Some(Ok(listed)) = listed else {
                panic!("no list")
            };
            let listed: Value = serde_json::from_str(&listed).expect("JSON");
            assert_eq!(listed["machines"][0]["id"], me.as_str());
            assert_eq!(listed["machines"][0]["name"], "PC du salon");
            assert!(matches!(wrong, Some(Err(_))), "a stranger was asked");
        });
        assert!(!home.join(DESK).exists(), "a question stays on the disk");
    }

    /// A setting saved while the daemon runs is kept at once and the run
    /// starts again on it, the daemon never ended; a refused one changes
    /// nothing. Sabotage: forget to keep the file.
    #[test]
    fn red_team_a_setting_saved_through_the_daemon_is_kept_and_read_again() {
        let (_dir, node) = node();
        let _alive = living(&node);
        let home = node.home.clone();
        let (shutdown, reloads) = (AtomicBool::new(false), AtomicUsize::new(0));
        let reload = || {
            reloads.fetch_add(1, Ordering::SeqCst);
        };
        std::thread::scope(|scope| {
            scope.spawn(|| serve(&node, &shutdown, || {}, reload));
            until_it_answers(&home);
            let add = |address: &str| {
                let form = [("action", "add"), ("address", address)];
                ask(&home, &Ask::new("peers.change", &form))
            };
            let added = [add("nas.example:9797"), add("pi.example:9797")];
            let refused = ask(&home, &Ask::new("keep", &[("gb", "900000")]));
            shutdown.store(true, Ordering::SeqCst);
            assert!(added.iter().all(|done| matches!(done, Some(Ok(_)))));
            assert!(matches!(refused, Some(Err(_))), "a keep nothing earns");
        });
        let kept = Config::load(&Node::config_path(&home)).expect("config");
        assert_eq!(kept.peers, ["nas.example:9797", "pi.example:9797"]);
        assert_eq!(kept.keep_bytes, None);
        assert_eq!(reloads.load(Ordering::SeqCst), 2, "one per change kept");
    }

    /// A daemon still reading its data is not ended for a look, and one that
    /// answers and is slow to come is said busy: ended, it would read it all
    /// again, which is how an account never synced (2026-12-13). A second
    /// daemon refused by the store leaves the first one's word as it was.
    /// Sabotage: open the store when nobody came.
    #[test]
    fn red_team_a_daemon_that_starts_or_is_busy_is_never_ended_for_a_look() {
        let (_dir, node) = node();
        let refused = |word: &str| match ask(&node.home, &Ask::new("places", &[])) {
            Some(Err(why)) => assert!(why.message().contains(word), "{}", why.message()),
            _ => panic!("not refused while it is {word}"),
        };
        let alive = living(&node);
        refused("starting");
        std::fs::write(node.home.join(STANCE), "answering\n").expect("stance");
        assert!(Presence::take(&node.home).is_none(), "two daemons at once");
        refused("busy");
        drop(alive);
        assert_eq!(stance(&node.home), None, "a dead daemon still answers");
    }

    /// With the passphrase sealed, a file written in the home deletes nothing
    /// for good and loosens no rule: only the page does, once the person has
    /// answered the system's window. Sabotage: let the daemon do it.
    #[test]
    fn red_team_a_sealed_account_deletes_nothing_on_a_files_word() {
        let (_dir, node) = node();
        let everywhere = Ask::new("files.change", &[("action", "everywhere"), ("path", "a")]);
        let asks = ["trash.purge", "rules.set", "traces.set", "withdraw"].map(|w| Ask::new(w, &[]));
        assert!(!everywhere.is_kept_from_the_desk(&node.home));
        std::fs::write(node.home.join("passphrase.sealed"), "sealed").expect("seal");
        let typed = json!(["duplicates", "--remove", "all"]).to_string();
        let typed = Ask::new("terminal", &[("words", &typed)]);
        let job = |kind, name| Ask::of_job(kind, &node.home, Some(name)).expect("a question");
        let jobs = [
            job(Kind::Remove { now: true }, "a"),
            job(Kind::Trash, "delete\t--\ta"),
            job(Kind::Trash, "days\t0"),
        ];
        let deletes = asks.iter().chain([&everywhere, &typed]).chain(&jobs);
        for ask in deletes {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
            let port = listener.local_addr().expect("address").port();
            let question = json!({ "port": port, "word": "w", "ask": ask.to_json() });
            assert_eq!(reply(&node, &question, &Mutex::new(())), None);
            listener.set_nonblocking(true).expect("nonblocking");
            assert!(listener.accept().is_err(), "{} was taken up", ask.what);
        }
        assert!(!Ask::new("places", &[]).is_kept_from_the_desk(&node.home));
    }

    /// A list longer than 64 MiB, of a very large account, comes whole. Sabotage:
    /// read no more than that.
    #[test]
    fn red_team_a_very_long_answer_is_read_whole() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let at = listener.local_addr().expect("address");
        let long = 70 * 1024 * 1024;
        let answers = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(at).expect("connect");
            let said = json!({ "ok": "a".repeat(long) }).to_string();
            stream.write_all(said.as_bytes()).expect("written");
        });
        let (stream, _) = listener.accept().expect("accept");
        let heard = listen(BufReader::new(stream));
        answers.join().expect("answered");
        assert_eq!(heard.map(|text| text.len()).ok(), Some(long));
    }

    /// A daemon that does not come holds up no question to another home's.
    /// Sabotage: one turn for every home.
    #[test]
    fn red_team_a_deaf_daemon_holds_up_no_question_to_another_home() {
        let ((_a, late), (_b, node)) = (node(), node());
        let (deaf, home) = (late.home.clone(), node.home.clone());
        std::thread::scope(|scope| {
            let nobody = scope.spawn(|| reach(&deaf, &Ask::new("places", &[]), PATIENCE * 5));
            while !deaf.join(DESK).exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            let mine = scope.spawn(|| reach(&home, &Ask::new("places", &[]), PATIENCE).is_some());
            let question = loop {
                if let Some(question) = take(&home) {
                    break question;
                }
                assert!(!nobody.is_finished(), "it waited for the other home");
                std::thread::sleep(Duration::from_millis(5));
            };
            // Taken back before its turn ends, if that one gave up first.
            let waits = take(&deaf).expect("it waited for the other home");
            reply(&node, &question, &Mutex::new(()));
            reply(&late, &waits, &Mutex::new(()));
            assert!(mine.join().expect("asker") && nobody.join().expect("late").is_some());
        });
    }

    /// Another program's question waits: this one is left after it, and not in
    /// its place. Sabotage: take no turn.
    #[test]
    fn red_team_a_question_never_takes_the_place_of_another_programs() {
        let (_dir, node) = node();
        let home = node.home.clone();
        let other = std::fs::File::create(home.join(TURN)).expect("a lock");
        FileExt::try_lock(&other).expect("its turn");
        std::fs::write(home.join(DESK), "a question of another program").expect("left");
        std::thread::scope(|scope| {
            let mine = scope.spawn(|| reach(&home, &Ask::new("places", &[]), PATIENCE).is_some());
            std::thread::sleep(Duration::from_millis(300));
            let there = std::fs::read_to_string(home.join(DESK)).expect("read");
            assert_eq!(there, "a question of another program");
            assert!(take(&home).is_none(), "that is no question");
            drop(other);
            let until = Instant::now() + PATIENCE;
            let question = loop {
                if let Some(question) = take(&home) {
                    break question;
                }
                assert!(Instant::now() < until, "it was never asked");
                std::thread::sleep(Duration::from_millis(10));
            };
            reply(&node, &question, &Mutex::new(()));
            assert!(mine.join().expect("asker"));
        });
    }

    /// A terminal interrupted while the daemon reads a file for it: what the
    /// daemon wrote in clear does not stay in the home, nor what one gone for
    /// hours left. A file the person named stays. Sabotage: remove nothing.
    #[test]
    fn red_team_nothing_in_clear_stays_for_a_terminal_that_is_gone() {
        let (dir, node) = node();
        node.store.write_file("a.txt", b"private").expect("write");
        let old = node.home.join(format!("{}-1", crate::jobs::JOB_INPUT));
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3 * 60 * 60);
        let left = std::fs::File::create(&old).expect("left");
        left.set_modified(long_ago).expect("an old file");
        let ours = node.home.join(format!("{}-2", crate::jobs::JOB_OUTPUT));
        let named = dir.path().join("a copy.txt");
        let asked = |path: &Path, stays: bool| {
            if !stays {
                let _ = std::fs::remove_file(path);
                drop(crate::jobs::private_file(path).expect("made by its terminal"));
            }
            let ask = Ask::of_job(Kind::Get, path, Some("a.txt")).expect("a question");
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
            let port = listener.local_addr().expect("address").port();
            let question = json!({ "port": port, "word": "w", "ask": ask.to_json() });
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let (stream, _) = listener.accept().expect("accept");
                    drop(hear(stream, "w", &Ask::new("places", &[])));
                });
                reply(&node, &question, &Mutex::new(()));
            });
            path.exists()
        };
        // A terminal that hangs up once the file is read was there to take it:
        // asked again until one is gone in time.
        assert!((0..50).any(|_| !asked(&ours, false)), "{}", ours.display());
        assert!(asked(&named, true), "{}", named.display());
        assert_eq!(std::fs::read(&named).expect("read"), b"private");
        assert!(!old.exists(), "what an earlier one left is still there");
    }

    /// A second setting saved while the run starts again for the first waits
    /// for it and is kept: thrown away, its page waited half a minute to say
    /// the machine was busy (2026-12-13). Sabotage: clear the desk as it opens.
    #[test]
    fn red_team_a_question_asked_while_the_run_starts_again_is_answered() {
        let (_dir, node) = node();
        let _alive = living(&node);
        let home = node.home.clone();
        let shutdown = AtomicBool::new(false);
        // What the run before left as it ended.
        std::fs::write(home.join(STANCE), "answering\n").expect("stance");
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| ask(&home, &Ask::new("places", &[])));
            while !home.join(DESK).exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            scope.spawn(|| serve(&node, &shutdown, || {}, || {}));
            let answer = asked.join().expect("asker");
            shutdown.store(true, Ordering::SeqCst);
            assert!(matches!(answer, Some(Ok(_))), "the question was lost");
        });
    }

    /// With no daemon that answers this way nothing is done and the caller
    /// goes on by itself; a question whose asker gave up is not carried out
    /// later. Sabotage: answer before the asker says go.
    #[test]
    fn red_team_a_question_its_asker_gave_up_on_is_never_carried_out() {
        let (_dir, node) = node();
        assert!(
            ask(&node.home, &Ask::new("places", &[])).is_none(),
            "an answer from nobody"
        );
        assert!(!node.home.join(DESK).exists(), "the question was left");
        let me = node.store.device_id();
        // An asker that hangs up without a word once the daemon came.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let name = Ask::new("name", &[("device", &me.to_string()), ("name", "Other")]);
        let question = json!({
            "port": listener.local_addr().expect("address").port(),
            "word": "w",
            "ask": name.to_json(),
        });
        std::thread::scope(|scope| {
            scope.spawn(|| drop(listener.accept()));
            assert_eq!(reply(&node, &question, &Mutex::new(())), None);
        });
        assert_eq!(node.machine_name(&me), me.short(), "done for nobody");
    }

    /// What connects without the word of the file is no daemon: its answer
    /// is not shown. Sabotage: take the first that connects.
    #[test]
    fn red_team_an_answer_without_the_word_is_not_believed() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let address = listener.local_addr().expect("address");
        let forger = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).expect("connect");
            let _ = stream.write_all(b"guess\n{\"ok\":\"{}\"}");
        });
        let (stream, _) = listener.accept().expect("accept");
        assert!(
            hear(stream, "the word", &Ask::new("places", &[])).is_none(),
            "a forger was believed"
        );
        forger.join().expect("forger");
    }
}
