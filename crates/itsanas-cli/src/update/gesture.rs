//! One press for an update: where it stands, kept in every home of this
//! machine, and what a person reads of it in the page and by the clock.
//!
//! `itsanas update` does the work, apart from whatever asked for it, and
//! notes each step in [`STATE_FILE`]: the page, the three trays and another
//! terminal read the same note. While it works the note is written again
//! every two seconds with what has arrived, so one left standing says that
//! the update itself was ended half way ([`State::settled`]).
//!
//! The words are here once, in the three languages of the interface: the
//! page and the trays draw them.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::Duration,
};

use itsanas_release::Version;
use serde_json::{Value, json};

use crate::news::{self, Standing};

/// In a node's home: the step the last update asked for on this machine is at.
pub(crate) const STATE_FILE: &str = "update-state";

/// In a node's home: held by the one update at work on this machine.
const LOCK_FILE: &str = "update-lock";

/// How often the note is written again while the update works.
const TICK: Duration = Duration::from_secs(2);

/// A step not written again for this long, in seconds: whatever was doing it
/// is gone.
const LOST_AFTER: u64 = 60;

/// How long an ending is worth showing, in seconds: a success, then a failure.
const ENDED_FOR: u64 = 10 * 60;
const FAILED_FOR: u64 = 24 * 3600;

/// Why an update did not end. Each says what happened, that nothing was lost,
/// and what to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trouble {
    Network,
    Room,
    Rights,
    /// This program replaces itself never: it was not installed from a release.
    Source,
    /// Installed, and a node of this machine did not come back on it.
    Asleep,
    /// The update was ended half way: the computer slept or was turned off.
    Lost,
    Other,
}

impl Trouble {
    const ALL: [(Self, &'static str); 7] = [
        (Self::Network, "network"),
        (Self::Room, "room"),
        (Self::Rights, "rights"),
        (Self::Source, "source"),
        (Self::Asleep, "asleep"),
        (Self::Lost, "lost"),
        (Self::Other, "other"),
    ];

    /// Read off what `check` and `install` answered.
    pub(crate) fn of(said: &str) -> Self {
        let has = |part: &str| said.contains(part);
        if has(super::NO_ROOM) || has("curl: (23)") {
            Self::Room
        } else if has(super::NOT_WRITABLE) {
            Self::Rights
        } else if has("not installed from a release") {
            Self::Source
        } else if has("the network was cut")
            || has("could not check for an update")
            || (has("could not download") && !has("could not run curl"))
        {
            Self::Network
        } else {
            Self::Other
        }
    }
}

/// Where an update stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Looking,
    Downloading,
    Restarting,
    Done,
    /// Nothing newer.
    Latest,
    Failed(Trouble),
}

/// A step, the version it is about, and when it was last written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct State {
    pub(crate) step: Step,
    pub(crate) version: Option<Version>,
    at: u64,
    /// How much of the download is here.
    percent: Option<u64>,
    /// The line is down, and the step goes on when it is back.
    waiting: bool,
}

impl State {
    const fn new(step: Step, version: Option<Version>, at: u64) -> Self {
        Self {
            step,
            version,
            at,
            percent: None,
            waiting: false,
        }
    }

    /// `step`, noted by nobody.
    pub(crate) fn now(step: Step) -> Self {
        Self::new(step, None, itsanas_discover::now_unix())
    }

    const fn working(&self) -> bool {
        matches!(
            self.step,
            Step::Looking | Step::Downloading | Step::Restarting
        )
    }

    fn to_json(self) -> Value {
        let (step, trouble) = match self.step {
            Step::Looking => ("looking", None),
            Step::Downloading => ("downloading", None),
            Step::Restarting => ("restarting", None),
            Step::Done => ("done", None),
            Step::Latest => ("latest", None),
            Step::Failed(why) => (
                "failed",
                Trouble::ALL
                    .iter()
                    .find(|(known, _)| *known == why)
                    .map(|(_, name)| *name),
            ),
        };
        json!({
            "step": step,
            "trouble": trouble,
            "version": self.version.map(|version| version.to_string()),
            "at": self.at,
            "percent": self.percent,
            "waiting": self.waiting,
        })
    }

