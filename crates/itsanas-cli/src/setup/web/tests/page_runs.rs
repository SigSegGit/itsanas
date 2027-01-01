//! The page's own functions, run by Node over a stub of the browser
//! (`stub-page.js`). Where there is no Node, only what each test reads in the
//! script is held.

use std::process::Command;

use serde_json::Value;

/// What `body` prints, run inside `script`, whose names it uses; none without
/// Node on this machine.
fn run(script: &str, body: &str) -> Option<Value> {
    let inside = script
        .trim_end()
        .strip_suffix("}());")
        .expect("the script is one function, closed at its end");
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("page.js");
    let whole = [
        include_str!("stub-page.js"),
        inside,
        "(async function () {",
        body,
        "}()).catch(function (e) { console.error(e); process.exit(1); });\n}());",
    ]
    .join("\n");
    std::fs::write(&file, whole).expect("script");
    let out = match Command::new("node").arg(&file).output() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("no node here: the page's functions are read, not run");
            return None;
        }
        out => out.expect("node"),
    };
    let said = String::from_utf8_lossy(&out.stdout);
    let wrong = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the page's script failed: {wrong}");
    Some(serde_json::from_str(said.trim()).unwrap_or_else(|_| panic!("{said}{wrong}")))
}

/// "Not done: 40", or why it was refused, stayed on the line for no time at
/// all: `busy`'s end cleared whatever was written since. Each of the four
/// requests that end in a `finally` is run, answered then refused.
/// Sabotage: clear the line whatever it says.
#[test]
fn red_team_what_a_request_came_to_stays_on_the_page() {
    let js = super::APP_JS;
    assert!(
        js.contains("if (line.textContent === wait) { line.textContent = ''; }"),
        "the end of a request erases the line it was answered on"
    );
    let Some(ends) = run(
        js,
        r"
        const done = { back: 2, trashed: 0, left: 40 };
        const groups = { stamp: 's', everything: { copies: 0, shots: 0, freed: 0 }, media: { copies: 0, freed: 0 }, groups: [], freed: 0 };
        const ends = {};
        $('st-rewind-when').value = '3600';
        const all = [
          ['rewind', 'st-rewind-said', function () { rewindShown = { at: 1, folder: '' }; return rewind(true); }],
          ['proof', 'st-proof', function () { return proof(true); }],
          ['activity', 'st-activity-said', activity],
          ['duplicates', 'st-duplicates-said', duplicates],
        ];
        for (const one of all) {
          let rounds = 0;
          answers = function (path) {
            if (path === '/api/rewind') { rounds += 1; return rounds === 1 ? done : { back: 0, trashed: 0, left: 40 }; }
            if (path === '/api/proof') { return { whole: 0, part: 0, gone: 3, at: 1, names: [], compared: [] }; }
            if (path === '/api/activity') { return { rows: [], more: 7 }; }
            return groups;
          };
          await one[2]();
          const answered = $(one[1]).textContent;
          answers = function () { return new Error('it is not running'); };
          await one[2]();
          ends[one[0]] = [answered, $(one[1]).textContent];
        }
        print(ends);
        ",
    ) else {
        return;
    };
    for (name, came) in [
        ("rewind", "Not done: 40."),
        ("proof", "3 were not given back"),
        ("activity", "and 7 lines more"),
        (
            "duplicates",
            "No file of this account has the content of another.",
        ),
    ] {
        let said = |at: usize| ends[name][at].as_str().unwrap_or_default().to_owned();
        assert!(said(0).contains(came), "{name} says {:?}", said(0));
        assert_eq!(said(1), "it is not running", "{name}, refused");
    }
}

