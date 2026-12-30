//! What the page looks like and links to: one column of cards, the theme in
//! the first byte, and the legal texts and links.

use super::*;

#[test]
fn settings_is_one_column_of_cards_with_the_usb_copy_shown() {
    assert!(
        super::APP_CSS.contains("nav[hidden] + main { grid-column: 1 / -1; }"),
        "with the steps' list hidden, Settings falls into the list's 260 px column (hand test, \
         2026-10-22)"
    );
    let html = super::INDEX_HTML;
    let settings = &html[html.find("data-page=\"settings\"").expect("settings")
        ..html.find("data-page=\"closed\"").expect("closed")];
    assert_eq!(
        settings.matches("<section class=\"card\"").count(),
        settings.matches("<h2").count(),
        "a heading of Settings is outside a card of its own"
    );
    let slot = &settings[settings
        .find("id=\"st-usb\"")
        .expect("the section \"Copy this account to a USB key\" is gone")..];
    let slot = &slot[..slot.find("</section>").expect("end of the section")];
    assert!(slot.contains("Copy this account to a USB key"));
    assert!(
        slot.starts_with("id=\"st-usb\" data-feature=\"usb_key\" aria-labelledby=\"st-h-usb\">"),
        "the USB copy section is hidden: the tray's \"Copy this account to a USB key\" opens \
         a page without it"
    );
    assert!(
        slot.contains("IS this account"),
        "the section copies an account without saying that whoever opens the key is it"
    );
}

/// The theme is in the first byte of the page, kept in the node's home for the
/// next page and the phone's own screens, and told to the shell: a theme set
/// only by a script would flash the other one first, and be lost at the next page.
/// Sabotage: drop the `data-theme` insertion in `index_html`; drop `save_theme`;
/// drop the `host.event`.
#[test]
fn red_team_a_chosen_theme_is_in_the_first_byte_and_survives_the_next_page() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    std::fs::create_dir_all(&home).expect("home");
    let told = Arc::new(Told::default());
    let page = Page::start_with(&home, dir.path(), Mode::Settings, &Seen::default(), |b| {
        b.host = told.clone();
    });
    let first = |page: &Page| {
        let host = page.host();
        page.send("GET", "/", &[("Host", &host)], "").body
    };
    assert!(
        !first(&page).contains("data-theme"),
        "a theme nobody chose is in the page"
    );
    let refused = page.api("POST", "/api/theme", "theme=purple");
    assert_eq!(refused.status, 400, "{}", refused.body);

    let dark = page.api("POST", "/api/theme", "theme=dark");
    assert_eq!(dark.status, 200, "{}", dark.body);
    assert!(
        first(&page).contains("<html data-theme=\"dark\" "),
        "the theme is not in the first byte of the page: the other one shows first"
    );
    assert_eq!(
        std::fs::read_to_string(home.join(super::THEME_FILE)).expect("kept"),
        "dark\n",
        "the theme was not kept beside the node: the next page forgets it"
    );
    assert_eq!(
        *told.0.lock().expect("lock"),
        [("theme".to_owned(), "dark".to_owned())],
        "the shell was not told: a phone's own screens stay in the other theme"
    );
    drop(page);
    let next = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    assert!(
        first(&next).contains("<html data-theme=\"dark\" "),
        "the next page started from the system's theme"
    );
    next.api("POST", "/api/theme", "theme=system");
    assert!(!first(&next).contains("data-theme"));

    let css = super::APP_CSS;
    assert!(
        css.contains(":root:not([data-theme=\"light\"])")
            && css.contains(":root[data-theme=\"dark\"]"),
        "the dark colours do not follow the system unless light is chosen, or apply when dark is"
    );
}

/// Nothing leaves the page but the three links of the legal block, each safe to
/// follow and each to a place that exists: no placeholder, no "coming soon".
/// Sabotage: drop a `rel`; add a link elsewhere.
#[test]
fn red_team_the_page_links_only_the_licence_the_source_and_the_security_policy() {
    let html = super::INDEX_HTML;
    let links: Vec<&str> = html.split("<a ").skip(1).collect();
    let external: Vec<&str> = links
        .iter()
        .copied()
        .filter(|link| link.contains("href=\"http"))
        .collect();
    assert_eq!(
        external.len(),
        3,
        "the legal block is not the licence, the source and the policy"
    );
    for link in external {
        let link = &link[..link.find('>').expect("a tag")];
        assert!(
            link.contains("rel=\"noopener noreferrer\"") && link.contains("target=\"_blank\""),
            "a link out of the page can read it back or is followed in the same tab: {link}"
        );
        assert!(
            link.contains("href=\"https://github.com/SigSegGit/itsanas"),
            "a link out of the page goes somewhere that is not the project: {link}"
        );
    }
    for placeholder in ["coming soon", "TODO", "lorem"] {
        assert!(
            !html.contains(placeholder),
            "the page carries a placeholder ({placeholder}) where a text should be"
        );
    }
}