    fn of_json(value: &Value) -> Option<Self> {
        let step = match value["step"].as_str()? {
            "looking" => Step::Looking,
            "downloading" => Step::Downloading,
            "restarting" => Step::Restarting,
            "done" => Step::Done,
            "latest" => Step::Latest,
            "failed" => Step::Failed(
                Trouble::ALL
                    .iter()
                    .find(|(_, name)| Some(*name) == value["trouble"].as_str())
                    .map_or(Trouble::Other, |(known, _)| *known),
            ),
            _ => return None,
        };
        Some(Self {
            step,
            version: value["version"]
                .as_str()
                .and_then(|text| Version::parse(text).ok()),
            at: value["at"].as_u64()?,
            percent: value["percent"].as_u64().map(|percent| percent.min(100)),
            waiting: value["waiting"] == true,
        })
    }

    /// What this note means at `now` on a machine whose program is `running`:
    /// a step nobody writes any more ended with the program that did it. If
    /// the version it was bringing is the one that reads this, it is in place;
    /// an ending is forgotten after a while. A note from a clock ahead of this
    /// one says nothing.
    fn settled(self, now: u64, running: Version) -> Option<Self> {
        let age = now.checked_sub(self.at)?;
        let arrived = self.version.is_some_and(|version| version <= running);
        let (step, holds) = match self.step {
            _ if self.working() && age <= LOST_AFTER => (self.step, LOST_AFTER),
            _ if self.working() && arrived => (Step::Done, ENDED_FOR),
            _ if self.working() => (Step::Failed(Trouble::Lost), FAILED_FOR),
            Step::Failed(why) if arrived && why != Trouble::Asleep => return None,
            Step::Failed(_) if self.version.is_some() => (self.step, FAILED_FOR),
            _ => (self.step, ENDED_FOR),
        };
        (age <= holds).then_some(Self { step, ..self })
    }

    /// What a person reads, in English, French and Chinese.
    pub(crate) fn said(&self) -> [String; 3] {
        let name = self.version.map_or_else(
            || "ITSaNAS".to_owned(),
            |version| format!("ITSaNAS {version}"),
        );
        let texts = match self.step {
            _ if self.waiting && self.working() => [
                "No connection right now. The update goes on by itself when it is back.",
                "Pas de connexion pour l’instant. La mise à jour continuera d’elle-même à son retour.",
                "目前没有网络连接。网络恢复后，更新会自动继续。",
            ],
            Step::Looking => [
                "Looking for a new version…",
                "Recherche d’une nouvelle version…",
                "正在查找新版本…",
            ],
            Step::Downloading => [
                "Downloading {name}… You can go on working.",
                "Téléchargement de {name}… Vous pouvez continuer à travailler.",
                "正在下载 {name}…您可以继续使用电脑。",
            ],
            Step::Restarting => [
                "{name} is in place and starts again. This takes a minute or two.",
                "{name} est en place et redémarre. Cela prend une minute ou deux.",
                "{name} 已就位，正在重新启动，大约需要一两分钟。",
            ],
            Step::Done => [
                "{name} is installed and running. Your files have not moved.",
                "{name} est installé et fonctionne. Vos fichiers n’ont pas bougé.",
                "{name} 已安装并正在运行。您的文件没有变动。",
            ],
            Step::Latest => [
                "You already have the newest version.",
                "Vous avez déjà la version la plus récente.",
                "您已经是最新版本。",
            ],
            Step::Failed(why) => why.said(),
        };
        let mut said = texts.map(|text| text.replace("{name}", &name));
        if let (Step::Downloading, Some(percent)) = (self.step, self.percent) {
            for text in &mut said {
                let _ = write!(text, " {percent} %");
            }
        }
        said
    }
}