/// A delete for good asks who is there in a window; refused there, the page
/// said so and read the trash again at once, over it. Sabotage: read the trash
/// again without what the window came to.
#[test]
fn red_team_a_delete_refused_in_its_window_is_said_after_the_trash_is_read_again() {
    let js = super::APP_JS;
    assert!(
        js.contains("return trash(null, [], line.textContent);"),
        "the trash read again erases what the window came to"
    );
    let Some(said) = run(
        js,
        r"
        const setTimer = setTimeout;
        globalThis.setTimeout = function (act) { return setTimer(act, 0); };
        refreshSettings = async function () { return { run: { phase: 'failed', failed: { error: 'nobody confirmed' }, lines: [] } }; };
        answers = function (path, method) { return method === 'POST' ? { started: true } : { trashed: [], now: 0, said: '' }; };
        await trash('delete', ['a.txt']);
        print($('st-trash-said').textContent);
        ",
    ) else {
        return;
    };
    assert_eq!(said, "Not changed: nobody confirmed");
}

/// Of two photos alike, the one kept was thrown away from the viewer: the
/// group went on drawing it as kept, and its button sent the other after it.
/// And a group of three whose kept one left keeps another. Sabotage: leave the
/// groups as they were drawn; or offer to send away a group nothing is kept of.
#[test]
fn red_team_a_group_whose_kept_photo_was_deleted_does_not_send_the_last_one() {
    let js = super::super::photos::JS;
    assert!(
        js.contains("group.left(there);")
            && js.contains("away.disabled = n === 0 || n === rows.length;"),
        "a group of photos alike outlives the photos it was drawn with"
    );
    let Some(seen) = run(
        js,
        r"
        const names = ['a.jpg', 'b.jpg', 'c.jpg', 'd.jpg', 'e.jpg'];
        let there = names;
        const rowOf = function (name) { return [name, 1000, 1700000000, 1, 0, name + '-key']; };
        answers = function (path, method, form) {
          if (path === '/api/photos') { return { photos: there.map(rowOf), moving: [], memories: [], albums: [] }; }
          if (path === '/api/photos/trash') {
            const gone = form.paths.split('\n');
            there = there.filter(function (name) { return !gone.includes(name); });
            return { days: 30 };
          }
          return {};
        };
        setupViewer();
        view = 'alike';
        await reload();
        drawAlike([['a.jpg', 'b.jpg'].map(rowOf), ['c.jpg', 'd.jpg', 'e.jpg'].map(rowOf)], false);
        const boxes = $('alike').children.slice();
        const throwAway = async function (box) {
          box.all(function (one) { return one.className === 'see'; })[0].click();
          $('viewer-trash').click();
          await settled();
          $('viewer-close').click();
        };
        const sends = function (box) {
          return box.all(function (one) { return one.tagName === 'BUTTON' && one.textContent.includes('trash'); })[0];
        };
        await throwAway(boxes[0]);
        const left = $('alike').children.length;
        if (boxes[0].parentElement) { sends(boxes[0]).click(); }
        await settled();
        await throwAway(boxes[1]);
        const said = sends(boxes[1]).textContent;
        const kept = boxes[1].all(function (one) { return one.type === 'checkbox' && one.checked; }).length;
        boxes[1].all(function (one) { return one.type === 'checkbox'; }).forEach(function (tick) { tick.checked = false; tick.fire('change'); });
        print({ left: left, there: there, said: said, kept: kept, off: sends(boxes[1]).disabled });
        ",
    ) else {
        return;
    };
    assert_eq!(
        seen["there"],
        serde_json::json!(["b.jpg", "d.jpg", "e.jpg"]),
        "{seen}"
    );
    assert_eq!(seen["left"], 1, "a group of one photo stayed: {seen}");
    assert_eq!(
        (&seen["said"], &seen["kept"]),
        (&"Put 1 in the trash".into(), &1.into())
    );
    assert_eq!(seen["off"], true, "a whole group can be sent away: {seen}");
}

