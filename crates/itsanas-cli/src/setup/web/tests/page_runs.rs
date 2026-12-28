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
