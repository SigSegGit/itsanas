//! When to sync, and how much of it.
//!
//! # Why this is a crate and not a corner of the Android app
//!
//! A laptop tethered to a phone should not upload forty gigabytes either. The
//! question "is this connection expensive, and is this a good moment" is not an
//! Android question; Android is simply the platform that forces you to answer
//! it. Answering it once, in testable Rust, means every shell gets the same
//! behaviour and the reasoning sits somewhere it can be argued with.
//!
//! It depends on nothing — not on the store, not on the network layer, not on a
//! platform crate. It is a decision table with an argument attached to every
//! row.
//!
//! # The distinction that matters is metered, not Wi-Fi
//!
//! The obvious rule is "Wi-Fi means free, mobile data means expensive". It is
//! wrong in both directions and both are common: a phone's own hotspot is
//! Wi-Fi and is charged by the gigabyte, while plenty of mobile plans are
//! unlimited. Android exposes the right question directly
//! (`NET_CAPABILITY_NOT_METERED`), macOS and Windows both expose it too, and
//! guessing from the interface type instead is how a sync tool ends up costing
//! somebody fifty euros.
//!
//! # Metadata and content are separate purchases
//!
//! The insight that makes a phone pleasant rather than frightening. Learning
//! *what* files exist means fetching signed log segments: kilobytes. Fetching
//! the files themselves is megabytes or gigabytes.
//!
//! So on an expensive connection this does the cheap half automatically and
//! leaves the expensive half to a deliberate act. That is the shape of the
//! behaviour people already expect from Drive and Dropbox, arrived at from the
//! cost rather than copied.
//!
//! Both halves are built. Fetching the segments makes the *next* content round
//! instant, lets this device relay work onwards, and — through
//! `itsanas_store::catalogue`, which derives the account's whole file list from
//! those segments — makes every file appear in a listing marked as not
//! downloaded. `itsanas get` fetches one. That is "everything is listed, tap one
//! to download it", and [`keeping`] is what decides which ones a device short of
//! room holds without being asked.

#![forbid(unsafe_code)]

pub mod keeping;

use core::time::Duration;

/// How much a connection costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    /// Nothing reachable. Local discovery may still find machines on the same
    /// network, but there is no route off it.
    None,
    /// Charged by the gigabyte, or capped. Mobile data, and a tethered hotspot.
    Metered,
    /// Home or office Wi-Fi, or ethernet.
    Unmetered,
}

/// What the battery allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// Below the point where the system starts refusing background work.
    Low,
    /// On battery, above the floor and at or below [`RESERVE_PERCENT`], or
    /// [`RESERVE_SPAN`] points above the floor when that is higher: the
    /// degraded mode, where hosting answers for what it holds and takes in
    /// nothing new.
    Reserve,
    /// Running on battery, with room.
    OnBattery,
    /// Plugged in. The moment to do anything expensive.
    Charging,
}

/// Whether a person is looking at the application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    /// Open and on screen. Somebody is waiting, and no background limits apply.
    Foreground,
    /// Not on screen. Every platform restricts what may happen here, and the
    /// restrictions tighten with each release.
    Background,
    /// Nobody is watching, and nothing is restricting either.
    ///
    /// A service: the Pi in the cupboard, the VM on the Freebox, `itsanas
    /// daemon` under systemd. It looks like [`Attention::Background`] and is
    /// not, and conflating the two is how this crate would have given a
    /// permanently-powered machine on ethernet a phone's background interval.
    ///
    /// That interval is not a considered choice about ethernet. It is the
    /// smallest number that survives Android's Doze and iOS's background
    /// budget. A machine subject to neither should not inherit it: in a
    /// household where the Pi is the always-on node, it is the difference
    /// between an edit reaching the other laptop in five minutes and in a
    /// quarter of an hour, or two hours as it once was.
    ///
    /// What this does **not** buy is permission to spend money. On a metered
    /// connection an unattended service behaves exactly like a background app,
    /// because the constraint there is the data plan and a data plan does not
    /// care what kind of process you are.
    Unattended,
}

impl Network {
    /// Every variant.
    ///
    /// The totality test walks this rather than a list written out at the call
    /// site. A list at the call site is one somebody forgets: `Unattended` was
    /// added to [`Attention`] and the test that claims to check "every
    /// combination" went on checking the two it already knew, silently. Adding
    /// a variant now fails to compile here, which is the only kind of reminder
    /// that works.
    pub const ALL: [Self; 3] = [Self::None, Self::Metered, Self::Unmetered];
}