impl Trouble {
    const fn said(self) -> [&'static str; 3] {
        match self {
            Self::Network => [
                "The connection was cut before the update arrived. Nothing was changed and nothing was lost. Try again when the connection is back.",
                "La connexion a été coupée avant la fin du téléchargement. Rien n’a changé et rien n’est perdu. Réessayez quand la connexion sera revenue.",
                "更新下载完之前网络中断了。没有任何改动，也没有丢失任何内容。网络恢复后请重试。",
            ],
            Self::Room => [
                "There is not enough free space on this computer for the update. Nothing was changed and nothing was lost. Free some space, then try again.",
                "Il n’y a pas assez de place libre sur cet ordinateur pour la mise à jour. Rien n’a changé et rien n’est perdu. Libérez un peu de place, puis réessayez.",
                "此电脑的可用空间不足，无法更新。没有任何改动，也没有丢失任何内容。请腾出一些空间后重试。",
            ],
            Self::Rights => [
                "ITSaNAS was installed here by another account of this computer, which has to install the update. Nothing was changed and nothing was lost.",
                "ITSaNAS a été installé ici par un autre compte de cet ordinateur : c’est à lui d’installer la mise à jour. Rien n’a changé et rien n’est perdu.",
                "此处的 ITSaNAS 由本电脑的另一个账户安装，需要由该账户安装更新。没有任何改动，也没有丢失任何内容。",
            ],
            Self::Source => [
                "This copy of ITSaNAS was built on this computer, so it does not update by itself. Nothing was changed.",
                "Cette copie d’ITSaNAS a été fabriquée sur cet ordinateur : elle ne se met pas à jour toute seule. Rien n’a changé.",
                "这个 ITSaNAS 是在本电脑上编译的，不会自动更新。没有任何改动。",
            ],
            Self::Asleep => [
                "The update is installed, but ITSaNAS did not start again by itself. Nothing was lost. Restart this computer, or try again.",
                "La mise à jour est installée, mais ITSaNAS n’a pas redémarré tout seul. Rien n’est perdu. Redémarrez cet ordinateur, ou réessayez.",
                "更新已安装，但 ITSaNAS 没有自动重新启动。没有丢失任何内容。请重启电脑，或重试。",
            ],
            Self::Lost => [
                "The update was interrupted, perhaps because this computer slept or was turned off. Nothing was lost. Try again.",
                "La mise à jour a été interrompue, peut-être par la mise en veille ou l’arrêt de cet ordinateur. Rien n’est perdu. Réessayez.",
                "更新被中断了，可能是因为电脑休眠或关机。没有丢失任何内容。请重试。",
            ],
            Self::Other => [
                "The update could not be checked or put in place, so it was set aside. The version you had goes on working and nothing was lost. Try again later.",
                "La mise à jour n’a pas pu être vérifiée ou mise en place : elle a été écartée. La version que vous aviez continue de fonctionner et rien n’est perdu. Réessayez plus tard.",
                "更新无法通过检查或无法安装，因此没有采用。原来的版本继续运行，没有丢失任何内容。请稍后重试。",
            ],
        }
    }
}

/// The last step noted in `home`, as it reads at `now`.
pub(crate) fn state(home: &Path, now: u64) -> Option<State> {
    let text = std::fs::read_to_string(home.join(STATE_FILE)).ok()?;
    State::of_json(&serde_json::from_str(&text).ok()?)?.settled(now, Version::running())
}

/// The daemon of `home` starts: a note saying it did not start again on this
/// version is over. It told a person to restart a computer that was fine, for a
/// day after a start that only took long.
pub(crate) fn awake(home: &Path) {
    let asleep = std::fs::read_to_string(home.join(STATE_FILE))
        .ok()
        .and_then(|text| State::of_json(&serde_json::from_str(&text).ok()?))
        .is_some_and(|state| {
            state.step == Step::Failed(Trouble::Asleep)
                && state.version.is_some_and(|to| to <= Version::running())
        });
    if asleep {
        let _ = std::fs::remove_file(home.join(STATE_FILE));
    }
}

