//! The decision tables, every row argued.

use super::*;

fn at(network: Network, power: Power, attention: Attention) -> Conditions {
    Conditions {
        network,
        power,
        attention,
    }
}

#[test]
fn nothing_is_moved_over_a_metered_connection_unless_it_was_asked_for() {
    // The rule people actually care about. A tool that quietly spent a
    // data allowance is uninstalled once and remembered for years, and no
    // amount of correctness elsewhere buys that back.
    for power in [Power::Low, Power::OnBattery, Power::Charging] {
        for attention in [Attention::Foreground, Attention::Background] {
            let plan = plan(at(Network::Metered, power, attention), Settings::default());
            assert!(
                !plan.scope.moves_content(),
                "content moved over a metered connection: {power:?} {attention:?} -> {plan:?}"
            );
        }
    }
}

/// Every combination gives a plan with its sentence, and the three things
/// that must never happen do not: a battery at its floor or a data plan with
/// no allowance spent on hosting, or anything taken in over a metered link.
/// Sabotage: drop the `Power::Low` row, or the allowance rows of `hosting`.
#[test]
fn red_team_hosting_never_spends_a_low_battery_or_an_unallowed_data_plan() {
    let allowances = [0, 1 << 20];
    for network in Network::ALL {
        for power in Power::ALL {
            for attention in Attention::ALL {
                for contribute in [false, true] {
                    for still_holding in [false, true] {
                        for metered_allowance in allowances {
                            for metered_used in [0, 1 << 20] {
                                for metered_period in Period::ALL {
                                    let settings = Settings {
                                        contribute,
                                        metered_allowance,
                                        metered_period,
                                        ..Settings::default()
                                    };
                                    let facts = HostFacts {
                                        still_holding,
                                        metered_used,
                                    };
                                    let got =
                                        hosting(at(network, power, attention), settings, facts);
                                    let case = format!(
                                        "{network:?} {power:?} {attention:?} {settings:?} \
                                         {facts:?} -> {got:?}"
                                    );
                                    assert!(!got.because.is_empty(), "no reason: {case}");
                                    assert_eq!(
                                        got.every.is_none(),
                                        got.work == HostWork::Nothing,
                                        "a running loop needs a pace: {case}"
                                    );
                                    if power == Power::Low || network == Network::None {
                                        assert_eq!(
                                            got.work,
                                            HostWork::Nothing,
                                            "ran on an empty battery or no network: {case}"
                                        );
                                    }
                                    if network == Network::Metered {
                                        assert_ne!(
                                            got.work,
                                            HostWork::Everything,
                                            "took in chunks on somebody's data plan: {case}"
                                        );
                                        if metered_used >= metered_allowance {
                                            assert_eq!(
                                                got.work,
                                                HostWork::Nothing,
                                                "spent a data plan past its allowance: {case}"
                                            );
                                        }
                                    }
                                    if !contribute {
                                        assert_ne!(
                                            got.work,
                                            HostWork::Everything,
                                            "took in new data while switched off: {case}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Switched off, a machine that holds other members' copies still answers
/// for them on a free connection, or its owner would be judged to have lost
/// them; holding nothing, it is simply a personal device. Sabotage: move
/// the `!settings.contribute` row above the facts, or drop it.
#[test]
fn red_team_switching_off_keeps_answering_for_what_it_holds() {
    let wifi = at(Network::Unmetered, Power::Charging, Attention::Background);
    let off = Settings {
        contribute: false,
        ..Settings::default()
    };
    let holding = HostFacts {
        still_holding: true,
        metered_used: 0,
    };
    assert_eq!(
        hosting(wifi, off, holding).work,
        HostWork::AnswersOnly,
        "switching off stopped answering: owners lose the copy with no word to them"
    );
    assert_eq!(
        hosting(wifi, off, HostFacts::default()).work,
        HostWork::Nothing,
        "a personal device kept a listener open for nobody"
    );
}

/// A phone hosts on battery (PHONE-LIBRARY.md, decision 1): charging or on
/// battery above the reserve it takes in, in the reserve it only answers.
/// Sabotage: the `Power::Reserve` row of `hosting` removed, or `OnBattery`
/// back to answering only.
#[test]
fn a_phone_on_battery_takes_in_and_its_reserve_only_answers() {
    let facts = HostFacts::default();
    let charging = at(Network::Unmetered, Power::Charging, Attention::Background);
    let battery = at(Network::Unmetered, Power::OnBattery, Attention::Background);
    let reserve = at(Network::Unmetered, Power::Reserve, Attention::Background);
    let settings = Settings::default();
    assert_eq!(
        hosting(charging, settings, facts).work,
        HostWork::Everything
    );
    assert_eq!(
        hosting(battery, settings, facts).work,
        HostWork::Everything,
        "a phone on battery above its reserve refused new data"
    );
    let degraded = hosting(reserve, settings, facts);
    assert_eq!(degraded.work, HostWork::AnswersOnly);
    assert!(degraded.because.contains("reserve"), "{degraded:?}");
    // Two different things to tell a person: not allowed, and spent.
    let data = at(Network::Metered, Power::OnBattery, Attention::Background);
    assert!(
        hosting(data, settings, facts)
            .because
            .contains("not allowed"),
        "a plan that never allowed hosting was said to have spent its allowance"
    );
}

#[test]
fn the_floor_decides_low_the_reserve_follows_and_charging_never_is() {
    assert_eq!(Power::of(15, false, 15), Power::Low);
    assert_eq!(Power::of(16, false, 15), Power::Reserve);
    assert_eq!(Power::of(RESERVE_PERCENT, false, 15), Power::Reserve);
    assert_eq!(Power::of(RESERVE_PERCENT + 1, false, 15), Power::OnBattery);
    assert_eq!(Power::of(30, false, 40), Power::Low);
    assert_eq!(
        Power::of(41, false, 40),
        Power::Reserve,
        "a raised floor keeps a reserve"
    );
    assert_eq!(Power::of(45, false, 40), Power::Reserve);
    assert_eq!(Power::of(46, false, 40), Power::OnBattery);
    assert_eq!(Power::of(5, true, 15), Power::Charging);
}

#[test]
fn the_file_list_still_arrives_on_a_metered_connection() {
    // Refusing everything would be safe and useless: the phone would show
    // a stale list, which is indistinguishable from a broken application.
    // Log segments are kilobytes.
    let plan = plan(
        at(Network::Metered, Power::OnBattery, Attention::Foreground),
        Settings::default(),
    );
    assert_eq!(plan.scope, Scope::Metadata);
    assert!(plan.every.is_some());
}

#[test]
fn allowing_metered_downloads_actually_allows_them() {
    // A setting that does nothing is worse than no setting.
    let settings = Settings {
        content_on_metered: true,
        ..Settings::default()
    };
    for attention in [Attention::Foreground, Attention::Background] {
        let plan = plan(at(Network::Metered, Power::OnBattery, attention), settings);
        assert_eq!(plan.scope, Scope::Everything, "{attention:?}");
    }
}

#[test]
fn an_open_application_on_free_wifi_syncs_almost_live() {
    let plan = plan(
        at(Network::Unmetered, Power::OnBattery, Attention::Foreground),
        Settings::default(),
    );
    assert_eq!(plan.scope, Scope::Everything);
    assert_eq!(plan.every, Some(WATCHING));
}

#[test]
fn red_team_a_low_battery_slows_background_work_to_changes_and_never_stops_a_person() {
    // Somebody who opened the application is waiting and can see their own
    // battery indicator. Refusing to work while they watch is how a tool
    // gets a reputation for being broken. Unwatched, below the floor, it
    // lists changes now and then and moves no content.
    // Sabotage: the low row back to `Scope::Nothing`, or to `Everything`.
    let background = plan(
        at(Network::Unmetered, Power::Low, Attention::Background),
        Settings::default(),
    );
    assert_eq!(
        background.scope,
        Scope::Metadata,
        "below its floor a phone stopped instead of checking for changes"
    );
    assert_eq!(background.every, Some(LOW_BATTERY));

    let foreground = plan(
        at(Network::Unmetered, Power::Low, Attention::Foreground),
        Settings::default(),
    );
    assert!(foreground.scope.connects());
}

#[test]
fn a_service_on_ethernet_does_not_inherit_a_phone_s_interval() {
    // The Pi in the cupboard and the VM on the Freebox are the always-on
    // machines a household syncs through. Two hours is not a considered
    // choice about ethernet; it is the smallest number that survives
    // Android Doze. Applying it to a permanently-powered machine would make
    // an edit on the laptop take up to two hours to reach the other laptop,
    // through a node that was awake the whole time.
    let service = plan(
        at(Network::Unmetered, Power::Charging, Attention::Unattended),
        Settings::default(),
    );
    assert_eq!(service.scope, Scope::Everything);
    assert_eq!(service.every, Some(SERVICE));
    assert!(
        SERVICE < BACKGROUND_FREE,
        "a service waits as long as a backgrounded phone, which is the \
         restriction it does not have"
    );
}

#[test]
fn a_service_on_a_metered_link_is_no_less_careful_than_a_phone() {
    // Being a service buys freedom from the *platform*, not from the data
    // plan. A laptop tethered to a phone, running the daemon, must not
    // start uploading forty gigabytes because it is technically a service.
    let tethered = plan(
        at(Network::Metered, Power::Charging, Attention::Unattended),
        Settings::default(),
    );
    assert_eq!(tethered.scope, Scope::Metadata);
    assert_eq!(tethered.every, Some(BACKGROUND_METERED));
}

#[test]
fn a_service_moves_no_content_when_the_battery_is_nearly_gone() {
    // A laptop running the daemon on three per cent lists changes only,
    // exactly as a backgrounded app would. Nothing about being a service
    // makes the battery bigger.
    let dying = plan(
        at(Network::Unmetered, Power::Low, Attention::Unattended),
        Settings::default(),
    );
    assert_eq!(dying.scope, Scope::Metadata);
}

#[test]
fn switching_background_syncing_off_does_not_stop_a_daemon_somebody_started() {
    // That switch means "do not work unless I am looking at the app".
    // Running `itsanas daemon` is the deliberate act it exists to require,
    // so it does not also have to be granted. A daemon that silently did
    // nothing because of a phone setting would be a support case nobody
    // could diagnose.
    let started = plan(
        at(Network::Unmetered, Power::Charging, Attention::Unattended),
        Settings {
            background: false,
            ..Settings::default()
        },
    );
    assert_eq!(started.scope, Scope::Everything);

    // The same setting still silences a backgrounded application.
    let app = plan(
        at(Network::Unmetered, Power::Charging, Attention::Background),
        Settings {
            background: false,
            ..Settings::default()
        },
    );
    assert_eq!(app.scope, Scope::Nothing);
}

#[test]
fn no_network_means_no_plan_and_no_button() {
    for attention in [Attention::Foreground, Attention::Background] {
        assert_eq!(
            plan(
                at(Network::None, Power::Charging, attention),
                Settings::default()
            )
            .scope,
            Scope::Nothing
        );
    }
    assert_eq!(
        asked_for_it(at(Network::None, Power::Charging, Attention::Foreground)).scope,
        Scope::Nothing
    );
}

#[test]
fn the_button_works_even_when_the_schedule_would_not() {
    // A button that does nothing teaches people the application is broken.
    // Somebody pressing it on mobile data with a flat battery has decided,
    // and second-guessing them is not this crate's job.
    let hostile = at(Network::Metered, Power::Low, Attention::Foreground);
    assert_eq!(plan(hostile, Settings::default()).scope, Scope::Metadata);
    assert_eq!(asked_for_it(hostile).scope, Scope::Everything);
}

#[test]
fn switching_background_syncing_off_leaves_the_foreground_alone() {
    let settings = Settings {
        background: false,
        ..Settings::default()
    };
    assert_eq!(
        plan(
            at(Network::Unmetered, Power::Charging, Attention::Background),
            settings
        )
        .scope,
        Scope::Nothing
    );
    assert!(
        plan(
            at(Network::Unmetered, Power::Charging, Attention::Foreground),
            settings
        )
        .scope
        .connects()
    );
}

#[test]
fn every_combination_produces_a_plan_with_a_reason() {
    // Totality, asserted. A sync tool that silently does nothing in some
    // unconsidered corner is the failure this crate exists to prevent, and
    // "silently" is the operative word: every state has to be explainable
    // to the person looking at it.
    for network in Network::ALL {
        for power in Power::ALL {
            for attention in Attention::ALL {
                for content_on_metered in [false, true] {
                    for background in [false, true] {
                        for every in CHOICES {
                            let plan = plan(
                                at(network, power, attention),
                                Settings {
                                    content_on_metered,
                                    background,
                                    every,
                                    ..Settings::default()
                                },
                            );
                            assert!(
                                !plan.because.is_empty(),
                                "{network:?} {power:?} {attention:?} {every:?} had no reason"
                            );
                            assert_eq!(
                                plan.scope.connects(),
                                plan.every.is_some(),
                                "{network:?} {power:?} {attention:?} {every:?}: a plan that \
                                 connects needs an interval, and one that does not must not \
                                 have one"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn background_intervals_sit_above_every_platform_floor() {
    // Android, iOS and every desktop scheduler refuse periodic background
    // work more often than about a quarter of an hour. An interval below
    // that is not honoured — it is silently stretched, and the application
    // then behaves differently from what this crate says.
    let floor = Duration::from_secs(15 * 60);
    assert!(BACKGROUND_FREE >= floor);
    assert!(BACKGROUND_METERED >= floor);
    assert!(
        WATCHING < floor,
        "the foreground interval is not subject to that floor and should not be padded to it"
    );
}

#[test]
fn a_day_of_metered_checking_is_not_measurable_on_a_data_plan() {
    // The claim made in this module's documentation, checked rather than
    // asserted in prose. One metadata round is a handful of signed log
    // segments; call it 64 KiB to be pessimistic.
    let rounds_per_month = 30 * 24 * 60 * 60 / BACKGROUND_METERED.as_secs();
    let bytes = rounds_per_month * 64 * 1024;
    assert!(
        bytes < 4 * 1024 * 1024,
        "{bytes} bytes a month of background checking on mobile data"
    );
}

/// Auto, the shortest step a person can choose without application mode, and
/// the longest.
const CHOICES: [Option<Duration>; 3] = [
    None,
    Some(Duration::from_secs(60)),
    Some(Duration::from_secs(86_400)),
];

fn chosen(every: u64) -> Settings {
    Settings {
        every: Some(Duration::from_secs(every)),
        ..Settings::default()
    }
}

/// The slider's step is the pace of a backgrounded phone and of a service on
/// a free link, both ways: shorter and longer than the policy's own, and the
/// sentence says the choice set it.
#[test]
fn a_chosen_interval_sets_the_free_background_pace() {
    for attention in [Attention::Background, Attention::Unattended] {
        for every in [60, 600, 6 * 3600] {
            let got = plan(
                at(Network::Unmetered, Power::OnBattery, attention),
                chosen(every),
            );
            assert_eq!(got.scope, Scope::Everything);
            assert_eq!(
                got.every,
                Some(Duration::from_secs(every)),
                "{attention:?}: the chosen {every} s was not the pace"
            );
            assert!(
                got.because.contains("you chose"),
                "{attention:?}: {}",
                got.because
            );
        }
        let auto = plan(
            at(Network::Unmetered, Power::OnBattery, attention),
            Settings::default(),
        );
        assert!(!auto.because.contains("you chose"), "{}", auto.because);
    }
    assert_eq!(BACKGROUND_FREE, Duration::from_secs(15 * 60));
    let charging = hosting(
        at(Network::Unmetered, Power::Charging, Attention::Background),
        chosen(600),
        HostFacts::default(),
    );
    assert_eq!(charging.every, Some(Duration::from_secs(600)));
}

/// On mobile data the background checks once a day whatever the slider says:
/// a one-minute choice made on Wi-Fi must not become a radio woken every
/// minute on a data plan. Sabotage: the metered rows take the choice.
#[test]
fn red_team_a_chosen_interval_never_beats_the_metered_once_a_day() {
    for attention in [Attention::Background, Attention::Unattended] {
        for content_on_metered in [false, true] {
            for every in [60, 3600, 86_400] {
                let settings = Settings {
                    content_on_metered,
                    ..chosen(every)
                };
                let got = plan(at(Network::Metered, Power::OnBattery, attention), settings);
                assert_eq!(
                    got.every,
                    Some(BACKGROUND_METERED),
                    "{attention:?} {content_on_metered}: a chosen {every} s beat once a day"
                );
                assert!(!got.because.contains("you chose"), "{}", got.because);
            }
        }
    }
}

/// Below its floor, unwatched, a machine checks for changes every two hours at
/// most often, whatever pace was chosen; a longer choice is kept. Sabotage:
/// the low-battery row takes the choice.
#[test]
fn red_team_a_chosen_interval_never_beats_a_low_battery() {
    for attention in [Attention::Background, Attention::Unattended] {
        for every in [60, 900] {
            let got = plan(at(Network::Unmetered, Power::Low, attention), chosen(every));
            assert_eq!(got.scope, Scope::Metadata);
            assert_eq!(
                got.every,
                Some(LOW_BATTERY),
                "{attention:?}: a chosen {every} s beat a low battery"
            );
        }
        let longer = plan(
            at(Network::Unmetered, Power::Low, attention),
            chosen(86_400),
        );
        assert_eq!(longer.every, Some(Duration::from_secs(86_400)));
    }
    assert_eq!(LOW_BATTERY, Duration::from_secs(2 * 3600));
}

/// A low battery on a metered link checks once a day, not every two hours:
/// the slower guard holds, and no choice beats it. Sabotage: hold a low
/// battery to its own guard whatever the link.
#[test]
fn red_team_a_low_battery_on_a_metered_link_checks_once_a_day() {
    for attention in [Attention::Background, Attention::Unattended] {
        for settings in [Settings::default(), chosen(60)] {
            let got = plan(at(Network::Metered, Power::Low, attention), settings);
            assert_eq!(got.scope, Scope::Metadata);
            assert_eq!(
                got.every,
                Some(BACKGROUND_METERED),
                "{attention:?} {:?}: a low battery on a metered link checked more than once a day",
                settings.every
            );
        }
        assert_eq!(
            guard(at(Network::Metered, Power::Low, attention)),
            Some(BACKGROUND_METERED)
        );
    }
    assert_eq!(
        guard(at(Network::Metered, Power::Low, Attention::Foreground)),
        None
    );
}

/// Somebody looking at the application is never made to wait for a long
/// choice: the slider is for when nobody watches.
#[test]
fn a_person_watching_is_not_slowed_by_a_long_choice() {
    for network in [Network::Unmetered, Network::Metered] {
        let got = plan(
            at(network, Power::OnBattery, Attention::Foreground),
            chosen(86_400),
        );
        assert_eq!(got.every, Some(WATCHING), "{network:?}");
    }
}

/// Red team of 2026-12-09: a reading wavering 20/21 % stopped and restarted
/// the hosting loop at every tick. Sabotage: `settled` returns `of`.
#[test]
fn red_team_a_battery_wavering_at_the_reserve_edge_keeps_its_state() {
    let floor = 15;
    let mut state = Power::settled(None, RESERVE_PERCENT, false, floor);
    assert_eq!(state, Power::Reserve);
    for percent in [21, 20, 21, 22, 21] {
        state = Power::settled(Some(state), percent, false, floor);
        assert_eq!(state, Power::Reserve, "{percent} % left the reserve");
    }
    state = Power::settled(
        Some(state),
        RESERVE_PERCENT + POWER_HYSTERESIS + 1,
        false,
        floor,
    );
    assert_eq!(
        state,
        Power::OnBattery,
        "a battery well above the edge stayed held"
    );
    // Down is at once, and so is plugging in.
    assert_eq!(
        Power::settled(Some(Power::OnBattery), 20, false, floor),
        Power::Reserve
    );
    assert_eq!(
        Power::settled(Some(Power::Reserve), 16, true, floor),
        Power::Charging
    );
    assert_eq!(
        Power::settled(Some(Power::Low), 16, false, floor),
        Power::Low
    );
    assert_eq!(
        Power::settled(Some(Power::Low), 18, false, floor),
        Power::Reserve
    );
}
