//! What a shell has: each feature named in the page and refused behind its
//! route when missing, another account, the disks, start at login and updates.

use super::*;

#[test]
fn red_team_another_account_never_takes_the_home_of_one_already_here() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join(".itsanas");
    let taken = dir.path().join(".itsanas-two");
    for existing in [&home, &taken] {
        std::fs::create_dir_all(existing).expect("home");
        std::fs::write(existing.join("keystore.bin"), b"x").expect("keystore");
    }
    let page = Page::start(&home, dir.path(), Mode::Setup, &Seen::default());
    for (name, status, why) in [
        ("two", 409, "the home of another account on this computer"),
        ("Two+Words", 400, "a name that is no instance name"),
        ("passphrase", 400, "the default node's passphrase file"),
    ] {
        assert_eq!(
            page.api("POST", "/api/another", &format!("name={name}"))
                .status,
            status,
            "setting up another account was let into {why}: two accounts would share one \
             home, or one would open the other's keys"
        );
    }
    assert_eq!(
        page.api("POST", "/api/another", "name=three").status,
        200,
        "a free name was refused, so a second account could not be set up from the page"
    );
}

#[test]
fn the_disks_section_hands_work_to_the_daemon_and_writes_a_portable_copy_itself() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let seen = Seen::default();
    let setup = Page::start(&home, dir.path(), Mode::Setup, &seen);
    assert_eq!(
        setup
            .api("POST", "/api/disk", "action=export&path=/x")
            .status,
        404,
        "the setup page answered a Settings action"
    );
    drop(setup);
    let page = Page::start(&home, dir.path(), Mode::Settings, &seen);
    let backup = std::path::absolute(dir.path().join("backup")).expect("absolute");
    let body = format!("action=export&path={}", backup.display()).replace('\\', "%5C");
    let refused = page.api("POST", "/api/disk", &body);
    assert_eq!(refused.status, 409, "{}", refused.body);
    assert!(
        refused.body.contains("not running"),
        "no daemon, and the page did not say so: {}",
        refused.body
    );
    assert!(
        !home.join(crate::jobs::JOB).exists(),
        "a job was left for a daemon that is not there"
    );
    assert_eq!(page.api("POST", "/api/disk", "action=format").status, 400);

    let drive = std::path::absolute(dir.path().join("drive")).expect("absolute");
    let body = format!("action=portable&path={}", drive.display()).replace('\\', "%5C");
    let made = page.api("POST", "/api/disk", &body);
    assert_eq!(made.status, 200, "{}", made.body);
    // A unit test reaches no release server: what is published (or a slow
    // mirror) must not decide whether this passes.
    assert!(
        made.body.contains("could not be fetched"),
        "the key was made from a real release download: {}",
        made.body
    );
    assert!(crate::portable::is_portable(
        &drive.join(crate::portable::DIR).join("home")
    ));
    assert!(
        page.api("GET", "/api/state", "")
            .body
            .contains("\"job\":null")
    );
    // The one button that updates them all asks for no path.
    let js = super::APP_JS;
    assert!(
        super::INDEX_HTML.contains("id=\"disk-portable-update\"")
            && js.contains("disk({ action: 'portable-update' })")
            && js.contains("if (form.path === '')"),
        "the button that updates the drives does nothing"
    );
}

#[test]
fn red_team_every_feature_of_a_shell_is_named_in_the_page() {
    // The page hides what a shell lacks by `data-feature`. A feature no element
    // names is a feature the page cannot hide: a phone would be shown it.
    let html = super::INDEX_HTML;
    for (name, _) in Features::DESKTOP.all() {
        assert!(
            html.contains(&format!("data-feature=\"{name}\"")),
            "`{name}` is a feature of the shell and no element of index.html carries \
             data-feature=\"{name}\": a shell without it would still be shown it"
        );
    }
    let named: BTreeSet<&str> = html
        .split("data-feature=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    let known: BTreeSet<&str> = Features::DESKTOP
        .all()
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(
        named, known,
        "the page names a feature the shell does not have: it would never be shown"
    );
}

#[test]
fn red_team_an_iphone_is_refused_hosting_whatever_the_page_hides() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::IPHONE;
        b.phone = true;
    });
    for (method, body) in [("GET", ""), ("POST", "contribute=on")] {
        let reply = page.api(method, "/api/hosting", body);
        assert_eq!(
            reply.status, 403,
            "{method} /api/hosting was answered on an iPhone, which ends an app it does not \
             show: a member would lend space nobody can reach ({})",
            reply.body
        );
    }
}