fn write(homes: &[PathBuf], state: State) {
    for home in homes {
        // What is only shown: a note not kept shows the step before.
        let text = state.to_json().to_string();
        let _ = crate::home_files::replace_quick(home, STATE_FILE, text);
    }
}

/// The step under way, and the file that is arriving with its whole size.
type Noted = (State, Option<(PathBuf, u64)>);

/// An update at work, noted in every home until it is dropped.
pub(crate) struct Progress {
    homes: Vec<PathBuf>,
    now: Arc<Mutex<Noted>>,
    ticker: Option<(mpsc::Sender<()>, std::thread::JoinHandle<()>)>,
}

impl Progress {
    /// Begin to note, looking for a release first.
    pub(crate) fn start(homes: Vec<PathBuf>) -> Self {
        let state = State::new(Step::Looking, None, itsanas_discover::now_unix());
        write(&homes, state);
        let now = Arc::new(Mutex::new(Noted::from((state, None))));
        let (stop, stopped) = mpsc::channel();
        let ticker = std::thread::spawn({
            let (homes, now) = (homes.clone(), Arc::clone(&now));
            move || {
                while stopped.recv_timeout(TICK) == Err(mpsc::RecvTimeoutError::Timeout) {
                    let mut held = now.lock().unwrap_or_else(PoisonError::into_inner);
                    held.0.at = itsanas_discover::now_unix();
                    held.0.percent = held.1.as_ref().and_then(|(file, whole)| {
                        let here = std::fs::metadata(file).ok()?.len();
                        Some((here.saturating_mul(100) / (*whole).max(1)).min(100))
                    });
                    write(&homes, held.0);
                }
            }
        });
        Self {
            homes,
            now,
            ticker: Some((stop, ticker)),
        }
    }

    /// `file` is coming, `size` bytes of it.
    pub(crate) fn downloading(&self, version: Version, file: PathBuf, size: u64) {
        self.set(Step::Downloading, Some(version), Some((file, size)));
    }

    /// The line is down, or back.
    pub(crate) fn waiting(&self, down: bool) {
        let mut held = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if held.0.waiting != down {
            held.0.waiting = down;
            write(&self.homes, held.0);
        }
    }

    /// `version` is in place of the program.
    pub(crate) fn restarting(&self, version: Version) {
        self.set(Step::Restarting, Some(version), None);
    }

    fn set(&self, step: Step, version: Option<Version>, file: Option<(PathBuf, u64)>) {
        let mut held = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        let state = State::new(
            step,
            version.or(held.0.version),
            itsanas_discover::now_unix(),
        );
        *held = (state, file);
        write(&self.homes, state);
    }