impl Power {
    /// Every variant. See [`Network::ALL`].
    pub const ALL: [Self; 4] = [Self::Low, Self::Reserve, Self::OnBattery, Self::Charging];
}

impl Attention {
    /// Every variant. See [`Network::ALL`].
    pub const ALL: [Self; 3] = [Self::Foreground, Self::Background, Self::Unattended];
}

/// Everything the decision depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conditions {
    /// What the connection costs.
    pub network: Network,
    /// What the battery allows.
    pub power: Power,
    /// Whether somebody is looking.
    pub attention: Attention,
}

/// What a member has asked for, overriding the defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Fetch and send file *contents* over a metered connection.
    ///
    /// Off by default, and that default is the whole point: a tool that
    /// silently spent somebody's data allowance would be uninstalled once and
    /// remembered for years. Listing files still happens — it costs kilobytes.
    pub content_on_metered: bool,

    /// Do anything at all while the application is not on screen.
    ///
    /// On by default, because a sync tool that only works while you watch it is
    /// not a sync tool. Off is for somebody who wants it strictly manual.
    pub background: bool,

    /// Offer this machine to the network. The same switch on every platform:
    /// off, it is a personal device, on, a storage machine. Off forgets nothing
    /// (the space offered is kept) and deletes nothing ([`hosting`]).
    pub contribute: bool,

    /// Battery percentage at or below which this machine counts as
    /// [`Power::Low`] ([`Power::of`]).
    pub battery_floor_percent: u8,

    /// How often the loop runs a round while charging on a free connection.
    pub every_charging: Duration,

    /// How often it does otherwise: on battery it hosts at this pace, and
    /// answers only in its reserve.
    pub every_on_battery: Duration,

    /// Bytes hosting may move over a metered connection per
    /// [`Settings::metered_period`]. Zero by default, so a data plan is never
    /// spent on somebody else's copies unless its owner says so.
    pub metered_allowance: u64,

    /// What [`Settings::metered_allowance`] is counted over.
    pub metered_period: Period,

    /// The round pace the person chose on this machine's slider; `None` is
    /// auto, the policy's own. A choice sets the pace on a free link and
    /// charging hosting; it never beats a guard: a metered link stays once a
    /// day, a low battery every [`LOW_BATTERY`] at least.
    pub every: Option<Duration>,
}

impl Settings {
    /// The defaults, usable in a constant.
    pub const DEFAULT: Self = Self {
        content_on_metered: false,
        background: true,
        contribute: true,
        battery_floor_percent: 15,
        every_charging: SERVICE,
        every_on_battery: HOSTING_ON_BATTERY,
        metered_allowance: 0,
        metered_period: Period::Month,
        every: None,
    };
}

impl Default for Settings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What a metered allowance is counted over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    Hour,
    Day,
    Week,
    Month,
}

impl Period {
    /// Every variant. See [`Network::ALL`].
    pub const ALL: [Self; 4] = [Self::Hour, Self::Day, Self::Week, Self::Month];

    /// Its name in a configuration file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    /// The period a configuration file names.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|period| period.name() == name)
    }

    /// Its length. A month is thirty days: an allowance starts when it is first
    /// spent, not on the first of a calendar this crate does not read.
    #[must_use]
    pub const fn seconds(self) -> u64 {
        match self {
            Self::Hour => 3_600,
            Self::Day => 86_400,
            Self::Week => 7 * 86_400,
            Self::Month => 30 * 86_400,
        }
    }
}

/// Battery percentage at or below which a machine on battery hosts in degraded
/// mode ([`Power::Reserve`]): it answers audits and takes in nothing new.
/// Nicolas, 2026-12-07 (PHONE-LIBRARY.md, decision 1): a phone hosts on battery
/// down to 20%.
pub const RESERVE_PERCENT: u8 = 20;

/// The narrowest reserve above the owner's floor: an owner who raised the
/// floor to 40 still gets a degraded mode before it, up to 45.
pub const RESERVE_SPAN: u8 = 5;

impl Power {
    /// The state a shell reads off its battery, against the owner's floor.
    /// Charging is never low: the battery is the one thing it is not spending.
    /// The reserve reaches [`RESERVE_PERCENT`], and never less than
    /// [`RESERVE_SPAN`] points above the floor.
    #[must_use]
    pub const fn of(percent: u8, charging: bool, floor: u8) -> Self {
        if charging {
            Self::Charging
        } else if percent <= floor {
            Self::Low
        } else if percent <= reserve_top(floor) {
            Self::Reserve
        } else {
            Self::OnBattery
        }
    }
}

