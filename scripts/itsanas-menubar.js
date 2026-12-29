// A menu-bar item for one ITSaNAS node on macOS.
//
//   osascript -l JavaScript scripts/itsanas-menubar.js [NAME]
//
// install/macos.sh copies this to ~/.local/share/itsanas/ and starts it at each
// login through ~/Library/LaunchAgents/net.itsanas.menubar[.NAME].plist;
// install/clean.sh removes it. Its siblings draw the same menu:
// scripts/itsanas-tray.ps1 (Windows) and scripts/itsanas-tray.py (Linux).
//
// JavaScript for Automation with the Objective-C bridge, run by osascript,
// which every Mac has: an NSStatusItem whose title is a coloured dot, the
// menu, and NSApplication's run loop to keep it alive. Measured against the
// alternative HANDOVER §8 0w (5) named -- a small Swift app built by
// macos.sh -- this needs no Xcode, no build step and no signing, and the
// osascript binary that runs it is Apple's. The cost: no unit tests on a
// Mac, so the menu itself is built by plain functions that run under node too.
// `node scripts/itsanas-menubar.js --describe 'paused 60'` prints the menu
// without a Mac, and scripts/check-installers.sh compares that text with the
// two other trays'.
//
// It draws what `itsanas status --brief` says (every 30 s) and runs `itsanas
// [--instance NAME] ...` for every entry: no logic of its own beyond drawing.
// Never wait on a long command here -- the menu bar would freeze: `settings`
// serves a page for as long as it is open, so it is started in the
// background; `signout` too, and a timer reports how it ended; `signin` asks
// for the passphrase, so it opens in Terminal.

'use strict';

// The words of the two dialogs, the same on every platform.
var PAUSE_WORDS = 'Nothing is lost: what you change here waits until syncing resumes, and what ' +
    'your other machines change waits for you. This machine keeps hosting for the others.';
var SIGNOUT_WORDS = 'This stops ITSaNAS on this machine and forgets the passphrase here, so it no ' +
    'longer starts by itself.\n\nYour files, and the data this machine keeps for other people, ' +
    'stay on this disk. While signed out it does not sync, and the others cannot check what it ' +
    'keeps for them.\n\nTo come back, choose Sign in... and type your passphrase.';
var REMOVE_WORDS = 'This hands what this machine keeps for other people to other machines (up to 30 minutes, in a window that shows the progress), then removes this machine from the account. ITSaNAS no longer starts here.\n\nYour synced folder stays. To delete this machine\'s ITSaNAS data afterwards, run install/clean with the purge option the window names.';

// What a node whose files are not where they should be yet is told (MVP.md
// test L), in the menu and in the one notification it gets.
var EXPOSED_ADVICE = 'Add a machine to this account, or keep its other machines on, so copies exist elsewhere.';
// What a node that has reached no other machine for hours is told
// (ARCHITECTURE §7), in the menu and in its one notification.
var HELD_ADVICE = 'Open Settings to let them go or put them back as they were.';
var FAILING_ADVICE = 'itsanas status says which.';
var LOW_DISK_ADVICE = 'Free some room: writes fail when the disk is full.';
// A promise to others broken: said at once, and again every 12 hours while it
// lasts, since one notification is easy to miss (field report 2026-12-06).
var SHORT_ADVICE = 'Free some room on this disk, or lower the pledge in Settings.';
var UNWRITABLE_ADVICE = 'Check this disk: itsanas status says why, and Settings says what to do.';
var REMIND_AFTER = 43200;
// One machine silent: said once, quietly, not again while it stays silent.
var UNSEEN_ADVICE = 'Turn it on, or check that it is online.';
var ISOLATED_ADVICE = "Check that this machine is online, and that the account's other machines are on.";

var COLOURS = {
    green: [46, 160, 67],
    blue: [47, 111, 235],
    orange: [230, 140, 20],
    red: [210, 45, 45],
    grey: [140, 140, 140]
};

var EVERY = [
    ['1 min', '1m', '1 min'],
    ['5 min', '5m', '5 min'],
    ['15 min', '15m', '15 min'],
    ['1 hour', '1h', '1 h'],
    ['Automatic', 'auto', 'auto']
];