    /// The last word, which stays; what it says to a person.
    pub(crate) fn end(mut self, step: Step) -> State {
        self.halt();
        self.set(step, None, None);
        self.now.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    fn halt(&mut self) {
        if let Some((stop, ticker)) = self.ticker.take() {
            drop(stop);
            let _ = ticker.join();
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.halt();
    }
}

/// Every node of this machine: one program serves them all.
pub(crate) fn homes() -> Vec<PathBuf> {
    crate::config::node_homes(&crate::config::user_home())
        .into_iter()
        .map(|(_, home)| home)
        .collect()
}

/// The one update of this machine, held while what it returns is; `Err` while
/// another is at work. Two at once wrote one download over the other, and the
/// first could put half of the second's in place.
pub(crate) fn alone(homes: &[PathBuf]) -> std::result::Result<Option<std::fs::File>, ()> {
    let Some(file) = homes
        .first()
        .and_then(|home| std::fs::File::create(home.join(LOCK_FILE)).ok())
    else {
        return Ok(None);
    };
    match fs4::FileExt::try_lock(&file) {
        Err(fs4::TryLockError::WouldBlock) => Err(()),
        // A disk that knows no locks: nothing better is known there.
        _ => Ok(Some(file)),
    }
}

/// What the page draws (`/api/update`): the version ready to install, the
/// step under way or how the last one ended, and whether to offer it again.
pub(crate) fn to_json(home: &Path, now: u64) -> Value {
    let state = state(home, now);
    let ready = super::notice_version(home);
    let failed = state.is_some_and(|state| matches!(state.step, Step::Failed(_)));
    let [en, fr, zh] = state.map(|state| state.said()).unwrap_or_default();
    json!({
        "ready": ready.map(|version| version.to_string()),
        "working": state.is_some_and(|state| state.working()),
        "done": state.is_some_and(|state| state.step == Step::Done),
        "again": failed,
        "said": state.map(|_| json!({ "en": en, "fr": fr, "zh": zh })),
    })
}

/// The language a tray speaks here: the one chosen in the page, else the
/// system's it was started with, else English. An index of [`news::LANGUAGES`].
pub(crate) fn language(home: Option<&Path>, asked: Option<&str>) -> usize {
    let known = |word: &str| news::LANGUAGES.iter().position(|known| *known == word);
    home.and_then(crate::setup::web::saved_language)
        .and_then(known)
        .or_else(|| known(&asked?.get(..2)?.to_ascii_lowercase()))
        .unwrap_or(0)
}

/// What a tray draws, one thing a line: what kind of entry it is and the
/// version, its text in the menu, the notification to show when it first
/// appears, and for `ready` what to say once it is chosen.
///
/// - `ready V`: a press installs it;
/// - `busy V`: it is being installed;
/// - `fresh V`, `updated V`: what is new, not told yet, or told and not read.
///
/// Nothing when there is nothing to say.
pub(crate) fn brief(home: &Path, now: u64, lang: usize) -> String {
    let state = state(home, now);
    if let Some(state) = state.filter(State::working) {
        return format!("busy\n{}\n", state.said()[lang]);
    }
    let failed = state.filter(|state| matches!(state.step, Step::Failed(_)));
    let ready = super::notice_version(home).or_else(|| failed?.version);
    if let Some(version) = ready {
        let menu = if failed.is_some() {
            [
                "Try again: install ITSaNAS {v}",
                "Réessayer : installer ITSaNAS {v}",
                "重试：安装 ITSaNAS {v}",
            ]
        } else {
            [
                "ITSaNAS {v} is ready: install it",
                "ITSaNAS {v} est prêt : l’installer",
                "ITSaNAS {v} 已就绪：立即安装",
            ]
        }[lang];
        let notice = [
            "ITSaNAS {v} is ready. Choose it in this icon’s menu: it takes a minute or two, and your files stay where they are.",
            "ITSaNAS {v} est prêt. Choisissez-le dans le menu de cette icône : cela prend une minute ou deux, et vos fichiers restent où ils sont.",
            "ITSaNAS {v} 已就绪。请在此图标的菜单中选择它：只需一两分钟，您的文件不会变动。",
        ][lang];
        let started = [
            "ITSaNAS is updating. You can go on working: it says when it is done.",
            "ITSaNAS se met à jour. Vous pouvez continuer à travailler : il vous dira quand c’est fini.",
            "ITSaNAS 正在更新。您可以继续使用电脑，完成后会通知您。",
        ][lang];
        return format!("ready {version}\n{menu}\n{notice}\n{started}\n")
            .replace("{v}", &version.to_string());
    }
    let running = Version::running();
    let word = match news::standing(home, running) {
        Standing::Seen => return String::new(),
        Standing::Told => "updated",
        Standing::Fresh => "fresh",
    };
    let menu = [
        "What’s new in ITSaNAS",
        "Les nouveautés d’ITSaNAS",
        "ITSaNAS 的新功能",
    ][lang];
    let notice = [
        "ITSaNAS was updated and is running. What is new is in this icon’s menu.",
        "ITSaNAS a été mis à jour et fonctionne. Les nouveautés sont dans le menu de cette icône.",
        "ITSaNAS 已更新并正在运行。新功能请见此图标的菜单。",
    ][lang];
    format!("{word} {running}\n{menu}\n{notice}\n")
}

#[cfg(test)]
mod tests;