#[test]
fn red_team_a_route_behind_a_missing_feature_refuses_whatever_the_page_hides() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::PHONE;
        b.phone = true;
    });
    for (method, path, body) in [
        ("POST", "/api/pick", ""),
        ("POST", "/api/open", ""),
        ("POST", "/api/pin", ""),
        ("POST", "/api/disk", "action=export&path=x"),
        ("GET", "/api/keys", ""),
        ("POST", "/api/copy-to-key", "path=x"),
        ("POST", "/api/another", "name=other"),
        ("POST", "/api/control", "action=pause"),
    ] {
        let reply = page.api(method, path, body);
        assert_eq!(
            reply.status, 403,
            "{method} {path} was answered on a shell that has no such thing: hiding it in the \
             page is not the control ({})",
            reply.body
        );
        assert!(
            reply.body.contains("not offered here"),
            "{path} refused without saying why: {}",
            reply.body
        );
    }
    let sync = page.api("POST", "/api/control", "action=sync-now");
    assert_ne!(
        sync.status, 403,
        "syncing now is a phone's own button: {}",
        sync.body
    );

    // A computer has no fingerprint to set; a phone does, and is told.
    let phone = page.api("POST", "/api/host", "name=biometric&value=on");
    assert_eq!(phone.status, 200, "{}", phone.body);
    let battery = page.api("POST", "/api/host", "name=upkeep&value=battery");
    assert_eq!(
        battery.status, 200,
        "a phone could not ask to work in the background without battery limits: {}",
        battery.body
    );
    let space = page.api("POST", "/api/space-default", "");
    assert_eq!(
        space.status, 200,
        "a phone's space button was refused: {}",
        space.body
    );
    let check = page.api("POST", "/api/host", "name=update");
    assert_eq!(
        check.status, 200,
        "a phone's update button was refused, so a failed offer has no way back: {}",
        check.body
    );
    let other = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    let desktop = other.api("POST", "/api/host", "name=biometric&value=on");
    assert_eq!(
        desktop.status, 403,
        "a computer was told to set a fingerprint it does not have: {}",
        desktop.body
    );
    let unlimited = other.api("POST", "/api/host", "name=upkeep&value=battery");
    assert_eq!(
        unlimited.status, 403,
        "a computer was told to lift battery limits it does not have: {}",
        unlimited.body
    );
}

/// The app's side of a phone's folders: what it names, and what it was told.
#[derive(Default)]
struct WithFolders(Mutex<Vec<(String, String)>>);

