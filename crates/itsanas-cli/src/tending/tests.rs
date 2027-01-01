//! A NAS looked after from a laptop of its account.

use super::*;
use crate::desk::Ask;

const GB: u64 = 1 << 30;

/// The laptop, the NAS that lets it, and what keeps their homes.
fn two() -> (tempfile::TempDir, Node, Node) {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = |name: &str| dir.path().join(name);
    let pass = crate::testing::PASSPHRASE;
    let (laptop, phrase) = Node::create(&home("laptop"), pass, "camille").expect("create");
    let mut nas = Node::restore(&home("nas"), pass, "camille", &phrase.0).expect("restore");
    let now = itsanas_discover::now_unix();
    laptop.admit_roster(&[nas.claim_bytes(now)]).expect("admit");
    nas.admit_roster(&[laptop.claim_bytes(now)]).expect("admit");
    nas.config.tended = Tended::Allowed;
    nas.config.pledge_bytes = 0;
    nas.save_config().expect("save");
    nas.say_stands(stands(&nas.config, &Control::default(), now), None)
        .expect("say");
    meet(&laptop, &nas);
    (dir, laptop, nas)
}

fn meet(from: &Node, to: &Node) {
    let rows = from.place_rows().expect("rows");
    to.take_places(&rows).expect("take");
    from.take_places(&to.place_rows().expect("rows"))
        .expect("take");
}

/// What the daemon does beside its rounds, and the run it starts again on it.
fn done(nas: &mut Node) {
    obey(nas, itsanas_discover::now_unix()).expect("done");
    nas.config = Config::load(&Node::config_path(&nas.home)).expect("load");
}

/// `form` asked from the laptop's page, done by the NAS, and what the
/// laptop's page then shows of it.
fn asked(laptop: &mut Node, nas: &mut Node, form: &[(&str, &str)]) -> Value {
    let id = nas.store.device_id().to_string();
    let mut form = form.to_vec();
    form.push(("device", &id));
    Ask::new("tend.save", &form).on(laptop).expect("asked");
    meet(laptop, nas);
    done(nas);
    meet(laptop, nas);
    let now = itsanas_discover::now_unix();
    crate::machines::to_json(laptop, now).expect("shown")["tending"][&id].clone()
}

/// Sabotage: keep nothing of what was wished in the configuration.
#[test]
fn a_nas_offers_and_pauses_as_another_machine_asks_and_says_what_became_of_it() {
    let (_dir, mut laptop, mut nas) = two();
    let shown = asked(&mut laptop, &mut nas, &[("offerGb", "1")]);
    assert_eq!(nas.config.pledge_bytes, GB, "{shown}");
    let kept = Config::load(&Node::config_path(&nas.home)).expect("load");
    assert_eq!(kept.pledge_bytes, GB, "gone at the next start");
    assert_eq!(shown["answer"]["is"], "done", "{shown}");
    assert_eq!(shown["offer"], GB);

    // More than the disk has: unchanged, and how much it can.
    let shown = asked(&mut laptop, &mut nas, &[("offerGb", "99999999")]);
    assert_eq!(nas.config.pledge_bytes, GB);
    assert_eq!(shown["answer"]["is"], "most", "{shown}");
    assert!(
        shown["answer"]["bytes"]
            .as_u64()
            .is_some_and(|most| most < 99_999_999 * GB)
    );

    // Less than what it keeps of the account's files earns.
    nas.config.keep_bytes = Some(1000 * GB);
    nas.save_config().expect("save");
    let shown = asked(&mut laptop, &mut nas, &[("offerGb", "0")]);
    assert_eq!(nas.config.pledge_bytes, GB);
    assert_eq!(shown["answer"]["is"], "least", "{shown}");

    let shown = asked(&mut laptop, &mut nas, &[("pause", "28800")]);
    let now = itsanas_discover::now_unix();
    let control = Control::read(&nas.home).expect("read");
    assert!(control.pause_holds(now) && control.until.is_some_and(|end| end <= now + 28_800));
    assert_eq!(shown["paused"], true, "{shown}");
    let shown = asked(&mut laptop, &mut nas, &[("pause", "0")]);
    assert!(!Control::read(&nas.home).expect("read").pause_holds(now));
    assert_eq!(shown["paused"], false, "{shown}");
}

