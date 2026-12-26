//! A host's declared level, and what this coordinator's own probes found.

use super::*;
use crate::directory::{KEPT_DAYS, PROBE_DAYS};
use crate::protocol::{MAX_MEASURED_ASKED, MeasuredHost};
use crate::server::{UnaskedBudget, probe_once};

/// A host of account 61 at a public address, and a machine of account 62
/// asking about it.
fn host_and_asker(directory: &Directory) -> (DeviceId, DeviceId) {
    let (host, asker) = (device(61), device(62));
    enrol(directory, &user(61), &host);
    enrol(directory, &user(62), &asker);
    announce_address(directory, &user(61), &host, "203.0.113.5:9797");
    (host.device_id(), asker.device_id())
}

/// A declaration of a level alone.
fn say(level: u16) -> Request {
    Request::Declare { level, band: None }
}

fn measured(service: &CoordService<'_>, asker: DeviceId, host: DeviceId) -> Vec<MeasuredHost> {
    match ask(
        service,
        &Request::Measured {
            devices: vec![host],
        },
        asker,
    ) {
        Response::Measured(rows) => rows,
        other => panic!("{other:?}"),
    }
}

/// THE POINT: a host that says 99 % and answers three probes in four is
/// measured at well under 75 %, whatever it said. The probes are the
/// coordinator's own, through `probe_once`, the step the serving loop takes.
/// Sabotage: count every probe as answered.
#[test]
fn red_team_a_host_answering_some_probes_is_measured_below_what_it_declared() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, asker) = host_and_asker(&directory);
    assert_eq!(ask(&service, &say(990), host), Response::Done);
    let mut budget = UnaskedBudget::with(u32::MAX, 16);
    let mut dialled = 0u32;
    for _ in 0..40 {
        let probed = probe_once(&service, &mut budget, NOW, Instant::now(), |chosen, _| {
            assert_eq!(chosen.device, host);
            assert_eq!(chosen.declared, 990);
            dialled += 1;
            Some(!dialled.is_multiple_of(4))
        })
        .expect("probe");
        assert!(
            probed.is_some(),
            "the one host offering space was not probed"
        );
    }
    let rows = measured(&service, asker, host);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!((row.declared, row.probes, row.seen), (990, 40, 30));
    assert!(
        row.lower_bound < 750 && row.lower_bound > 500,
        "30 of 40 is not at least {} per mille",
        row.lower_bound
    );
}

/// The line of the coordinator is cut: every host fails its probes and none is
/// at fault. Sabotage: count them.
#[test]
fn red_team_a_coordinator_cut_from_everybody_blames_no_host() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, asker) = host_and_asker(&directory);
    let mut budget = UnaskedBudget::with(u32::MAX, 16);
    let mut probe = |now: u64, seen: bool| {
        let now_unix = now;
        let probed = probe_once(&service, &mut budget, now_unix, Instant::now(), |_, _| {
            Some(seen)
        });
        probed.expect("probe").is_some()
    };
    assert!(!probe(NOW, false), "it heard nobody yet");
    assert_eq!(ask(&service, &say(990), host), Response::Done);
    assert!(probe(NOW + 3_600, false), "the host alone is at fault");
    assert!(!probe(NOW + 3_601, false));
    assert!(
        probe(NOW + 3_601, true),
        "an answer counts whatever was heard"
    );
    let row = &measured(&service, asker, host)[0];
    assert_eq!((row.probes, row.seen), (2, 1));
}

/// A host that was always there and then went is no longer probed once its
/// announcement is too old, so nothing would lower its figure for ninety
/// days: it is answered with none instead, and has its figure back once it
/// is heard again. Sabotage: answer the counts whatever its silence.
#[test]
fn a_host_no_longer_heard_is_answered_with_no_measure() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, asker) = host_and_asker(&directory);
    for _ in 0..500 {
        directory.record_probe(host, today(NOW), true).unwrap();
    }
    let heard = directory.last_seen(host).unwrap().expect("announced");
    let probes = |now| match service.measured(asker, &[host], now).unwrap() {
        Response::Measured(rows) => rows.first().map_or(0, |row| row.probes),
        other => panic!("{other:?}"),
    };
    assert_eq!(probes(heard + PRESENCE_TTL), 500);
    assert_eq!(probes(heard + PRESENCE_TTL + 1), 0);
}

/// A declaration with no probe behind it is answered as such: no probes,
/// no bound. The member's node reads that as no measure at all
/// (`itsanas_placement::HostTier::met_by`).
#[test]
fn a_declaration_alone_is_answered_with_no_probe_and_no_bound() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, asker) = host_and_asker(&directory);
    assert_eq!(ask(&service, &say(999), host), Response::Done);
    let rows = measured(&service, asker, host);
    assert_eq!(
        rows,
        vec![MeasuredHost {
            device: host,
            declared: 999,
            band: None,
            probes: 0,
            seen: 0,
            lower_bound: 0,
        }]
    );
    // Taken back, and never probed: nothing to say about it.
    assert_eq!(ask(&service, &say(0), host), Response::Done);
    assert_eq!(measured(&service, asker, host), Vec::new());
}