/// Points a battery reading must climb past an edge before the state it
/// left is given up: a reading wavering 20/21 % stopped and restarted the
/// hosting loop at every tick (red team of 2026-12-09).
pub const POWER_HYSTERESIS: u8 = 2;

impl Power {
    /// [`Power::of`], held at `previous` while the reading sits within
    /// [`POWER_HYSTERESIS`] points above the edge it crossed. Going down is at
    /// once: a battery that falls is spending, and the state below protects
    /// it. Plugging in or out is at once too.
    #[must_use]
    pub const fn settled(previous: Option<Self>, percent: u8, charging: bool, floor: u8) -> Self {
        let now = Self::of(percent, charging, floor);
        let edge = match (previous, now) {
            (Some(Self::Low), Self::Reserve | Self::OnBattery) => floor,
            (Some(Self::Reserve), Self::OnBattery) => reserve_top(floor),
            _ => return now,
        };
        if percent <= edge.saturating_add(POWER_HYSTERESIS) {
            match previous {
                Some(held) => held,
                None => now,
            }
        } else {
            now
        }
    }
}

const fn reserve_top(floor: u8) -> u8 {
    let above = floor.saturating_add(RESERVE_SPAN);
    if above > RESERVE_PERCENT {
        above
    } else {
        RESERVE_PERCENT
    }
}

/// What the hosting loop may do right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostWork {
    /// The loop does not run: no listener, no park, nothing answered. A machine
    /// away is not a failed audit, and is not counted as present either.
    Nothing,
    /// It runs and answers what it is asked about what it holds, and takes in
    /// nothing new.
    AnswersOnly,
    /// It runs and takes in up to what this machine offers.
    Everything,
}

/// What a machine knows of itself that decides [`hosting`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostFacts {
    /// It holds other members' data. Switched off, it keeps answering for that
    /// data until they have other copies: the network never deletes on one
    /// side's say-so.
    pub still_holding: bool,
    /// Bytes hosting moved over a metered link this period, each way counted.
    pub metered_used: u64,
}

/// [`plan`]'s answer for hosting: whether the same loop as a desktop's runs,
/// and how much it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostPlan {
    pub work: HostWork,
    pub every: Option<Duration>,
    pub because: &'static str,
}

/// Decide what hosting does. Total, like [`plan`]; attention plays no part, since
/// somebody looking at a phone is no reason to spend its battery on a stranger.
///
/// A metered link never takes in: the bound is read between rounds, and a chunk
/// already coming would overshoot it.
#[must_use]
pub fn hosting(conditions: Conditions, settings: Settings, facts: HostFacts) -> HostPlan {
    let nothing = |because| HostPlan {
        work: HostWork::Nothing,
        every: None,
        because,
    };
    let answers = |because| HostPlan {
        work: HostWork::AnswersOnly,
        every: Some(settings.every_on_battery),
        because,
    };
    if !settings.contribute && !facts.still_holding {
        return nothing("contributing to the network is switched off");
    }
    if conditions.network == Network::None {
        return nothing("no network");
    }
    if conditions.power == Power::Low {
        return nothing("battery is low");
    }
    if conditions.network == Network::Metered {
        return if settings.metered_allowance == 0 {
            nothing("this connection is metered, and hosting over one is not allowed")
        } else if facts.metered_used >= settings.metered_allowance {
            nothing("this connection is metered, and its allowance is spent")
        } else {
            answers("metered connection, within its allowance: answering only")
        };
    }
    if !settings.contribute {
        return answers("switched off: answering for what it holds until others have copies");
    }
    match conditions.power {
        Power::Charging => HostPlan {
            work: HostWork::Everything,
            every: Some(settings.every.unwrap_or(settings.every_charging)),
            because: "charging, on an unmetered connection",
        },
        Power::OnBattery => HostPlan {
            work: HostWork::Everything,
            every: Some(settings.every_on_battery),
            because: "on battery above its reserve, on an unmetered connection",
        },
        Power::Reserve | Power::Low => {
            answers("battery in its reserve: answering for what it holds only")
        }
    }
}

/// How much of a sync to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    /// Do not connect.
    Nothing,
    /// Exchange log segments and heads. Kilobytes.
    ///
    /// Enough to know that work is waiting, to relay it onwards, to make the
    /// next content round resume rather than restart, and to *show* the files:
    /// `itsanas_store::catalogue` derives the listing from exactly these
    /// segments, marking what this device has not downloaded.
    Metadata,
    /// Metadata and file contents. Megabytes to gigabytes.
    Everything,
}

impl Scope {
    /// Whether this scope moves file contents.
    #[must_use]
    pub const fn moves_content(self) -> bool {
        matches!(self, Self::Everything)
    }