/// What was wished cannot be kept (a full disk): the machine that asked is not
/// told that it is done, and the wish waits. Sabotage: answer before keeping.
#[test]
fn red_team_nothing_is_said_done_before_it_is_kept() {
    let (_dir, laptop, nas) = two();
    let change = Change {
        offer: Some(GB),
        pause: None,
    };
    ask(&laptop, &nas.store.device_id().to_string(), change).expect("ask");
    meet(&laptop, &nas);
    let now = itsanas_discover::now_unix();
    let full = |_: &Config, _: &std::path::Path| Err(CliError::Usage("full".to_owned()));
    assert!(obey_keeping(&nas, now, full).is_err());
    meet(&laptop, &nas);
    let (_, answered) = laptop.machines_tended().expect("read")[&nas.store.device_id()];
    assert!(answered.is_none(), "said done, and not kept: {answered:?}");
    assert!(nas.wish_here(now).expect("read").is_some(), "given up");
    assert!(obey(&nas, now).expect("done"), "the disk has room again");
}

/// Less than now, on a disk that filled up since, is never refused.
/// Sabotage: judge it as an offer that grows.
#[test]
fn a_nas_short_of_room_offers_less_when_asked() {
    let (_dir, mut laptop, mut nas) = two();
    nas.config.pledge_bytes = 99_999_999 * GB;
    nas.save_config().expect("save");
    let shown = asked(&mut laptop, &mut nas, &[("offerGb", "9999999")]);
    assert_eq!(shown["answer"]["is"], "done", "{shown}");
    assert_eq!(nas.config.pledge_bytes, 9_999_999 * GB);
}

/// The daemon does what was wished beside its rounds, and has its run start
/// again on it. Sabotage: look at no wish there.
#[test]
fn a_daemon_does_what_another_machine_wishes() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (_dir, laptop, nas) = two();
    let change = Change {
        offer: Some(GB),
        pause: None,
    };
    ask(&laptop, &nas.store.device_id().to_string(), change).expect("ask");
    meet(&laptop, &nas);
    let shutdown = AtomicBool::new(false);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    crate::desk::serve(
        &nas,
        &shutdown,
        || {
            if std::time::Instant::now() > until {
                shutdown.store(true, Ordering::SeqCst);
            }
        },
        || shutdown.store(true, Ordering::SeqCst),
    );
    let kept = Config::load(&Node::config_path(&nas.home)).expect("load");
    assert_eq!(kept.pledge_bytes, GB);
}

/// THE ATTACK: a machine paused from another one for a month, or until
/// resumed: it dials nobody and may never hear that it should resume. And a
/// pause a person chose there, until resumed, is not cut short by one of eight
/// hours. Sabotage: take the pause as it is asked.
#[test]
fn red_team_a_pause_from_elsewhere_ends_and_does_not_shorten_the_persons() {
    let (_dir, mut laptop, mut nas) = two();
    let id = nas.store.device_id();
    let month = Change {
        offer: None,
        pause: Some(30 * 86_400),
    };
    assert!(
        ask(&laptop, &id.to_string(), month).is_err(),
        "a month asked"
    );
    // Asked all the same, by a program that is not this one.
    let now = itsanas_discover::now_unix();
    assert!(laptop.wish(&id, month, now).expect("wish"));
    meet(&laptop, &nas);
    done(&mut nas);
    let until = Control::read(&nas.home).expect("read").until;
    assert!(
        until.is_some_and(|end| end <= now + LONGEST_PAUSE + 60),
        "{until:?}"
    );

    crate::steering::steer_said(&nas.home, &Command::Resume).expect("resume");
    let here = Command::Pause { duration: None };
    crate::steering::steer_said(&nas.home, &here).expect("pause");
    meet(&laptop, &nas);
    asked(&mut laptop, &mut nas, &[("pause", "28800")]);
    let control = Control::read(&nas.home).expect("read");
    assert!(
        control.pause_holds(now) && control.until.is_none(),
        "cut short"
    );
}

/// The switch of this machine, from its page and its terminal; and a machine
/// that lets nobody is not asked. Sabotage: ask it all the same.
#[test]
fn red_team_only_a_machine_that_allows_it_is_asked() {
    let (_dir, mut laptop, mut nas) = two();
    Ask::new("tend.save", &[("allow", "off")])
        .on(&mut nas)
        .expect("off");
    assert_eq!(nas.config.tended, Tended::Refused);
    let now = itsanas_discover::now_unix();
    nas.say_stands(stands(&nas.config, &Control::default(), now), None)
        .expect("say");
    meet(&laptop, &nas);
    let id = nas.store.device_id().to_string();
    let refused = Ask::new("tend.save", &[("device", &id), ("offerGb", "1")])
        .on(&mut laptop)
        .expect_err("asked");
    assert_eq!(refused.message(), NOT_ALLOWED);
    let switch = TendAction::Allow {
        switch: "on".to_owned(),
    };
    let mut config = nas.config.clone();
    on(&nas, &mut config, Some(&switch)).expect("on");
    assert_eq!(config.tended, Tended::Allowed);
}