var PAUSES = [
    ['For 1 hour', ['pause', '--for', '1h'], 'for 1 hour'],
    ['For 8 hours', ['pause', '--for', '8h'], 'for 8 hours'],
    ['Until I resume', ['pause'], 'until you resume it']
];

// ------------------------------------------------------------------ the model

function formatAge(seconds) {
    if (seconds === null) { return ''; }
    if (seconds < 120) { return ' (' + seconds + ' s ago)'; }
    if (seconds < 7200) { return ' (' + Math.floor(seconds / 60) + ' min ago)'; }
    return ' (' + Math.floor(seconds / 3600) + ' h ago)';
}

// `status --brief` is "WORD [AGE]"; anything else is unknown.
function splitBrief(brief) {
    var parts = String(brief || '').trim().split(/\s+/);
    if (!parts[0]) { return ['unknown', null]; }
    var age = parts.length > 1 && /^\d+$/.test(parts[1]) ? parseInt(parts[1], 10) : null;
    return [parts[0], age];
}

// `exposed AGE HAVE WANT`: the copies elsewhere and the copies wanted.
function copiesOf(brief) {
    var parts = String(brief || '').trim().split(/\s+/);
    if (parts.length >= 4 && parts[0] === 'exposed' && /^\d+$/.test(parts[2]) && /^\d+$/.test(parts[3])) {
        return [parseInt(parts[2], 10), parseInt(parts[3], 10)];
    }
    return null;
}

// `isolated AGE SILENT`: how long no round has reached another machine.
function silentOf(brief) {
    var parts = String(brief || '').trim().split(/\s+/);
    if (parts.length >= 3 && parts[0] === 'isolated' && /^\d+$/.test(parts[2])) {
        return parseInt(parts[2], 10);
    }
    return null;
}

// `held AGE COUNT`: files of the folder that changed at once, held for an answer.
function heldOf(brief) {
    var parts = String(brief || '').trim().split(/\s+/);
    if (parts.length >= 3 && parts[0] === 'held' && /^\d+$/.test(parts[2])) {
        return parseInt(parts[2], 10);
    }
    return null;
}

// `failing AGE COUNT`: machines that failed their last storage challenge.
function failingOf(brief) {
    var parts = String(brief || '').trim().split(/\s+/);
    if (parts.length >= 3 && parts[0] === 'failing' && /^\d+$/.test(parts[2])) {
        return parseInt(parts[2], 10);
    }
    return null;
}

// `lowdisk AGE FREE`: the free bytes of a disk below the reserve, in MB.
function lowDiskOf(brief) {
    var parts = String(brief || '').trim().split(/\s+/);
    if (parts.length >= 3 && parts[0] === 'lowdisk' && /^\d+$/.test(parts[2])) {
        return Math.floor(parseInt(parts[2], 10) / 1048576);
    }
    return null;
}

// `unseen AGE SILENT MACHINE`: a machine of the account unheard for over 30 hours.
function unseenOf(brief) {
    var parts = String(brief || '').trim().split(/\s+/);
    if (parts.length >= 4 && parts[0] === 'unseen' && /^\d+$/.test(parts[2])) {
        return [parseInt(parts[2], 10), parts.slice(3).join(' ')];
    }
    return null;
}

// Hours, then days: the shortest silence said is six hours.
function formatSilence(seconds) {
    if (seconds < 48 * 3600) { return Math.floor(seconds / 3600) + ' h'; }
    return Math.floor(seconds / 86400) + ' days';
}