/// Setup stopped on an answer, and after "Try again" the way back to it did
/// nothing. The page of the question that failed is shown, and Back works from
/// "Ready" too. Sabotage: look the page up among the questions alone; or open
/// "Ready" whatever failed.
#[test]
fn red_team_an_answer_setup_stopped_on_can_be_corrected() {
    let js = super::APP_JS;
    assert!(
        js.contains("const index = at < 0 ? QUESTION_PAGES.length : at;"),
        "Back does nothing from a page that is not a question"
    );
    let Some(seen) = run(
        js,
        r"
        answers = function (path) { return path === '/api/plan' ? [{ step: 'account', done: true, said: '' }] : {}; };
        const seen = {};
        for (const engine of ['pledge', 'verify']) {
          showFinal({ phase: 'failed', report: [], failed: { step: engine, title: '', error: '', remedy: '' } });
          await retry();
          seen[engine] = [current];
          await step(-1);
          seen[engine].push(current);
        }
        print(seen);
        ",
    ) else {
        return;
    };
    assert_eq!(seen["pledge"], serde_json::json!(["folder", "account"]));
    assert_eq!(seen["verify"], serde_json::json!(["connection", "folder"]));
}

/// The files kept on a phone that joins are what its offer and the others'
/// earn: lowered with the offer, and back with it, and what the person typed
/// is never raised. Sabotage: leave the box as it was suggested.
#[test]
fn red_team_the_files_kept_follow_the_offer_that_earns_them() {
    let js = super::APP_JS;
    assert!(
        js.contains("function keepWithin()"),
        "the keep stays as it was"
    );
    let Some(seen) = run(
        js,
        r"
        setupSpace({ split_own: 30, split_network: 70, joining_gb: 10, free_bytes: 90 * GIB, pledge_gb: 36, keep_gb: 15 });
        const at = function (offer) { $('pledge-slider').value = String(offer); $('pledge-slider').fire('input'); return $('keep').value; };
        const alone = [at(10), at(36)];
        answers = function () { return { pledge_gb: 16, keep_gb: 49, same_as_other_machines: false }; };
        await suggestSpace(100 * GIB);
        const joined = [$('keep').value, at(1)];
        $('keep').value = '20';
        $('keep').fire('input');
        const typed = at(36);
        $('keep').value = '';
        $('keep').fire('input');
        print({ alone: alone, joined: joined, typed: typed, all: at(1) });
        ",
    ) else {
        return;
    };
    assert_eq!(seen["alone"], serde_json::json!(["10", "15"]));
    assert_eq!(seen["joined"], serde_json::json!(["49", "43"]));
    assert_eq!(
        (&seen["typed"], &seen["all"]),
        (&"20".into(), &"".into()),
        "{seen}"
    );
}

/// "I was invited", read, said yes to: the name is then asked of the network
/// the invitation names, the account is a new one, and what starts the setup
/// carries the message and no coordinator or code of the page's own. Before the
/// yes nothing of it is used. Sabotage: count the invitation as soon as it is
/// read.
#[test]
fn red_team_an_invitation_counts_in_setup_only_after_a_yes() {
    let Some(ran) = run(
        super::APP_JS,
        r"
        const seen = { state: 'ok', name: 'alice', bytes: 2e11, until: 2e9, coordinator: 'c.example:1', official: false };
        answers = function (path) { return path === '/api/invited' ? seen : path === '/api/name' ? { taken: 'no' } : {}; };
        $('coordinator').value = 'usual.example:1';
        $('invite').value = 'code';
        initInvited({ host: {} });
        $('invited-text').value = 'the message';
        $('invited-look').click();
        await settled();
        const before = setupForm();
        $('remote-settings').checked = true;
        const allowed = setupForm().remoteSettings;
        $('remote-settings').checked = false;
        const said = $('invited-said').textContent;
        $('username').value = 'bob';
        $('invited-go').click();
        await checkName();
        const name = asked.filter(function (one) { return one.path === '/api/name'; }).pop().form;
        const after = setupForm();
        const hidden = [$('account-kind').hidden, $('coordinator-row').hidden, $('invite-row').hidden];
        seen.state = 'stranger';
        $('invited-look').click();
        await settled();
        const stranger = [$('invited-said').textContent, $('invited-yes').hidden];
        $('invited-no').click();
        print({ before: before, allowed: allowed, said: said, name: name, after: after, hidden: hidden, stranger: stranger, left: setupForm() });
        ",
    ) else {
        return;
    };
    let said = ran["said"].as_str().expect("said");
    assert!(
        said.contains("alice invites you") && said.contains("c.example:1"),
        "who invites, and another network than the usual one, are not said: {said}"
    );
    for (when, form) in [
        ("before a yes", &ran["before"]),
        ("after a no", &ran["left"]),
    ] {
        assert!(form.get("invitation").is_none(), "used {when}: {form}");
        assert_eq!(form["coordinator"], "usual.example:1", "{when}");
    }
    // What the other machines may do is sent when the person changed it.
    assert!(ran["before"].get("remoteSettings").is_none(), "{ran}");
    assert_eq!(ran["allowed"], "on", "{ran}");
    let after = &ran["after"];
    assert_eq!(after["invitation"], "the message");
    assert_eq!(
        (&after["account"], &after["username"]),
        (&"new".into(), &"bob".into())
    );
    assert!(after.get("coordinator").is_none() && after.get("invite").is_none());
    assert_eq!(ran["name"]["invitation"], "the message");
    assert_eq!(ran["hidden"], serde_json::json!([true, true, true]));
    assert_eq!(
        ran["stranger"][1], true,
        "a false invitation can be said yes to"
    );
}