#[test]
fn only_a_live_device_declares_or_asks_and_only_a_level_a_member_can_ask_for() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, asker) = host_and_asker(&directory);
    let stranger = device(63).device_id();
    for request in [
        say(990),
        Request::Measured {
            devices: vec![host],
        },
    ] {
        assert!(
            matches!(ask(&service, &request, stranger), Response::Refused(_)),
            "{} answered to a device with no claim",
            request.kind()
        );
    }
    for level in [1, 500, 1000, 9999] {
        assert!(
            matches!(ask(&service, &say(level), host), Response::Refused(_)),
            "{level} was taken as a declaration"
        );
    }
    let nowhere = Request::Declare {
        level: 0,
        band: Some(itsanas_placement::BANDS),
    };
    assert!(matches!(
        ask(&service, &nowhere, host),
        Response::Refused(_)
    ));
    let too_many = Request::Measured {
        devices: vec![host; MAX_MEASURED_ASKED + 1],
    };
    assert!(matches!(
        ask(&service, &too_many, asker),
        Response::Refused(_)
    ));
}

/// Unasked probes dial only hosts that offer space, heard lately, at a
/// public address, of an account not suspended, with a live claim.
#[test]
fn red_team_unasked_probes_dial_only_live_hosts_offering_space_at_public_addresses() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, _) = host_and_asker(&directory);
    let private = device(64);
    enrol(&directory, &user(64), &private);
    announce_address(&directory, &user(64), &private, "192.168.1.10:9797");
    let start = DeviceId::from_bytes([0; 32]);
    let found: Vec<DeviceId> = service
        .probe_candidates(start, NOW)
        .unwrap()
        .into_iter()
        .map(|candidate| candidate.device)
        .collect();
    assert_eq!(found, vec![host], "only the host at a public address");
    assert!(
        service
            .probe_candidates(start, NOW + PRESENCE_TTL + 1)
            .unwrap()
            .is_empty(),
        "a host silent past the time to live was still dialled"
    );
    directory
        .claim(&claim_of(&user(61), &device(61), true, NOW + 1), NOW + 1)
        .unwrap();
    assert!(
        service.probe_candidates(start, NOW).unwrap().is_empty(),
        "a withdrawn machine was still dialled"
    );
}

/// THE BOUND ON DISK: a host probed every day for four hundred days keeps
/// [`KEPT_DAYS`] of them, its level counts the last [`PROBE_DAYS`], its record
/// of the year says the days it missed a call on, and its rows go
/// with its withdrawal and with its account. Sabotage: keep every day.
#[test]
fn red_team_the_probes_of_a_host_are_kept_for_a_window_and_go_with_it() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, _) = host_and_asker(&directory);
    let first = today(NOW);
    for day in 0..400 {
        directory
            .record_probe(host, first + day, day % 2 == 0)
            .unwrap();
    }
    let last = first + 399;
    assert_eq!(directory.probe_days_kept(host).unwrap(), KEPT_DAYS as usize);
    let year = directory.year_of(host, last).unwrap();
    assert_eq!((u32::from(year.days), year.missed), (KEPT_DAYS, 183));
    let measure = directory.measure_of(host, last).unwrap();
    assert_eq!((measure.probes, measure.seen), (PROBE_DAYS, PROBE_DAYS / 2));
    assert_eq!(
        directory
            .measure_of(host, last + PROBE_DAYS)
            .unwrap()
            .probes,
        0
    );

    assert_eq!(ask(&service, &say(950), host), Response::Done);
    directory
        .claim(&claim_of(&user(61), &device(61), true, NOW + 1), NOW + 1)
        .unwrap();
    assert_eq!(
        directory.measure_of(host, last).unwrap(),
        crate::directory::Measure::default(),
        "a withdrawn machine's probes and declaration were kept"
    );

    let other = device(65);
    enrol(&directory, &user(65), &other);
    directory.declare(other.device_id(), 990, Some(2)).unwrap();
    directory
        .record_probe(other.device_id(), first, true)
        .unwrap();
    let name = format!("member{}", other.device_id().short());
    directory.forget_account(&name).unwrap().expect("forgotten");
    assert_eq!(
        directory.measure_of(other.device_id(), first).unwrap(),
        crate::directory::Measure::default(),
        "a forgotten account's probes and declaration were kept"
    );
}

/// The band a host says travels with its measure, alone or beside a level,
/// and goes when the host says nothing more.
#[test]
fn a_band_is_answered_as_said_and_taken_back() {
    let directory = directory();
    let service = CoordService::new(&directory);
    let (host, asker) = host_and_asker(&directory);
    let band = |band| Request::Declare { level: 0, band };
    assert_eq!(ask(&service, &band(Some(4)), host), Response::Done);
    let rows = measured(&service, asker, host);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].declared, rows[0].band), (0, Some(4)));
    assert_eq!(ask(&service, &band(None), host), Response::Done);
    assert_eq!(measured(&service, asker, host), Vec::new());
}