// The state as the status line and the tooltip say it.
function stateWords(brief) {
    if (splitBrief(brief)[0] === 'twin') { return "another disk holds this machine's identity: it writes nothing (itsanas status says what to do)"; }
    if (splitBrief(brief)[0] === 'catching-up') { return "back after a long silence, catching up with the account's other machines"; }
    var held = heldOf(brief);
    if (held !== null) { return held + ' files changed at once: Settings asks what to do'; }
    var silent = silentOf(brief);
    if (silent !== null) { return 'not synced with any machine for ' + formatSilence(silent); }
    if (splitBrief(brief)[0] === 'unwritable') { return 'its vault cannot be written (itsanas status says why)'; }
    var failing = failingOf(brief);
    if (failing !== null) { return failing + ' machine(s) failed a storage check (itsanas status says which)'; }
    var low = lowDiskOf(brief);
    if (low !== null) { return 'only ' + low + ' MB free on its disk'; }
    var unseen = unseenOf(brief);
    if (unseen !== null) { return unseen[1] + ' not seen for ' + formatSilence(unseen[0]) + ': its files since then are not backed up here'; }
    if (splitBrief(brief)[0] === 'short') { return 'its disk no longer has room for what it promised to others'; }
    var copies = copiesOf(brief);
    if (copies === null) { return splitBrief(brief)[0]; }
    if (copies[0] === 0) { return 'only on this machine (0 of ' + copies[1] + ' copies elsewhere)'; }
    return 'not safe yet (' + copies[0] + ' of ' + copies[1] + ' copies elsewhere)';
}

// The notification when `brief` follows `previous`, or null: once when a node
// becomes exposed, again only if it loses a copy. A menu bar item just
// started has no previous, so a person logging in is told once. The same
// for a node that reaches nobody: once, when it starts.
function notice(previous, brief, label, saidAgo, silenceSaid) {
    // One machine silent: said once, whatever the reminder below says.
    var unseen = unseenOf(brief);
    if (unseen !== null) {
        if ((silenceSaid || []).indexOf(unseen[1]) >= 0) { return null; }
        return label + ': ' + stateWords(brief) + '. ' + UNSEEN_ADVICE;
    }
    // Still wrong 12 hours after it was said: said again.
    if ((saidAgo || 0) >= REMIND_AFTER) { previous = ''; }
    var held = heldOf(brief);
    if (held !== null) {
        if (heldOf(previous) !== null) { return null; }
        return label + ': ' + held + ' files changed at once, and wait before going to your other machines. ' + HELD_ADVICE;
    }
    var silent = silentOf(brief);
    if (silent !== null) {
        if (silentOf(previous) !== null) { return null; }
        return label + ': not synced with any machine for ' + formatSilence(silent) + '. ' + ISOLATED_ADVICE;
    }
    var failing = failingOf(brief);
    if (failing !== null) {
        var failedBefore = failingOf(previous);
        if (failedBefore !== null && failedBefore >= failing) { return null; }
        return label + ': ' + failing + ' machine(s) failed a storage check: what they hold no longer counts as a copy. ' + FAILING_ADVICE;
    }
    if (splitBrief(brief)[0] === 'unwritable') {
        if (splitBrief(previous)[0] === 'unwritable') { return null; }
        return label + ': its disk refuses every write: what it keeps for others fails. ' + UNWRITABLE_ADVICE;
    }
    var low = lowDiskOf(brief);
    if (low !== null) {
        if (lowDiskOf(previous) !== null) { return null; }
        return label + ': only ' + low + ' MB free on its disk. ' + LOW_DISK_ADVICE;
    }
    if (splitBrief(brief)[0] === 'short') {
        if (splitBrief(previous)[0] === 'short') { return null; }
        return label + ': its disk no longer has room for what it promised to others. ' + SHORT_ADVICE;
    }
    var now = copiesOf(brief);
    if (now === null) { return null; }
    var before = copiesOf(previous);
    if (before !== null && before[0] <= now[0]) { return null; }
    if (now[0] === 0) { return label + ': your files are only on this machine. ' + EXPOSED_ADVICE; }
    return label + ': your files are not safe yet, ' + now[0] + ' of ' + now[1] + ' copies elsewhere. ' + EXPOSED_ADVICE;
}

// The machines whose silence was said, once `brief` was told: forgotten when
// all is well again, kept through a pause or a sleep of this one.
function silenceAfter(brief, silenceSaid) {
    var unseen = unseenOf(brief);
    if (unseen !== null) { return silenceSaid.concat([unseen[1]]).slice(-50); }
    return splitBrief(brief)[0] === 'healthy' ? [] : silenceSaid;
}