    /// Whether this scope connects at all.
    #[must_use]
    pub const fn connects(self) -> bool {
        !matches!(self, Self::Nothing)
    }
}

/// What to do now, how often, and a sentence explaining it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// How much to move.
    pub scope: Scope,
    /// How often to repeat, or `None` for only when asked.
    pub every: Option<Duration>,
    /// Why, in words a person can read.
    ///
    /// Shown in the application. "Waiting for Wi-Fi" is the difference between
    /// a tool that seems broken and one that is plainly waiting for something,
    /// and it costs one field.
    pub because: &'static str,
}

/// How often to sync while somebody is watching, on a connection that is free.
///
/// Short enough to feel immediate without being a busy loop. No background
/// restriction applies here — the application is on screen — so the only limit
/// is politeness towards the battery and the peers.
pub const WATCHING: Duration = Duration::from_secs(30);

/// How often to sync in the background on a connection that is free, unless
/// the person chose otherwise ([`Settings::every`]).
///
/// A quarter of an hour: the floor every mobile platform imposes on periodic
/// background work, so the phone's job runs a round each time it is woken
/// (Nicolas, 2026-12-09; it was two hours).
pub const BACKGROUND_FREE: Duration = Duration::from_secs(15 * 60);

/// How often a machine below its battery floor checks for changes, unwatched,
/// whatever pace was chosen: the list costs kilobytes, the radio does not.
pub const LOW_BATTERY: Duration = Duration::from_secs(2 * 60 * 60);

/// How often a machine on battery above its reserve hosts
/// ([`Settings::every_on_battery`]): two hours, the pace hosting had before
/// [`BACKGROUND_FREE`] became a quarter of an hour.
pub const HOSTING_ON_BATTERY: Duration = Duration::from_secs(2 * 60 * 60);

/// How often to check the file list in the background on an expensive
/// connection.
///
/// Once a day, metadata only. Enough that the file list is never badly stale;
/// small enough that a month of it is not measurable on any data plan.
pub const BACKGROUND_METERED: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a machine of the account may go unheard before the others say
/// so: thirty hours. A phone on mobile data rounds once a day
/// ([`BACKGROUND_METERED`]), and a day would cry wolf over a phone doing
/// exactly what it was told; past thirty hours what it wrote since is on it
/// alone. Desktops and phones read the same number.
pub const SILENT_AFTER: Duration = Duration::from_secs(30 * 60 * 60);

/// How often an unattended service syncs on a connection that is free.
///
/// Five minutes. A machine that is plugged in and unrestricted has no reason to
/// wait as long as a backgrounded phone, and the number is chosen so that somebody who edits a file
/// on the laptop finds it on the Pi before they have finished wondering whether
/// it worked.
///
/// It is not shorter because each round is a TLS handshake and a have/missing
/// exchange per peer, and a household of four machines polling every thirty
/// seconds would spend more time greeting each other than syncing.
pub const SERVICE: Duration = Duration::from_secs(5 * 60);