impl Host for WithFolders {
    fn event(&self, name: &str, value: &str) {
        self.0
            .lock()
            .expect("lock")
            .push((name.to_owned(), value.to_owned()));
    }
    fn value(&self, name: &str) -> Option<String> {
        match name {
            "folders" => Some(r#"[{"id":"content://x/1","name":"A \"b\""}]"#.to_owned()),
            "permissions" => Some(r#"{"place":"denied"}"#.to_owned()),
            "media" => Some(
                r#"{"ask":true,"folders":[{"id":"primary:DCIM/Camera","files":2,"bytes":9}]}"#
                    .to_owned(),
            ),
            _ => None,
        }
    }
}

/// Sabotage: gate the folders on nothing, or send the app no id.
#[test]
fn red_team_a_phones_folders_are_listed_and_stopped_by_name_and_only_on_a_phone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let app = Arc::new(WithFolders::default());
    let told = Arc::clone(&app);
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::PHONE;
        b.phone = true;
        b.host = told;
    });
    let state = page.api("GET", "/api/state", "").body;
    let state: serde_json::Value = serde_json::from_str(&state).expect("the state is JSON");
    let listed = state["host"]["folders"].as_str().expect("the app's list");
    let listed: serde_json::Value = serde_json::from_str(listed).expect("the list is JSON");
    assert_eq!(
        listed[0]["name"], "A \"b\"",
        "a folder's name did not reach the page"
    );
    let offered = state["host"]["media"].as_str().expect("what is offered");
    let offered: serde_json::Value = serde_json::from_str(offered).expect("JSON");
    assert_eq!(
        (&offered["folders"][0]["name"], &offered["ask"]),
        (&"DCIM/Camera".into(), &true.into()),
        "the phone's camera is not offered"
    );
    for (body, status) in [
        ("name=folder-add", 200),
        ("name=folder-add&value=primary%3ADCIM%2FCamera", 200),
        ("name=media-ask", 200),
        ("name=folder-stop&value=content%3A%2F%2Fx%2F1", 200),
        ("name=folder-stop", 400),
        ("name=folder-line&value=on", 200),
        ("name=folder-line&value=maybe", 400),
        ("name=outside&value=off", 200),
    ] {
        let reply = page.api("POST", "/api/host", body);
        assert_eq!(reply.status, status, "{body}: {}", reply.body);
    }
    let heard = app.0.lock().expect("lock").clone();
    let heard: Vec<(&str, &str)> = heard
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        heard,
        [
            ("folder-add", ""),
            ("folder-add", "primary:DCIM/Camera"),
            ("media-ask", ""),
            ("folder-stop", "content://x/1"),
            ("folder-line", "on"),
            ("outside", "off"),
        ],
        "the app was not told which folder to stop, or was told a refused answer"
    );
    let computer = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    for body in [
        "name=folder-add",
        "name=media-ask",
        "name=folder-stop&value=x",
        "name=folder-line&value=on",
        "name=outside&value=on",
    ] {
        let reply = computer.api("POST", "/api/host", body);
        assert_eq!(reply.status, 403, "a computer took {body}: {}", reply.body);
    }
}

/// What the phone refuses is changed in its own settings, which the app opens
/// at the page asked for. Sabotage: hand the app any word.
#[test]
fn a_refused_permission_is_shown_and_the_app_told_which_to_change() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let app = Arc::new(WithFolders::default());
    let told = Arc::clone(&app);
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::PHONE;
        b.host = told;
    });
    let state: serde_json::Value =
        serde_json::from_str(&page.api("GET", "/api/state", "").body).expect("JSON");
    let allowed = state["host"]["permissions"]
        .as_str()
        .expect("the app's say");
    assert!(allowed.contains("denied"), "{allowed}");
    for (body, status) in [
        ("name=permission&value=place", 200),
        ("name=permission&value=notify", 200),
        ("name=permission&value=install", 200),
        ("name=permission&value=contacts", 400),
        ("name=permission", 400),
    ] {
        let reply = page.api("POST", "/api/host", body);
        assert_eq!(reply.status, status, "{body}: {}", reply.body);
    }
    let heard = app.0.lock().expect("lock").clone();
    let heard: Vec<&str> = heard.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(heard, ["place", "notify", "install"]);
    let computer = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    let reply = computer.api("POST", "/api/host", "name=permission&value=place");
    assert_eq!(reply.status, 403, "{}", reply.body);
}

/// An installed service that remembers whether it starts at logon.
struct Switched(Arc<Mutex<bool>>);

impl ServiceControl for Switched {
    fn passphrase_file(&self) -> PathBuf {
        PathBuf::new()
    }
    fn installed(&self) -> bool {
        true
    }
    fn install(&self, _: bool) -> Result<String> {
        Ok(String::new())
    }
    fn start(&self) -> Result<()> {
        Ok(())
    }
    fn stop(&self) -> Result<()> {
        Ok(())
    }
    fn set_autostart(&self, on: bool) -> Result<()> {
        *self.0.lock().expect("lock") = on;
        Ok(())
    }
    fn autostart(&self) -> Option<bool> {
        Some(*self.0.lock().expect("lock"))
    }
    fn log_hint(&self) -> String {
        "the test".to_owned()
    }
}