function colour(state, brief) {
    // On this disk and nowhere else: the colour of a stopped node, because it
    // is the same loss when this disk goes.
    if (state === 'exposed' && (copiesOf(brief) || [0])[0] === 0) { return 'red'; }
    var known = { healthy: 'green', paused: 'blue', 'catching-up': 'blue', stopped: 'red', twin: 'red', departed: 'red', 'signed-out': 'grey' };
    return Object.prototype.hasOwnProperty.call(known, state) ? known[state] : 'orange';
}

// `itsanas interval` says "every 5 min (set with ...)" or "auto: ...".
function currentEvery(line) {
    var found = /^every (.+?) \(/.exec(line || '');
    if (found) { return found[1]; }
    return String(line || '').indexOf('auto') === 0 ? 'auto' : '';
}

function entry(kind, text, action, flags) {
    flags = flags || {};
    return {
        kind: kind,
        text: text,
        action: action === undefined ? null : action,
        confirm: !!flags.confirm,
        checked: !!flags.checked,
        children: flags.children || []
    };
}

// What `itsanas space --brief` said, one status entry per line.
function usageLines(usage) {
    return (usage || '').split('\n').map(function (line) { return line.trim(); })
        .filter(function (line) { return line.length > 0; });
}

function menuModel(brief, intervalLine, label, usage) {
    var split = splitBrief(brief);
    var state = split[0];
    var items = [
        entry('item', 'Open the synced folder', 'open-folder'),
        entry('status', label + ': ' + stateWords(brief) + formatAge(split[1]))
    ];
    if (copiesOf(brief) !== null) { items.push(entry('status', EXPOSED_ADVICE)); }
    if (silentOf(brief) !== null) { items.push(entry('status', ISOLATED_ADVICE)); }
    if (splitBrief(brief)[0] === 'short') { items.push(entry('status', SHORT_ADVICE)); }
    if (splitBrief(brief)[0] === 'unwritable') { items.push(entry('status', UNWRITABLE_ADVICE)); }
    usageLines(usage).forEach(function (line) { items.push(entry('status', line)); });
    items.push(entry('sep', ''));
    if (state === 'signed-out') {
        items.push(entry('item', 'Sign in...', ['signin']));
    } else {
        if (state === 'paused') {
            items.push(entry('item', 'Resume syncing', ['resume']));
        } else {
            items.push(entry('menu', 'Pause syncing', null, {
                children: PAUSES.map(function (pause) {
                    return entry('item', pause[0], pause[1], { confirm: true });
                })
            }));
        }
        items.push(entry('item', 'Sync now', ['sync-now']));
        var now = currentEvery(intervalLine);
        items.push(entry('menu', 'Sync every', null, {
            children: EVERY.map(function (every) {
                return entry('item', every[0], ['interval', every[1]], { checked: now === every[2] });
            })
        }));
        items.push(entry('sep', ''));
        items.push(entry('item', 'Photos...', ['photos']));
        items.push(entry('item', 'Settings...', ['settings']));
        items.push(entry('item', 'Copy this account to a USB key...', ['settings', '--section', 'key']));
        items.push(entry('item', 'Sign out...', ['signout'], { confirm: true }));
        items.push(entry('item', 'Remove this machine...', ['leave'], { confirm: true }));
    }
    items.push(entry('sep', ''));
    items.push(entry('item', 'Open the log', 'open-log'));
    items.push(entry('item', 'Restart', 'restart'));
    items.push(entry('item', 'Quit the icon', 'quit'));
    return items;
}

// `itsanas update --brief`: the kind (ready, busy, fresh, updated) its first
// line begins with, and its lines, whose texts are drawn as they come.
function updateLines(update) { return (update || '').split('\n').filter(function (line) { return line.length > 0; }); }
function updateKind(update) { return (updateLines(update)[0] || '').split(' ')[0]; }

// What an update adds at the top of the menu: one press installs it.
function updateEntries(update, lang) {
    var lines = updateLines(update);
    var kind = updateKind(update);
    if (lines.length < 2) { return []; }
    if (kind === 'ready') { return [entry('item', lines[1], ['update', '--lang', lang]), entry('sep', '')]; }
    if (kind === 'busy') { return [entry('status', lines[1]), entry('sep', '')]; }
    if (kind === 'fresh' || kind === 'updated') {
        return [entry('item', lines[1], ['settings', '--section', 'news']), entry('sep', '')];
    }
    return [];
}

// The notification of an update: once per version ready, and once for what is
// new (`fresh`, until the menu bar says it told).
function updateNotice(previous, update) {
    var lines = updateLines(update);
    var kind = updateKind(update);
    if ((kind !== 'ready' && kind !== 'fresh') || lines.length < 3) { return null; }
    return updateLines(previous)[0] === lines[0] ? null : lines[2];
}

function cliArgs(instance, argv) {
    return (instance ? ['--instance', instance] : []).concat(argv);
}

// One line per entry, in the format the other trays print.
function describe(items, instance, indent) {
    indent = indent || '';
    var lines = [];
    items.forEach(function (item) {
        if (item.kind === 'sep') {
            lines.push(indent + '---');
        } else if (item.kind === 'status') {
            lines.push(indent + 'status ' + item.text);
        } else if (item.kind === 'menu') {
            lines.push(indent + 'menu ' + item.text);
            lines = lines.concat(describe(item.children, instance, indent + '  '));
        } else {
            var action = Array.isArray(item.action)
                ? 'itsanas ' + cliArgs(instance, item.action).join(' ')
                : item.action;
            lines.push(indent + 'item ' + item.text + ' -> ' + action +
                (item.checked ? ' [checked]' : '') + (item.confirm ? ' [confirm]' : ''));
        }
    });
    return lines;
}

function labelFor(instance) {
    return instance ? 'ITSaNAS ' + instance : 'ITSaNAS';
}

function parseArguments(argv) {
    var parsed = { instance: '', brief: null, interval: '', describing: false, previous: '', saidAgo: 0, usage: '', update: '', previousUpdate: '' };
    for (var i = 0; i < argv.length; i++) {
        if (argv[i] === '--describe' && i + 1 < argv.length) {
            parsed.brief = argv[++i];
            parsed.describing = true;
        } else if (argv[i] === '--interval' && i + 1 < argv.length) {
            parsed.interval = argv[++i];
        } else if (argv[i] === '--previous' && i + 1 < argv.length) {
            parsed.previous = argv[++i];
        } else if (argv[i] === '--said-ago' && i + 1 < argv.length) {
            parsed.saidAgo = parseInt(argv[++i], 10) || 0;
        } else if (argv[i] === '--usage' && i + 1 < argv.length) {
            parsed.usage = argv[++i];
        } else if (argv[i] === '--update' && i + 1 < argv.length) {
            parsed.update = argv[++i];
        } else if (argv[i] === '--previous-update' && i + 1 < argv.length) {
            parsed.previousUpdate = argv[++i];
        } else {
            parsed.instance = argv[i];
        }
    }
    return parsed;
}

function describeMain(argv) {
    var parsed = parseArguments(argv);
    var label = labelFor(parsed.instance);
    var said = notice(parsed.previous, parsed.brief, label, parsed.saidAgo, silenceAfter(parsed.previous, []));
    var updated = updateNotice(parsed.previousUpdate, parsed.update);
    var lines = ['icon ' + colour(splitBrief(parsed.brief)[0], parsed.brief)]
        .concat(said ? ['notice ' + said] : [])
        .concat(updated ? ['notice ' + updated] : [])
        .concat(describe(updateEntries(parsed.update, 'en'), parsed.instance))
        .concat(describe(menuModel(parsed.brief, parsed.interval, labelFor(parsed.instance), parsed.usage), parsed.instance));
    return lines.join('\n');
}

// ----------------------------------------------------------- the menu bar

// Single quotes for sh, with any quote inside closed, escaped and reopened.
function quote(text) {
    return "'" + String(text).replace(/'/g, "'\\''") + "'";
}

// osascript calls this with the arguments after the script's path.
// eslint-disable-next-line no-unused-vars
function run(argv) {
    ObjC.import('Cocoa');
    var parsed = parseArguments(argv);
    if (parsed.describing) { return describeMain(argv); }
    var instance = parsed.instance;
    var label = labelFor(instance);
    var shell = Application.currentApplication();
    shell.includeStandardAdditions = true;
    var home = ObjC.unwrap($.NSHomeDirectory());
    var files = $.NSFileManager.defaultManager;

    function sh(command) {
        try {
            return { ok: true, out: shell.doShellScript(command, { alteringLineEndings: false }) };
        } catch (error) {
            return { ok: false, out: String(error.message || error) };
        }
    }

    // ITSANAS_BIN, else where macos.sh puts it, else Homebrew's places: a
    // LaunchAgent's PATH is /usr/bin:/bin:/usr/sbin:/sbin and nothing more.
    var exe = ObjC.unwrap($.NSProcessInfo.processInfo.environment.objectForKey('ITSANAS_BIN')) || '';
    [home + '/.local/bin/itsanas', '/opt/homebrew/bin/itsanas', '/usr/local/bin/itsanas'].forEach(function (path) {
        if (!exe && files.isExecutableFileAtPath(path)) { exe = path; }
    });
    exe = exe || 'itsanas';

    function cli(argv) {
        return [exe].concat(cliArgs(instance, argv)).map(quote).join(' ');
    }

    function itsanas(argv) {
        var done = sh(cli(argv) + ' </dev/null 2>/dev/null');
        return done.ok ? done.out : null;
    }

    var app = $.NSApplication.sharedApplication;
    // An accessory (1, NSApplicationActivationPolicyAccessory): a menu-bar
    // item, no Dock icon, no menu of its own.
    app.setActivationPolicy(1);

    function alert(text, withCancel) {
        app.activateIgnoringOtherApps(true);
        var box = $.NSAlert.alloc.init;
        box.messageText = label;
        box.informativeText = text;
        box.addButtonWithTitle('OK');
        if (withCancel) { box.addButtonWithTitle('Cancel'); }
        // 1000 is NSAlertFirstButtonReturn, written out: an enum the bridge
        // does not know reads as undefined, and every answer as Cancel.
        return box.runModal === 1000;
    }

    // -1 is NSVariableStatusItemLength: as wide as the dot.
    var statusItem = $.NSStatusBar.systemStatusBar.statusItemWithLength(-1);
    var actions = [];
    var pending = null;

    function dot(name) {
        var rgb = COLOURS[name];
        var paint = $.NSColor.colorWithSRGBRedGreenBlueAlpha(rgb[0] / 255, rgb[1] / 255, rgb[2] / 255, 1);
        var attributes = $.NSDictionary.dictionaryWithObjectForKey(paint, $.NSForegroundColorAttributeName);
        return $.NSAttributedString.alloc.initWithStringAttributes('●', attributes);
    }

    function addEntries(menu, items, target) {
        items.forEach(function (item) {
            if (item.kind === 'sep') {
                menu.addItem($.NSMenuItem.separatorItem);
                return;
            }
            // An item with no action is drawn disabled: the status line.
            var shown = $.NSMenuItem.alloc.initWithTitleActionKeyEquivalent(
                item.text, item.kind === 'item' ? 'choose:' : null, '');
            if (item.kind === 'menu') {
                var sub = $.NSMenu.alloc.initWithTitle(item.text);
                addEntries(sub, item.children, target);
                shown.submenu = sub;
            } else if (item.kind === 'item') {
                shown.target = target;
                shown.tag = actions.length;
                actions.push(item);
                if (item.checked) { shown.state = 1; }
            }
            menu.addItem(shown);
        });
    }

    var target;

    var lastBrief = '';
    var silenceSaid = [];
    var lastSaidAt = 0;
    var usage = '';
    var polls = 0;
    var updateSaid = '';
    var lastUpdate = '';
    var lang = ObjC.unwrap($.NSLocale.preferredLanguages.objectAtIndex(0)).slice(0, 2);

    function readUpdate() {
        updateSaid = itsanas(['update', '--brief', '--lang', lang]) || '';
        var kind = updateKind(updateSaid);
        var told = updateNotice(lastUpdate, updateSaid);
        if (kind && kind !== 'busy') { lastUpdate = updateSaid; }
        if (told) { shell.displayNotification(told, { withTitle: 'ITSaNAS' }); }
        if (told && kind === 'fresh') { itsanas(['update', '--told']); }
    }

    function update() {
        var brief = (itsanas(['status', '--brief']) || '').trim();
        var interval = (itsanas(['interval']) || '').trim();
        // The space figures change once a round: read every tenth update.
        if (polls % 10 === 0) { usage = itsanas(['space', '--brief']) || ''; }
        if (polls % 10 === 0 || updateKind(updateSaid) === 'busy') { readUpdate(); }
        polls += 1;
        var split = splitBrief(brief);
        statusItem.button.attributedTitle = dot(colour(split[0], brief));
        statusItem.button.toolTip = [label + ': ' + stateWords(brief) + formatAge(split[1])]
            .concat(usageLines(usage)).join('\n');
        var now = Math.floor(Date.now() / 1000);
        var said = notice(lastBrief, brief, label, now - lastSaidAt, silenceSaid);
        silenceSaid = silenceAfter(brief, silenceSaid);
        // No answer is no news: the next one would tell the same alert again.
        if (brief) { lastBrief = brief; }
        if (said) { shell.displayNotification(said, { withTitle: 'ITSaNAS' }); lastSaidAt = now; }
        actions = [];
        var menu = $.NSMenu.alloc.initWithTitle(label);
        addEntries(menu, updateEntries(updateSaid, lang).concat(menuModel(brief, interval, label, usage)), target);
        statusItem.menu = menu;
    }

    function openFolder() {
        var name = instance || '(unnamed)';
        var lines = (itsanas(['instances']) || '').split('\n');
        for (var i = 0; i < lines.length; i++) {
            if (lines[i].indexOf(name + ':') === 0) {
                var found = /, folder (.+?) (reachable|UNREACHABLE),/.exec(lines[i]);
                if (found && files.fileExistsAtPath(found[1])) {
                    sh('open ' + quote(found[1]));
                    return;
                }
            }
        }
        alert('No synced folder is set for ' + label + ', or it is not reachable. Set one in Settings...', false);
    }

    // The daemon's LaunchAgent, as macos.sh and testbed.sh name it.
    var agent = instance ? 'net.itsanas.' + instance : 'net.itsanas.daemon';
    var log = instance ? home + '/.itsanas-' + instance + '/daemon.log' : home + '/Library/Logs/itsanas.log';

    // Started in the background with its output kept; `watch:` reports it.
    function startWatched(argv, what) {
        var stem = ObjC.unwrap($.NSTemporaryDirectory()) + 'itsanas-' + Date.now();
        sh('(' + cli(argv) + ' </dev/null >' + quote(stem + '.out') + ' 2>&1; echo $? >' +
            quote(stem + '.done') + ') >/dev/null 2>&1 &');
        pending = { stem: stem, what: what };
    }

    function checkWatched() {
        if (!pending || !files.fileExistsAtPath(pending.stem + '.done')) { return; }
        var job = pending;
        pending = null;
        var code = (sh('cat ' + quote(job.stem + '.done')).out || '').trim();
        var said = (sh('cat ' + quote(job.stem + '.out')).out || '').trim();
        sh('rm -f ' + quote(job.stem + '.out') + ' ' + quote(job.stem + '.done'));
        // An update (no `what`) says it all itself.
        alert(job.what ? job.what + (code === '0' ? ' done.' : ' did not work.') + '\n\n' + said : said, false);
        polls = 0;
        update();
    }

    // Sign in asks for the passphrase, which only a terminal may receive: a
    // .command file opens in Terminal without asking for Automation rights.
    function inTerminal(command) {
        var path = ObjC.unwrap($.NSTemporaryDirectory()) + 'itsanas-' + Date.now() + '.command';
        var text = '#!/bin/sh\n' + command + '\necho\nprintf "Press Enter to close. "\nread _\n';
        $(text).writeToFileAtomicallyEncodingError(path, true, $.NSUTF8StringEncoding, null);
        sh('chmod +x ' + quote(path) + ' && open ' + quote(path));
    }

    function confirmed(item) {
        if (!item.confirm) { return true; }
        if (item.action[0] === 'signout') {
            return alert('Sign out of ' + label + ' on this machine?\n\n' + SIGNOUT_WORDS, true);
        }
        if (item.action[0] === 'leave') {
            return alert('Remove this machine from ' + label + '?\n\n' + REMOVE_WORDS, true);
        }
        var lasts = PAUSES.filter(function (pause) { return pause[0] === item.text; })[0][2];
        return alert('Pause syncing on this machine ' + lasts + '?\n\n' + PAUSE_WORDS, true);
    }

    function command(argv) {
        if (argv[0] === 'settings' || argv[0] === 'photos') {
            sh(cli(argv) + ' </dev/null >/dev/null 2>&1 &');
        } else if (argv[0] === 'signin') {
            inTerminal(cli(argv));
        } else if (argv[0] === 'signout') {
            startWatched(argv, 'Sign out');
        } else if (argv[0] === 'update') {
            if (pending) { return; }
            var started = updateLines(updateSaid)[3];
            if (started) { shell.displayNotification(started, { withTitle: 'ITSaNAS' }); }
            startWatched(argv, '');
        } else if (argv[0] === 'leave') {
            // The daemon holds the store open: it stops before the drain can.
            sh('launchctl bootout "gui/$(id -u)/' + agent + '"');
            inTerminal(cli(argv));
        } else if (itsanas(argv) === null && argv[0] === 'sync-now') {
            alert('Not asked: syncing is paused, or no daemon is running for ' + label + '.', false);
        }
    }

    function choose(tag) {
        var item = actions[tag];
        if (!item || !confirmed(item)) { return; }
        if (Array.isArray(item.action)) {
            command(item.action);
        } else if (item.action === 'open-folder') {
            openFolder();
        } else if (item.action === 'open-log') {
            if (files.fileExistsAtPath(log)) { sh('open -a Console ' + quote(log)); } else { alert('No log yet at ' + log, false); }
        } else if (item.action === 'restart') {
            var restarted = sh('launchctl kickstart -k "gui/$(id -u)/' + agent + '"');
            if (!restarted.ok) { alert('No LaunchAgent ' + agent + ' to restart.', false); }
        } else if (item.action === 'quit') {
            app.terminate(null);
            return;
        }
        update();
    }

    // A JavaScript error escaping into Cocoa would end the process silently.
    function safely(work) {
        try { work(); } catch (error) { sh('logger -t itsanas-menubar ' + quote(String(error))); }
    }

    ObjC.registerSubclass({
        name: 'ItsanasMenubarTarget',
        superclass: 'NSObject',
        methods: {
            'choose:': { types: ['void', ['id']], implementation: function (sender) { safely(function () { choose(sender.tag); }); } },
            'tick:': { types: ['void', ['id']], implementation: function () { safely(update); } },
            'watch:': { types: ['void', ['id']], implementation: function () { safely(checkWatched); } }
        }
    });
    target = $.ItsanasMenubarTarget.alloc.init;
    update();
    $.NSTimer.scheduledTimerWithTimeIntervalTargetSelectorUserInfoRepeats(30, target, 'tick:', null, true);
    $.NSTimer.scheduledTimerWithTimeIntervalTargetSelectorUserInfoRepeats(1, target, 'watch:', null, true);
    app.run;
    return '';
}

// Under node (no ObjC bridge): print the menu for check-installers.sh.
if (typeof ObjC === 'undefined' && typeof process !== 'undefined') {
    process.stdout.write(describeMain(process.argv.slice(2)) + '\n');
}