/// The legal texts are in the program, reachable from the first screen and from
/// Settings, with no network. Sabotage: drop a route; drop a block from a screen.
#[test]
fn the_legal_texts_are_served_and_linked_from_both_screens() {
    for text in [
        super::LEGAL_NOTICE,
        super::LEGAL_PRIVACY,
        super::LEGAL_TERMS,
    ] {
        assert!(text.len() > 200, "a legal page is empty");
    }
    assert!(super::LEGAL_NOTICE.contains("Nicolas GIRARD"));
    let html = include_str!("../index.html");
    assert_eq!(
        html.matches("data-legal=\"/legal/privacy\"").count(),
        2,
        "the privacy policy must be one tap away on the first screen and in Settings"
    );
}

/// A disk action says it is working, with the time it has taken, until its
/// answer comes: "Put a portable ITSaNAS on a drive" downloads every system's
/// program inside its request, and after the confirmation the page showed
/// nothing for a minute (2026-12-02). Its help says what it writes: every
/// system's program and no account, the account being the USB copy's job.
/// Sabotage: call the API in `disk` without `working`; restore "this kind of
/// system only".
#[test]
fn a_disk_action_says_it_is_working_and_the_portable_copy_says_what_it_writes() {
    let js = super::APP_JS;
    let disk = &js[js.find("async function disk(").expect("disk()")..];
    let disk = &disk[..disk.find("\n  }\n").expect("end of disk()")];
    let working = disk
        .find("working($('disk-said')")
        .expect("disk() shows no progress");
    let asked = disk
        .find("api('POST', '/api/disk'")
        .expect("disk() asks nothing");
    assert!(
        working < asked,
        "the progress starts after the request has ended"
    );
    assert!(
        js.contains("setInterval(tick, 1000)"),
        "the elapsed time does not tick"
    );
    let html = super::INDEX_HTML;
    let row = &html[html
        .find("for=\"disk-portable\"")
        .expect("the portable row")..];
    let row = &row[..row
        .find("</div>\n        <p id")
        .unwrap_or(row.len())
        .min(700)];
    assert!(!row.contains("this kind of system only"), "{row}");
    assert!(
        row.contains("every system") && row.contains("no account"),
        "{row}"
    );
}

/// The two ways to put ITSaNAS on a drive sit in one group, the USB copy of
/// this account first: it was in "Security", three groups away from the
/// portable copy in "Disks", and the owner wrote a portable copy with no
/// account while looking for it (2026-12-02). Sabotage: move `#st-usb` back
/// into another group.
#[test]
fn the_usb_copy_and_the_portable_copy_are_in_one_group_the_account_first() {
    let html = super::INDEX_HTML;
    let usb = html.find("id=\"st-usb\"").expect("the USB copy");
    let group_start = html[..usb]
        .rfind("<details class=\"group\"")
        .expect("a group");
    let group_end = group_start + html[group_start..].find("\n      </details>").expect("end");
    let group = &html[group_start..group_end];
    assert!(
        group.contains("aria-labelledby=\"st-h-disks\""),
        "the portable copy is in another group"
    );
    let usb = group.find("id=\"st-usb\"").expect("the USB copy");
    let disks = group
        .find("aria-labelledby=\"st-h-disks\"")
        .expect("the disks card");
    assert!(usb < disks, "the copy with the account must come first");
    assert!(group.contains("USB"), "the group's title does not say USB");
}