/// Start at login, per account, from Settings: the switch changes this
/// instance's service and says what the system now says. Without a service there
/// is nothing to switch, and a phone has no such switch. Sabotage: the switch
/// always turns it on.
#[test]
fn red_team_settings_turn_this_accounts_start_at_login_on_and_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let on = Arc::new(Mutex::new(true));
    let state = on.clone();
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = super::Features::DESKTOP;
        b.service = Box::new(move || {
            let service: Box<dyn ServiceControl> = Box::new(Switched(state.clone()));
            service
        });
    });
    assert!(
        page.api("GET", "/api/autostart", "")
            .body
            .contains("\"on\":true"),
        "the page did not read the service's state"
    );
    let off = page.api("POST", "/api/autostart", "on=false");
    assert_eq!(
        off.status, 200,
        "turning start at login off was refused: {}",
        off.body
    );
    assert!(
        !*on.lock().expect("lock"),
        "the account still starts at login after it was turned off"
    );
    assert!(
        off.body.contains("\"on\":false"),
        "the page says on after turning it off: {}",
        off.body
    );
    assert_eq!(
        page.api("POST", "/api/autostart", "on=maybe").status,
        400,
        "a switch neither on nor off was taken"
    );
    assert!(
        !*on.lock().expect("lock"),
        "a malformed answer turned start at login back on"
    );
    drop(page);

    let none = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    assert_eq!(
        none.api("POST", "/api/autostart", "on=true").status,
        409,
        "a switch was taken with no service to switch"
    );
    drop(none);
    let phone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = super::Features::PHONE;
    });
    assert_eq!(
        phone.api("GET", "/api/autostart", "").status,
        403,
        "a phone offered a switch its system holds"
    );
}

/// Check for updates on a computer, not only on a phone: the page tells the
/// computer's shell, which runs `itsanas update` apart. An iPhone has nothing to
/// check. Sabotage: gate the update on `features.metered` again.
#[test]
fn red_team_a_computer_checks_for_updates_and_an_iphone_does_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let told = Arc::new(Told::default());
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.host = told.clone();
        b.features = super::Features::DESKTOP;
    });
    let asked = page.api("POST", "/api/host", "name=update");
    assert_eq!(
        asked.status, 200,
        "a computer's Check for updates was refused: {}",
        asked.body
    );
    assert_eq!(
        *told.0.lock().expect("lock"),
        [("update".to_owned(), "check".to_owned())],
        "the computer was never told to check: the button does nothing"
    );
    drop(page);
    let iphone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = super::Features::IPHONE;
    });
    assert_eq!(
        iphone.api("POST", "/api/host", "name=update").status,
        403,
        "an iPhone, installed by whoever signs it, offered an update it cannot install"
    );
}

/// Every row of `Upkeep.kt` reaches the page as it is, and each button goes
/// back to the phone with the row's own name and no other; an iPhone has none
/// of it. Sabotage: pass on whatever row the page sends.
#[test]
fn a_phone_opens_only_the_settings_its_background_needs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    crate::test_fixtures::fake_node(&home, "alice", None);
    let told = Arc::new(Told::default());
    let host = Arc::clone(&told);
    let phone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::PHONE;
        b.phone = true;
        b.host = host;
    });
    for (body, status) in [
        ("name=upkeep&value=autostart", 200),
        ("name=upkeep-done&value=recents", 200),
        ("name=upkeep&value=com.other.app", 400),
        ("name=upkeep-done", 400),
    ] {
        let reply = phone.api("POST", "/api/host", body);
        assert_eq!(reply.status, status, "{body}: {}", reply.body);
    }
    assert_eq!(
        told.0.lock().expect("lock").as_slice(),
        [
            ("upkeep".to_owned(), "autostart".to_owned()),
            ("upkeep-done".to_owned(), "recents".to_owned()),
        ],
        "the phone heard another row than the one pressed"
    );
    drop(phone);
    let iphone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::IPHONE;
        b.phone = true;
    });
    let refused = iphone.api("POST", "/api/host", "name=upkeep&value=battery");
    assert_eq!(refused.status, 403, "{}", refused.body);
}