/// A link opened while Settings is on screen behind another app is read and
/// shown once, and takes nothing before a yes. Sabotage: accept it as it comes.
#[test]
fn red_team_a_link_opened_over_settings_takes_nothing_before_a_yes() {
    let Some(ran) = run(
        super::APP_JS,
        r"
        const back = [];
        document.addEventListener = function (name, run) { if (name === 'visibilitychange') { back.push(run); } };
        const list = { invitations: [], offered: 0, given: 0, promised: 0, showing: [], made: null };
        let link = null;
        answers = function (path) {
          return path === '/api/state' ? { host: { invitation: link } }
            : path === '/api/invited' ? { state: 'ok', name: 'alice', bytes: 1e9, until: 2e9, official: true } : list; };
        initInvite({ host: {} });
        const shown = async function () { back.forEach(function (run) { run(); }); await settled(); };
        await shown();
        const none = $('st-invited-text').value;
        link = 'itsanas://join#ABC';
        await shown();
        await shown();
        const count = function (path) { return asked.filter(function (one) { return one.path === path && one.method === 'POST'; }).length; };
        const before = [count('/api/invited'), count('/api/invite'), $('st-invited-yes').hidden, $('st-invited-said').textContent];
        $('st-invited-go').click();
        await settled();
        print({ none: none, before: before, after: count('/api/invite'), answered: count('/api/host') });
        ",
    ) else {
        return;
    };
    assert!(ran["none"].as_str().is_none_or(str::is_empty), "{ran}");
    let before = &ran["before"];
    assert_eq!((&before[0], &before[1]), (&1.into(), &0.into()), "{ran}");
    assert_eq!(before[2], false, "{ran}");
    assert!(before[3].as_str().expect("said").contains("alice"), "{ran}");
    assert_eq!((&ran["after"], &ran["answered"]), (&1.into(), &1.into()));
}