/// Decide what to do.
///
/// Total: every combination of conditions produces a plan, and the plan always
/// carries a reason. There is no "unknown" state and nothing falls through to a
/// default, because a sync tool that silently does nothing is the failure this
/// whole crate exists to make impossible.
#[must_use]
pub fn plan(conditions: Conditions, settings: Settings) -> Plan {
    // Nothing reachable. Local discovery may still be finding machines on this
    // network, and that costs nothing and is handled elsewhere.
    if conditions.network == Network::None {
        return Plan {
            scope: Scope::Nothing,
            every: None,
            because: "no network",
        };
    }

    let watching = conditions.attention == Attention::Foreground;
    let service = conditions.attention == Attention::Unattended;

    // A person who opened the application is waiting, and they can see the
    // battery indicator themselves. Refusing to work while somebody watches is
    // how a tool gets a reputation for being broken.
    //
    // Below the floor, unwatched, it checks for changes only, and slowly: the
    // list costs kilobytes, and a phone that stops outright says nothing of an
    // edit made elsewhere until it is charged (Nicolas, 2026-11-11). A service
    // is not exempt; hosting stops either way (`hosting`).
    if !watching && conditions.power == Power::Low {
        // On a metered link too, the slower guard holds: once a day.
        let floor = guard(conditions).unwrap_or(LOW_BATTERY);
        return Plan {
            scope: Scope::Metadata,
            every: Some(settings.every.map_or(floor, |chosen| chosen.max(floor))),
            because: "battery is low — checking for changes only",
        };
    }

    // The background switch is the mobile application's "don't work unless I'm
    // looking". Starting a daemon *is* the deliberate act that switch exists to
    // require, so it does not also have to be granted.
    if !watching && !service && !settings.background {
        return Plan {
            scope: Scope::Nothing,
            every: None,
            because: "background syncing is switched off",
        };
    }

    let metered = conditions.network == Network::Metered;
    let content_allowed = !metered || settings.content_on_metered;

    let chosen = settings.every;
    // The person's pace on a free link; a guard's when it is slower.
    let free = |own: Duration| chosen.unwrap_or(own);
    let metered_pace = Some(chosen.map_or(BACKGROUND_METERED, |c| c.max(BACKGROUND_METERED)));
    let watching_pace = Some(chosen.map_or(WATCHING, |c| c.min(WATCHING)));
    let mine =
        |own: &'static str, theirs: &'static str| if chosen.is_some() { theirs } else { own };

    match (watching, metered) {
        // Watching, connection is free: as close to live as it gets, and no
        // choice slows a person who is waiting.
        (true, false) => Plan {
            scope: Scope::Everything,
            every: watching_pace,
            because: "open, on an unmetered connection",
        },

        // Watching, connection costs money. The list stays current for
        // kilobytes; a file downloads when it is asked for. Unless the member
        // has said they do not mind, in which case they do not mind.
        (true, true) if !content_allowed => Plan {
            scope: Scope::Metadata,
            every: watching_pace,
            because: "open, but this connection is metered — tap a file to download it",
        },
        (true, true) => Plan {
            scope: Scope::Everything,
            every: watching_pace,
            because: "open, and you have allowed downloads over metered connections",
        },

        // A service on a free connection: the fast beat. No platform is
        // restricting it and nobody is paying by the gigabyte, so the only
        // reason to wait is politeness towards the peers.
        (false, false) if service => Plan {
            scope: Scope::Everything,
            every: Some(free(SERVICE)),
            because: mine(
                "running as a service on an unmetered connection",
                "running as a service on an unmetered connection, at the pace you chose",
            ),
        },

        // Background, connection is free. Charging is the moment to do the
        // expensive thing, but not doing it on battery would mean a phone that
        // never syncs unless plugged in, which is not what anybody wants.
        (false, false) => Plan {
            scope: Scope::Everything,
            every: Some(free(BACKGROUND_FREE)),
            because: match (conditions.power == Power::Charging, chosen.is_some()) {
                (true, false) => "charging, on an unmetered connection",
                (true, true) => "charging, on an unmetered connection, at the pace you chose",
                (false, false) => "on an unmetered connection",
                (false, true) => "on an unmetered connection, at the pace you chose",
            },
        },

        // Background, connection costs money. Once a day, list only, whatever
        // pace was chosen. This is the row that decides whether somebody
        // trusts the application on their phone, so it is the most
        // conservative one here.
        (false, true) if !content_allowed => Plan {
            scope: Scope::Metadata,
            every: metered_pace,
            because: "metered connection — checking for changes only, once a day",
        },
        (false, true) => Plan {
            scope: Scope::Everything,
            every: metered_pace,
            because: "metered connection, and you have allowed downloads over it",
        },
    }
}

/// The pace a guard holds, unwatched, that no chosen pace beats: once a day
/// on a metered link ([`BACKGROUND_METERED`]), else every two hours below
/// the battery floor ([`LOW_BATTERY`]). `None` when nothing guards: watched,
/// or on a free link above the floor. What [`plan`] holds its rows to, and
/// what a loop that runs at a choice of its own holds that choice to.
#[must_use]
pub fn guard(conditions: Conditions) -> Option<Duration> {
    if conditions.attention == Attention::Foreground {
        None
    } else if conditions.network == Network::Metered {
        Some(BACKGROUND_METERED)
    } else if conditions.power == Power::Low {
        Some(LOW_BATTERY)
    } else {
        None
    }
}

/// Whether a member's explicit "sync now" should be honoured.
///
/// Almost always yes. A button that does nothing is worse than no button: it
/// teaches people the application is broken. The single exception is having no
/// network, where there is nothing to honour.
///
/// Note what is *not* an exception. A low battery does not block a deliberate
/// act, and neither does a metered connection: somebody who presses the button
/// on mobile data has decided, and second-guessing them is not this crate's
/// job.
#[must_use]
pub fn asked_for_it(conditions: Conditions) -> Plan {
    if conditions.network == Network::None {
        return Plan {
            scope: Scope::Nothing,
            every: None,
            because: "no network",
        };
    }
    Plan {
        scope: Scope::Everything,
        every: None,
        because: "you asked",
    }
}

#[cfg(test)]
mod tests;