/// What the audit of 2026-12-02 found silent, each now said where the person
/// looks: "My own computers, now and then" opens the closed group before it
/// jumps to the USB copy; the USB copy's step says how long it has run; an
/// old job result does not replace this page's "asked"; "Check for updates"
/// answers beside its button, not in the red line at the top; the keys'
/// replacement asks in the page's language. Sabotage: drop any one of them.
#[test]
fn red_team_what_a_settings_control_did_is_said_where_the_person_looks() {
    let js = super::APP_JS;
    let disk_use = &js[js.find("function diskUse(").expect("diskUse")..];
    let disk_use = &disk_use[..disk_use.find("\n  }\n").expect("end")];
    let opened = disk_use
        .find("reveal(target)")
        .expect("the closed group is never opened");
    let jumped = disk_use.find("scrollIntoView").expect("no jump");
    assert!(
        opened < jumped,
        "the jump to a card in a closed group does nothing"
    );
    assert!(
        js.contains("elapsed(usbStepSince)"),
        "the USB copy's step has no time"
    );
    assert!(
        js.contains("settings.job && (diskAsked || settings.job.state === 'running')"),
        "an old job's result replaces this page's answer"
    );
    let check = &js[js
        .find("$('st-check-update').addEventListener(")
        .expect("handler")..];
    let check = &check[..check.find("});").expect("end")];
    assert!(
        check.contains("$('st-update-said')") && !check.contains("say("),
        "{check}"
    );
    assert!(super::INDEX_HTML.contains("id=\"st-update-said\""));
    // The choice is shown before the machines' list, which takes seconds: left
    // at the page's own "Nothing", it read as not kept (2026-12-03).
    let fill = &js[js.find("function fillSettings(").expect("fillSettings")..];
    let fill = &fill[..fill.find("\n  }\n").expect("end")];
    assert!(
        fill.contains("$('st-places-choice').value = settings.locate"),
        "{fill}"
    );
    // What asks the node or the coordinator takes seconds: said on its own
    // line at once, and its buttons wait.
    for control in [
        "trash(action",
        "places(form",
        "files(action",
        "peers(action",
        "showDevices(",
        "withdrawDevice(",
        "signOut(",
    ] {
        let body = &js[js
            .find(&format!("async function {control}"))
            .unwrap_or_else(|| panic!("no {control}"))..];
        let body = &body[..body.find("\n  }\n").expect("end")];
        let (waits, asks) = (body.find("busy("), body.find("await api("));
        assert!(
            waits.is_some() && waits < asks && body.contains("done()"),
            "{control} is silent while it works"
        );
    }
    assert!(super::INDEX_HTML.contains("id=\"signout-said\""));
    assert!(
        js.contains("t(startedText) + ' ' + t('If you cannot see it, look for ITSaNAS"),
        "a window that opened behind the browser is not told of"
    );
    assert!(
        js.contains("window.confirm(t('Replace the keys"),
        "the confirmation is in English only"
    );
}