/// The message holds what a person with nothing needs, the link last and whole,
/// in the language of the page; and who joined is drawn, with the button that
/// ends it. A name is written as it is: `$&` in one is not a pattern. Sabotage:
/// leave the link out of the message.
#[test]
fn an_invitation_made_is_a_message_ready_to_send() {
    let Some(ran) = run(
        super::APP_JS,
        r"
        globalThis.DOMParser = function () { return { parseFromString: function () { return { documentElement: element('svg') }; } }; };
        document.importNode = function (node) { return node; };
        const list = { invitations: [
          { id: 'a', word: 'Bob', bytes: 1e9, until: 2e9, state: 'joined', name: 'bo$&b', others: ['eve'] },
          { id: 'b', word: '', bytes: 1e9, until: 2e9, state: 'waiting', name: null, others: [] },
          { id: 'c', word: '', bytes: 1e9, until: 2e9, state: 'back', name: null, others: [] }],
          offered: 1e12, given: 1e9, promised: 1e9, showing: [{ name: 'zoe', bytes: 1e9, older: true }],
          made: { link: 'itsanas://join#ABC', qr: '<svg/>', name: 'alice', bytes: 2e11, until: 2e9, install: 'the page', command: 'the command' } };
        answers = function () { return list; };
        await invitations({ action: 'new' }, 'Ready');
        const rows = $('st-invite-list').children.map(function (row) {
          return row.textContent + row.children.map(function (one) { return one.textContent; }).join('|'); });
        print({ message: $('st-invite-text').textContent, rows: rows, drawn: $('st-invite-qr').children.length,
          showing: $('st-invited-list').children.length });
        ",
    ) else {
        return;
    };
    let message = ran["message"].as_str().expect("a message");
    assert!(message.ends_with("\nitsanas://join#ABC"), "{message}");
    for part in ["alice", "the page", "the command"] {
        assert!(message.contains(part), "{part} is missing: {message}");
    }
    let row = |at: usize| ran["rows"][at].as_str().expect("a row").to_owned();
    assert!(row(0).contains("bo$&b") && row(0).contains("eve") && row(0).contains("Give no more"));
    assert!(row(1).contains("Take back"));
    assert!(!row(2).contains("Take back"));
    assert_eq!((&ran["drawn"], &ran["showing"]), (&1.into(), &1.into()));
}

/// THE LOSS: a photo put in the trash comes back at once, as the copy its
/// shared album holds; or the person is not told that others lose it too. An
/// album to look at offers no change, and what is offered is answered in one
/// click. Sabotage: send the paths shown alone.
#[test]
fn red_team_a_photo_deleted_in_the_gallery_leaves_its_shared_album_and_says_so() {
    let js = super::super::photos::JS;
    assert!(
        js.contains("filesOf(rows).concat(copies"),
        "the copy of a shared album stays"
    );
    let Some(seen) = run(
        js,
        r"
        drawInSight = function () { /* nothing is in sight */ };
        const said = [];
        globalThis.confirm = function (text) { said.push(text); return true; };
        const lisbon = { with: [{ id: 'aa', name: 'bob', gives: true, may_edit: true }], add: true };
        const rome = { with: [{ id: 'bb', name: 'carol', gives: false, may_edit: false }], add: false };
        answers = function (path) {
          if (path === '/api/photos') {
            return { photos: [['a.jpg', 1, 0, 1, 0, 'k'], ['b.jpg', 1, 0, 1, 0, 'l']], moving: [], memories: [],
              albums: [['x', 'Lisbon', [0], lisbon], ['y', 'Rome', [1], rome]], also: [[0, ['Albums/Lisbon/a.jpg']]] };
          }
          if (path === '/api/photos/trash') { return { gone: 2, days: 30 }; }
          return { offers: [], shares: [], said: '' };
        };
        await reload();
        await discard([shots[0]]);
        await discard([shots[1]]);
        const sent = asked.filter(function (one) { return one.path === '/api/photos/trash'; }).map(function (one) { return one.form.paths; });
        openAlbum = 'x'; draw();
        const lisbonShows = [$('album-shared').textContent, $('album-share').hidden, $('album-stop').hidden];
        openAlbum = 'y'; draw();
        const romeShows = [$('album-shared').textContent, $('album-share').hidden, $('chosen-out').hidden];
        drawOffers({ offers: [{ id: 'cc', name: 'dave', folder: 'Oslo' }] });
        $('offers').querySelector('button').click();
        await settled();
        print({ said: said, sent: sent, lisbon: lisbonShows, rome: romeShows, last: asked[asked.length - 1].form, left: $('offers').hidden });
        ",
    ) else {
        return;
    };
    let sent = serde_json::json!(["a.jpg\nAlbums/Lisbon/a.jpg", "b.jpg"]);
    assert_eq!(seen["sent"], sent, "{seen}");
    let told = |at: usize| seen["said"][at].as_str().unwrap_or_default().to_owned();
    assert!(told(0).contains("shared albums") && !told(1).contains("shared albums"));
    let lisbon = serde_json::json!(["Shared with bob, who can add photos.", false, false]);
    assert_eq!(seen["lisbon"], lisbon);
    let rome = serde_json::json!(["From carol, to look at.", true, true]);
    assert_eq!(seen["rome"], rome);
    assert_eq!(
        seen["last"],
        serde_json::json!({ "action": "accept", "id": "cc" })
    );
    assert_eq!(seen["left"], true);
}