/// Whether a phone keeps its passphrase, sealed by its keystore, for the work
/// it does locked: the phone is told the choice, and a shell with no background
/// is refused it. Sabotage: drop the `background-key` setting.
#[test]
fn red_team_a_phone_is_told_whether_its_background_keeps_the_passphrase() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    crate::test_fixtures::fake_node(&home, "alice", None);
    let told = Arc::new(Told::default());
    let host = Arc::clone(&told);
    let phone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::PHONE;
        b.phone = true;
        b.host = host;
    });
    for (body, status) in [
        ("name=background-key&value=off", 200),
        ("name=background-key&value=on", 200),
        ("name=background-key&value=maybe", 400),
    ] {
        let reply = phone.api("POST", "/api/host", body);
        assert_eq!(reply.status, status, "{body}: {}", reply.body);
    }
    assert_eq!(
        told.0.lock().expect("lock").as_slice(),
        [
            ("background-key".to_owned(), "off".to_owned()),
            ("background-key".to_owned(), "on".to_owned()),
        ],
        "the phone was not told the choice"
    );
    let state = phone.api("GET", "/api/state", "").body;
    assert!(
        state.contains("\"background-key\""),
        "the page is not given the phone's choice: {state}"
    );
    drop(phone);
    let iphone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::IPHONE;
        b.phone = true;
    });
    let refused = iphone.api("POST", "/api/host", "name=background-key&value=on");
    assert_eq!(refused.status, 403, "{}", refused.body);
}

/// An iPhone whose library is half sent.
#[derive(Default)]
struct WithLibrary(Mutex<Vec<(String, String)>>);

impl Host for WithLibrary {
    fn event(&self, name: &str, value: &str) {
        let mut heard = self.0.lock().expect("lock");
        heard.push((name.to_owned(), value.to_owned()));
    }
    fn value(&self, name: &str) -> Option<String> {
        (name == "roll").then(|| {
            r#"{"access":"some","on":true,"total":3120,"sent":1204,"held":false,"refused":null,"waits":"wifi","unread":2,"free":{"state":"done","freed":212,"bytes":1840000000,"kept":3,"waiting":40,"more":0}}"#.to_owned()
        })
    }
}

/// The switch and the freeing reach the iPhone as the page said them, and no
/// other shell. Sabotage: take any number of months, or offer it to a computer.
#[test]
fn red_team_the_library_of_an_iphone_is_sent_and_freed_as_the_page_says() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    crate::test_fixtures::fake_node(&home, "alice", None);
    let told = Arc::new(WithLibrary::default());
    let host = Arc::clone(&told);
    let phone = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.features = Features::IPHONE;
        b.phone = true;
        b.host = host;
    });
    for (body, status) in [
        ("name=roll&value=on", 200),
        ("name=roll&value=yes", 400),
        ("name=roll-free&value=6", 200),
        ("name=roll-free&value=-1", 400),
        ("name=roll-free", 400),
        ("name=roll-allow", 200),
    ] {
        let reply = phone.api("POST", "/api/host", body);
        assert_eq!(reply.status, status, "{body}: {}", reply.body);
    }
    let heard = told.0.lock().expect("lock").clone();
    let heard: Vec<_> = heard
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        heard,
        [("roll", "on"), ("roll-free", "6"), ("roll-allow", "")],
        "the iPhone heard something else than what was pressed"
    );
    let state = phone.api("GET", "/api/state", "").body;
    assert!(
        state.contains("3120"),
        "the page is not told how far it is: {state}"
    );
    drop(phone);
    for features in [Features::PHONE, Features::DESKTOP] {
        let other = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
            b.features = features;
        });
        for body in ["name=roll&value=on", "name=roll-free&value=0"] {
            let reply = other.api("POST", "/api/host", body);
            assert_eq!(reply.status, 403, "{body}: {}", reply.body);
        }
    }
}