/// The iPhone's tests open Settings' groups by their titles, so renaming a
/// group turns three of them red half an hour into a Mac job (2026-12-02,
/// "Security"). Every title they open is a group of this page. Sabotage:
/// rename a group here only.
#[test]
fn the_iphone_tests_open_groups_this_page_has() {
    let tests = concat!(
        include_str!("../../../../../../ios/ITSaNASUITests/E2e.swift"),
        include_str!("../../../../../../ios/ITSaNASUITests/HandTest.swift"),
    );
    let mut titles: Vec<&str> = tests
        .split("openSection(\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert!(titles.len() >= 4, "the iPhone's tests open {titles:?} only");
    let opening = tests
        .split("\"Settings never opened\"")
        .nth(1)
        .and_then(|rest| rest.split("web(\"").nth(1))
        .and_then(|rest| rest.split('"').next());
    titles.push(opening.expect("what tells the iPhone's tests that Settings opened"));
    for title in titles {
        assert!(
            super::INDEX_HTML.contains(&format!("<span class=\"group-title\">{title}</span>")),
            "the iPhone's tests look for the group \"{title}\", which Settings does not have"
        );
    }
}

/// Each status word says what it detected and what to do: "stale" gives the
/// minutes, "exposed" the copies and why, "short" the pledge to lower (and
/// the other nodes of this machine, which share a disk's room), "unknown" that
/// nothing was written yet. The state carries the age and the other nodes.
#[test]
fn the_status_words_say_what_they_detect_and_what_to_do() {
    let js = super::APP_JS;
    for said in [
        "stale: [N('Running, but its status has not been updated for {n} min: restart it if this lasts')",
        "exposed: [N('Running, but fewer than 2 complete copies of your files are elsewhere right now: your other machines are unreachable or refusing, or there is none yet: My machines, below, says which')",
        "short: [N('Running, but this disk no longer has room for what it pledged: lower the pledge')",
        "unknown: [N('No status yet: the service has not written one')",
        "settings.status === 'short' && settings.several_homes",
        "$('st-status').textContent = statusWords(settings, word[0]);",
    ] {
        assert!(js.contains(said), "no {said:?} in the page's script");
    }
    for old in [
        "it has not synced for a while",
        "add a machine to this account so copies exist elsewhere",
        "Cannot tell right now",
    ] {
        assert!(!js.contains(old), "{old:?} is still said");
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join(".itsanas");
    itsanas_node::Node::create(&home, PASSPHRASE, "camille").expect("create");
    let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    let settings = |page: &Page| -> serde_json::Value {
        let state: serde_json::Value =
            serde_json::from_str(&page.api("GET", "/api/state", "").body).expect("JSON");
        state["settings"].clone()
    };
    let alone = settings(&page);
    assert_eq!(alone["several_homes"], false, "{alone}");
    assert!(
        alone["status_age"].is_null(),
        "not running, no age: {alone}"
    );
    itsanas_node::Node::create(&dir.path().join(".itsanas-test"), PASSPHRASE, "camille")
        .expect("create");
    assert_eq!(
        settings(&page)["several_homes"],
        true,
        "another node beside it"
    );
}

/// The places' list took seconds with nothing in it, and the choice showed
/// its first option, "Nothing", until the state came: it read as off. A
/// machine with no position said "gives no position" for four cases.
#[test]
fn the_places_say_one_moment_and_why_a_machine_gives_no_position() {
    let html = super::INDEX_HTML;
    assert!(
        html.contains("<ul id=\"st-places\" class=\"devices\"><li>One moment&hellip;</li></ul>"),
        "the list is empty while it loads"
    );
    assert!(
        html.contains(
            "<select id=\"st-places-choice\" aria-describedby=\"st-places-help\" disabled>"
        ),
        "the choice can be changed before it is known"
    );
    let js = super::APP_JS;
    let fill = &js[js.find("function fillSettings(").expect("fillSettings")..];
    let fill = &fill[..fill.find("\n  }\n").expect("end")];
    assert!(fill.contains("choiceLoaded();"), "{fill}");
    assert!(
        js.contains("finally { choice.disabled = !choiceKnown; }"),
        "a request answered before the state enables the choice"
    );
    for phrase in [
        "waiting: N('no position yet: waiting for the first one')",
        "off: N('gives no position: its choice is off')",
        "t('has said nothing of its position yet')",
        "t('never heard from by this machine')",
        "silence(machine)",
    ] {
        assert!(js.contains(phrase), "no {phrase:?}");
    }
}

/// A pledge the disk can no longer hold is said at the top of Settings, with
/// the pledge that fits one click away; the status word alone went unseen
/// (field report 2026-12-06). Sabotage: `pledge_fits_gb` always `null`, or
/// `renderAlert` never called.
#[test]
fn red_team_a_broken_pledge_is_said_at_the_top_with_the_pledge_that_fits() {
    let js = super::APP_JS;
    for said in [
        "renderAlert(settings, status);",
        "$('st-alert-fit').addEventListener('click', lowerToFit);",
        "await api('POST', '/api/hosting', { pledgeGb: gb });",
    ] {
        assert!(js.contains(said), "no {said:?} in the page's script");
    }
    for id in ["id=\"st-alert\"", "id=\"st-alert-fit\""] {
        assert!(super::INDEX_HTML.contains(id), "no {id} in the page");
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join(".itsanas");
    itsanas_node::Node::create(&home, PASSPHRASE, "camille").expect("create");
    let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
    let fits = |page: &Page| -> serde_json::Value {
        let state: serde_json::Value =
            serde_json::from_str(&page.api("GET", "/api/state", "").body).expect("JSON");
        state["settings"]["pledge_fits_gb"].clone()
    };
    assert!(
        fits(&page).is_null(),
        "a node that keeps its pledge is offered another"
    );
    std::fs::write(
        home.join(itsanas_node::pledges::STATE_FILE),
        format!("pledge={}\nheld=0\nupdated=1\n", u64::MAX / 2),
    )
    .expect("pledge state");
    assert!(
        fits(&page).as_u64().is_some(),
        "a pledge the disk cannot hold is not offered the one that fits: {}",
        fits(&page)
    );
}

/// Every field of Settings is read by the page's script, and every one that
/// waits for a click has a Save beside it: "Files kept on this machine" was
/// shown for weeks and read by nothing, and the space offered had no button
/// (field report 2026-12-13). Sabotage: remove a field's button, or a
/// field's name from the script.
#[test]
fn red_team_every_field_of_settings_is_read_and_has_its_button() {
    let (page, js) = (super::INDEX_HTML, super::APP_JS);
    let start = page.find("id=\"st-h-machine\"").expect("Settings");
    let mut fields = 0;
    for tag in page[start..].split('<').skip(1) {
        if !(tag.starts_with("input") || tag.starts_with("select")) {
            continue;
        }
        let Some(id) = tag
            .split("id=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
        else {
            continue;
        };
        fields += 1;
        // Named whole, or by a loop over the last word of a section's fields.
        let loops = id
            .rsplit_once('-')
            .is_some_and(|(section, _)| js.contains(&format!("'{section}-' +")));
        assert!(
            loops || js.contains(&format!("'{id}'")),
            "{id} is read by nothing"
        );
    }
    assert!(
        fields > 20,
        "only {fields} fields found: the test reads nothing"
    );
    for id in [
        "st-folder-save",
        "st-keep-save",
        "st-updates-save",
        "apply",
        "st-contribute-save",
        "st-pace-save",
        "st-copies-save",
        "st-places-save",
        "st-traces-save",
        "st-del-save",
    ] {
        assert!(page.contains(&format!("id=\"{id}\"")), "no button {id}");
        assert!(
            js.contains(&format!("$('{id}').addEventListener('click'")),
            "{id} does nothing"
        );
    }
}