/// The mailed code goes with a recovery from the network's copy and with
/// nothing else, its button names the account typed, and a setup that stopped
/// forgets it: it opens once. Sabotage: send it for a recovery from the
/// words; keep it for the next try.
#[test]
fn red_team_a_mailed_code_goes_with_the_network_s_copy_and_is_forgotten_once_used() {
    let Some(ran) = run(
        super::APP_JS,
        r"
        const code = 'If this account has an email address, a code was just mailed to it.';
        answers = function (path) { return path === '/api/recovery-code' ? { said: code } : path === '/api/plan' ? [] : {}; };
        accountKind = function () { return 'join'; };
        $('coordinator').value = 'c.example:1';
        await mailCode();
        const nameless = [asked.length, $('mail-code-said').textContent];
        $('username').value = 'camille';
        await mailCode();
        const sent = asked.pop();
        const said = $('mail-code-said').textContent;
        $('mailed-code').value = ' 01234567 ';
        const words = setupForm();
        $('recover-escrow').checked = true;
        const copy = setupForm();
        await retry();
        print({ nameless: nameless, sent: [sent.path, sent.form], said: said, words: words, copy: copy, after: setupForm() });
        ",
    ) else {
        return;
    };
    assert_eq!(ran["nameless"][0], 0, "a code asked for nobody: {ran}");
    let asked = serde_json::json!(["/api/recovery-code", { "username": "camille", "coordinator": "c.example:1" }]);
    assert_eq!(ran["sent"], asked);
    assert!(
        ran["said"].as_str().expect("said").contains("just mailed"),
        "{ran}"
    );
    assert_eq!(ran["words"]["mailed_code"], Value::Null, "{ran}");
    assert_eq!(ran["copy"]["mailed_code"], "01234567", "{ran}");
    assert_eq!(ran["after"]["mailed_code"], Value::Null, "{ran}");
}

/// The apps open the page at a folder, with its key in the same address: the
/// key read first emptied it, and the list was shown instead. A folder ticked is
/// moved from where it was ticked. Sabotage: read the key first; or say nothing
/// of where.
#[test]
fn red_team_the_page_opens_at_the_folder_it_was_asked_for() {
    let Some(ran) = run(
        crate::setup::web::private::JS,
        r"
        const id = 'ab'.repeat(16);
        globalThis.history = { replaceState: function () { location.hash = ''; } };
        globalThis.sessionStorage = { getItem: function () { return ''; }, setItem: function () { /* kept */ } };
        setupLanguage = function () { /* English */ };
        location.hash = '#t=' + 'c'.repeat(32) + '&folder=' + id;
        answers = function (path) {
          if (path === '/api/private/chosen') { return { chosen: [] }; }
          if (path === '/api/private/files') { return { files: [['f1', 'a/x/1', 1, 1, true, null], ['f2', 'c', 1, 1, true, null]] }; }
          return { folders: [{ id: id, title: 'Papers', open: true, files: 2, bytes: 2 }], hides_new: false, saves: true };
        };
        start();
        await settled();
        const opened = asked.filter(function (one) { return one.path === '/api/private/files'; }).map(function (one) { return one.form.id; });
        const box = $('files').children[0].all(function (one) { return one.type === 'checkbox'; })[0];
        box.checked = true;
        box.fire('change');
        askText = async function () { return 'b'; };
        await moveTo();
        const moved = asked.filter(function (one) { return one.path === '/api/private/move'; })[0].form;
        print({ opened: opened, id: id, moved: moved });
        ",
    ) else {
        return;
    };
    assert_eq!(ran["opened"][0], ran["id"], "{ran}");
    assert_eq!(ran["moved"]["from"], "", "{ran}");
    assert_eq!(ran["moved"]["files"], "f1", "{ran}");
}
