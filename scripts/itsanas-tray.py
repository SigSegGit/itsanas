#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""A tray icon for one ITSaNAS node on a Linux desktop.

    python3 scripts/itsanas-tray.py [NAME]

install/provision.sh copies this to ~/.local/share/itsanas/ and starts it at
each login through ~/.config/autostart/itsanas-tray[-NAME].desktop, one per
node, when the machine has a desktop; install/clean.sh removes it. Its
siblings draw the same menu: scripts/itsanas-tray.ps1 (Windows) and
scripts/itsanas-menubar.js (macOS).

It draws what `itsanas status --brief` says and runs `itsanas [--instance
NAME] ...` for every entry: no logic of its own beyond drawing (HANDOVER §8
0w (5)). The menu is built by `menu()`, a plain function of what the CLI said,
so `--describe 'paused 60'` prints it without a display, and
scripts/check-installers.sh compares that text with the two other trays'.

Toolkit: GTK 3 through python3-gi, with the Ayatana AppIndicator (what GNOME's
AppIndicator extension, KDE and most panels show), else the older
AppIndicator3, else Gtk.StatusIcon (XEmbed: XFCE, MATE, older panels). No gi
at all, and there is nothing to draw with: the web Settings page (`itsanas
settings`) does everything this menu does, in a browser. Python, not a Rust
crate, for the reason the Windows tray gives: the tray crates pull
dependencies `cargo deny` refuses.

The icon is a coloured dot written as a small SVG at run time into
~/.cache/itsanas/, so nothing binary ships with it.
"""

import os
import re
import shutil
import subprocess
import sys
import threading
import time

# The words of the two dialogs, the same on every platform.
PAUSE_WORDS = (
    "Nothing is lost: what you change here waits until syncing resumes, and what "
    "your other machines change waits for you. This machine keeps hosting for the others."
)
SIGNOUT_WORDS = (
    "This stops ITSaNAS on this machine and forgets the passphrase here, so it no "
    "longer starts by itself.\n\nYour files, and the data this machine keeps for other "
    "people, stay on this disk. While signed out it does not sync, and the others cannot "
    "check what it keeps for them.\n\nTo come back, choose Sign in... and type your passphrase."
)
REMOVE_WORDS = (
    "This hands what this machine keeps for other people to other machines (up to 30 minutes, in a window that shows the progress), then removes this machine from the account. ITSaNAS no longer starts here.\n\nYour synced folder stays. To delete this machine's ITSaNAS data afterwards, run install/clean with the purge option the window names."
)
# What a node whose files are not where they should be yet is told (MVP.md
# test L), in the menu and in the one notification it gets.
EXPOSED_ADVICE = (
    "Add a machine to this account, or keep its other machines on, so copies exist elsewhere."
)
# What a node that has reached no other machine for hours is told
# (ARCHITECTURE §7), in the menu and in its one notification.
HELD_ADVICE = "Open Settings to let them go or put them back as they were."
FAILING_ADVICE = "itsanas status says which."
LOW_DISK_ADVICE = "Free some room: writes fail when the disk is full."
# A promise to others broken: said at once, and again every 12 hours while it
# lasts, since one notification is easy to miss (field report 2026-12-06).
SHORT_ADVICE = "Free some room on this disk, or lower the pledge in Settings."
UNWRITABLE_ADVICE = "Check this disk: itsanas status says why, and Settings says what to do."
REMIND_AFTER = 43200
# One machine silent: said once, quietly, not again while it stays silent.
UNSEEN_ADVICE = "Turn it on, or check that it is online."
ISOLATED_ADVICE = "Check that this machine is online, and that the account's other machines are on."
NO_TOOLKIT = (
    "itsanas-tray: no GTK for Python here (python3-gi), so no tray icon; "
    "the web Settings page does the same: itsanas settings"
)

COLOURS = {
    "green": "#2ea043",
    "blue": "#2f6feb",
    "orange": "#e68c14",
    "red": "#d22d2d",
    "grey": "#8c8c8c",
}

EVERY = [
    ("1 min", "1m", "1 min"),
    ("5 min", "5m", "5 min"),
    ("15 min", "15m", "15 min"),
    ("1 hour", "1h", "1 h"),
    ("Automatic", "auto", "auto"),
]

PAUSES = [
    ("For 1 hour", ["pause", "--for", "1h"], "for 1 hour"),
    ("For 8 hours", ["pause", "--for", "8h"], "for 8 hours"),
    ("Until I resume", ["pause"], "until you resume it"),
]


# ------------------------------------------------------------------ the model


def format_age(seconds):
    if seconds is None:
        return ""
    if seconds < 120:
        return " (%d s ago)" % seconds
    if seconds < 7200:
        return " (%d min ago)" % (seconds // 60)
    return " (%d h ago)" % (seconds // 3600)


def split_brief(brief):
    """`status --brief` is "WORD [AGE]"; anything else is unknown."""
    parts = (brief or "").split()
    if not parts:
        return "unknown", None
    age = int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else None
    return parts[0], age


def copies_of(brief):
    """`exposed AGE HAVE WANT`: the copies elsewhere and the copies wanted."""
    parts = (brief or "").split()
    if len(parts) >= 4 and parts[0] == "exposed" and parts[2].isdigit() and parts[3].isdigit():
        return int(parts[2]), int(parts[3])
    return None


def silent_of(brief):
    """`isolated AGE SILENT`: how long no round has reached another machine."""
    parts = (brief or "").split()
    if len(parts) >= 3 and parts[0] == "isolated" and parts[2].isdigit():
        return int(parts[2])
    return None


def held_of(brief):
    """`held AGE COUNT`: files of the folder that changed at once, held for an answer."""
    parts = (brief or "").split()
    if len(parts) >= 3 and parts[0] == "held" and parts[2].isdigit():
        return int(parts[2])
    return None


def failing_of(brief):
    """`failing AGE COUNT`: machines that failed their last storage challenge."""
    parts = (brief or "").split()
    if len(parts) >= 3 and parts[0] == "failing" and parts[2].isdigit():
        return int(parts[2])
    return None


def low_disk_of(brief):
    """`lowdisk AGE FREE`: the free bytes of a disk below the reserve, in MB."""
    parts = (brief or "").split()
    if len(parts) >= 3 and parts[0] == "lowdisk" and parts[2].isdigit():
        return int(parts[2]) // (1024 * 1024)
    return None


def unseen_of(brief):
    """`unseen AGE SILENT MACHINE`: a machine of the account unheard for over 30 hours."""
    parts = (brief or "").split()
    if len(parts) >= 4 and parts[0] == "unseen" and parts[2].isdigit():
        return int(parts[2]), " ".join(parts[3:])
    return None


def format_silence(seconds):
    """Hours, then days: the shortest silence said is six hours."""
    if seconds < 48 * 3600:
        return "%d h" % (seconds // 3600)
    return "%d days" % (seconds // 86400)


def state_words(brief):
    """The state as the status line and the tooltip say it."""
    state, _ = split_brief(brief)
    if state == "twin":
        return "another disk holds this machine's identity: it writes nothing (itsanas status says what to do)"
    if state == "catching-up":
        return "back after a long silence, catching up with the account's other machines"
    held = held_of(brief)
    if held is not None:
        return "%d files changed at once: Settings asks what to do" % held
    silent = silent_of(brief)
    if silent is not None:
        return "not synced with any machine for %s" % format_silence(silent)
    if state == "unwritable":
        return "its vault cannot be written (itsanas status says why)"
    failing = failing_of(brief)
    if failing is not None:
        return "%d machine(s) failed a storage check (itsanas status says which)" % failing
    low = low_disk_of(brief)
    if low is not None:
        return "only %d MB free on its disk" % low
    unseen = unseen_of(brief)
    if unseen is not None:
        return "%s not seen for %s: its files since then are not backed up here" % (
            unseen[1],
            format_silence(unseen[0]),
        )
    if state == "short":
        return "its disk no longer has room for what it promised to others"
    copies = copies_of(brief)
    if copies is None:
        return state
    have, want = copies
    if have == 0:
        return "only on this machine (0 of %d copies elsewhere)" % want
    return "not safe yet (%d of %d copies elsewhere)" % (have, want)


def notice(previous, brief, label, said_ago=0, silence_said=()):
    """The notification to show when `brief` follows `previous`, or None.

    Once when a node becomes exposed, and again only if it loses a copy: an
    alarm repeated every 30 s is one nobody reads. A tray just started has
    no previous, so a person logging in to an exposed node is told once.
    The same for a node that reaches nobody: once, when it starts. Still
    wrong 12 hours after it was said: said again. The silence of one machine
    is not: `silence_said` holds the machines whose silence was said."""
    unseen = unseen_of(brief)
    if unseen is not None:
        if unseen[1] in silence_said:
            return None
        return "%s: %s. %s" % (label, state_words(brief), UNSEEN_ADVICE)
    if said_ago >= REMIND_AFTER:
        previous = ""
    held = held_of(brief)
    if held is not None:
        if held_of(previous) is not None:
            return None
        return "%s: %d files changed at once, and wait before going to your other machines. %s" % (
            label,
            held,
            HELD_ADVICE,
        )
    silent = silent_of(brief)
    if silent is not None:
        if silent_of(previous) is not None:
            return None
        return "%s: not synced with any machine for %s. %s" % (
            label,
            format_silence(silent),
            ISOLATED_ADVICE,
        )
    failing = failing_of(brief)
    if failing is not None:
        if (failing_of(previous) or 0) >= failing:
            return None
        return "%s: %d machine(s) failed a storage check: what they hold no longer counts as a copy. %s" % (
            label,
            failing,
            FAILING_ADVICE,
        )
    if split_brief(brief)[0] == "unwritable":
        if split_brief(previous)[0] == "unwritable":
            return None
        return "%s: its disk refuses every write: what it keeps for others fails. %s" % (label, UNWRITABLE_ADVICE)
    low = low_disk_of(brief)
    if low is not None:
        if low_disk_of(previous) is not None:
            return None
        return "%s: only %d MB free on its disk. %s" % (label, low, LOW_DISK_ADVICE)
    if split_brief(brief)[0] == "short":
        if split_brief(previous)[0] == "short":
            return None
        return "%s: its disk no longer has room for what it promised to others. %s" % (label, SHORT_ADVICE)
    now = copies_of(brief)
    if now is None:
        return None
    before = copies_of(previous)
    if before is not None and before[0] <= now[0]:
        return None
    if now[0] == 0:
        return "%s: your files are only on this machine. %s" % (label, EXPOSED_ADVICE)
    return "%s: your files are not safe yet, %d of %d copies elsewhere. %s" % (
        label,
        now[0],
        now[1],
        EXPOSED_ADVICE,
    )


def silence_after(brief, silence_said):
    """The machines whose silence was said, once `brief` was told: forgotten
    when all is well again, kept through a pause or a sleep of this one."""
    unseen = unseen_of(brief)
    if unseen is not None:
        return {unseen[1], *silence_said}
    return set() if split_brief(brief)[0] == "healthy" else silence_said


def colour(state, brief=""):
    if state == "exposed" and (copies_of(brief) or (0,))[0] == 0:
        # On this disk and nowhere else: the colour of a stopped node, because
        # it is the same loss when this disk goes.
        return "red"
    return {
        "healthy": "green",
        "paused": "blue",
        "catching-up": "blue",
        "stopped": "red",
        "twin": "red",
        "departed": "red",
        "signed-out": "grey",
    }.get(state, "orange")


def current_every(line):
    """`itsanas interval` says "every 5 min (set with ...)" or "auto: ..."."""
    found = re.match(r"^every (.+?) \(", line or "")
    if found:
        return found.group(1)
    if (line or "").startswith("auto"):
        return "auto"
    return ""


def entry(kind, text, action=None, confirm=False, checked=False, children=None):
    return {
        "kind": kind,
        "text": text,
        "action": action,
        "confirm": confirm,
        "checked": checked,
        "children": children or [],
    }


def usage_lines(usage):
    """What `itsanas space --brief` said, one status entry per line."""
    return [line.strip() for line in (usage or "").splitlines() if line.strip()]


def menu(brief, interval_line, label, usage=""):
    state, age = split_brief(brief)
    items = [
        entry("item", "Open the synced folder", "open-folder"),
        entry("status", "%s: %s%s" % (label, state_words(brief), format_age(age))),
    ]
    if copies_of(brief) is not None:
        items.append(entry("status", EXPOSED_ADVICE))
    if silent_of(brief) is not None:
        items.append(entry("status", ISOLATED_ADVICE))
    if split_brief(brief)[0] == "short":
        items.append(entry("status", SHORT_ADVICE))
    if split_brief(brief)[0] == "unwritable":
        items.append(entry("status", UNWRITABLE_ADVICE))
    items += [entry("status", line) for line in usage_lines(usage)]
    items.append(entry("sep", ""))
    if state == "signed-out":
        items.append(entry("item", "Sign in...", ["signin"]))
    else:
        if state == "paused":
            items.append(entry("item", "Resume syncing", ["resume"]))
        else:
            items.append(
                entry(
                    "menu",
                    "Pause syncing",
                    children=[entry("item", text, argv, confirm=True) for text, argv, _ in PAUSES],
                )
            )
        items.append(entry("item", "Sync now", ["sync-now"]))
        now = current_every(interval_line)
        items.append(
            entry(
                "menu",
                "Sync every",
                children=[
                    entry("item", text, ["interval", value], checked=(now == said))
                    for text, value, said in EVERY
                ],
            )
        )
        items.append(entry("sep", ""))
        items.append(entry("item", "Photos...", ["photos"]))
        items.append(entry("item", "Settings...", ["settings"]))
        items.append(entry("item", "Copy this account to a USB key...", ["settings", "--section", "key"]))
        items.append(entry("item", "Sign out...", ["signout"], confirm=True))
        items.append(entry("item", "Remove this machine...", ["leave"], confirm=True))
    items += [
        entry("sep", ""),
        entry("item", "Open the log", "open-log"),
        entry("item", "Restart", "restart"),
        entry("item", "Quit the icon", "quit"),
    ]
    return items


def update_kind(update):
    """`itsanas update --brief`: the kind (ready, busy, fresh, updated) its first
    line begins with, and its lines, whose texts are drawn as they come."""
    lines = (update or "").splitlines()
    return (lines[0].split() or [""])[0] if lines else "", lines


def update_entries(update, lang):
    """What an update adds at the top of the menu: one press installs it."""
    kind, lines = update_kind(update)
    if len(lines) < 2:
        return []
    if kind == "ready":
        found = entry("item", lines[1], ["update", "--lang", lang])
    elif kind == "busy":
        found = entry("status", lines[1])
    elif kind in ("fresh", "updated"):
        found = entry("item", lines[1], ["settings", "--section", "news"])
    else:
        return []
    return [found, entry("sep", "")]


def update_notice(previous, update):
    """The notification of an update: once per version ready, and once for
    what is new (`fresh`, until the tray says it told)."""
    kind, lines = update_kind(update)
    if kind not in ("ready", "fresh") or len(lines) < 3:
        return None
    before = (previous or "").splitlines()
    return None if before[:1] == lines[:1] else lines[2]


def cli_args(instance, argv):
    return (["--instance", instance] if instance else []) + list(argv)


def describe(items, instance, indent=""):
    """One line per entry, in the format the other trays print."""
    lines = []
    for item in items:
        if item["kind"] == "sep":
            lines.append(indent + "---")
        elif item["kind"] == "status":
            lines.append("%sstatus %s" % (indent, item["text"]))
        elif item["kind"] == "menu":
            lines.append("%smenu %s" % (indent, item["text"]))
            lines += describe(item["children"], instance, indent + "  ")
        else:
            action = item["action"]
            if isinstance(action, list):
                action = "itsanas " + " ".join(cli_args(instance, action))
            flags = (" [checked]" if item["checked"] else "") + (
                " [confirm]" if item["confirm"] else ""
            )
            lines.append("%sitem %s -> %s%s" % (indent, item["text"], action, flags))
    return lines


def svg(name):
    """The icon: a filled circle, as SVG text."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="22" height="22" viewBox="0 0 22 22">'
        '<circle cx="11" cy="11" r="8" fill="%s"/></svg>\n' % COLOURS[name]
    )


def terminal_argv(command):
    """A terminal emulator running `command` (a list), then waiting for Enter;
    None when no known one is installed."""
    held = ["sh", "-c", '"$@"; echo; printf "Press Enter to close. "; read _', "sh"] + command
    for program, flag in (
        ("x-terminal-emulator", "-e"),
        ("gnome-terminal", "--"),
        ("konsole", "-e"),
        ("xfce4-terminal", "-x"),
        ("mate-terminal", "-x"),
        ("xterm", "-e"),
    ):
        if shutil.which(program):
            return [program, flag] + held
    return None


# ------------------------------------------------------------------ the icon


class Tray:
    """The drawing half: GTK objects, and the commands the entries run."""

    def __init__(self, gtk, glib, instance):
        self.gtk, self.glib, self.instance = gtk, glib, instance
        self.label = "ITSaNAS %s" % instance if instance else "ITSaNAS"
        self.exe = itsanas_binary()
        self.watched = None
        self.last_brief = ""
        self.last_said_at = 0
        self.silence_said = set()
        self.usage = ""
        self.update_said = ""
        self.last_update = ""
        self.lang = system_language()
        self.started_as = own_age()
        self.polls = 0
        # Whether the commands are being read, and whether to read them again after.
        self.reading = self.again = False
        self.menu = self.shown = None
        self.icons = write_icons()
        self.indicator = None
        self.status_icon = None
        self.make_icon()
        self.draw("", "")
        self.update()
        glib.timeout_add_seconds(30, self.tick)

    def make_icon(self):
        appindicator = load_appindicator()
        if appindicator is not None:
            name = "itsanas-tray-%s" % (self.instance or "default")
            self.indicator = appindicator.Indicator.new(
                name, self.icons["orange"], appindicator.IndicatorCategory.APPLICATION_STATUS
            )
            self.indicator.set_status(appindicator.IndicatorStatus.ACTIVE)
            self.indicator.set_title(self.label)
        else:
            self.status_icon = self.gtk.StatusIcon.new_from_file(self.icons["orange"])
            self.status_icon.set_title(self.label)
            # A left click opens the folder, as on Windows; an indicator has
            # no left click of its own, so there it is the first entry.
            self.status_icon.connect("activate", lambda _icon: self.open_folder())
            self.status_icon.connect("popup-menu", self.popup)

    def run(self, argv, timeout=20):
        try:
            done = subprocess.run(
                [self.exe] + cli_args(self.instance, argv),
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=timeout,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired):
            return None
        return done.stdout if done.returncode == 0 else None

    def tick(self):
        if self.watched is None and own_age() not in (None, self.started_as):
            # An update brought another version of this icon: it takes over.
            os.execv(sys.executable, [sys.executable, os.path.abspath(__file__)] + ([self.instance] if self.instance else []))
        if not self.reading:
            self.update()
        return True

    def update(self, opening=False):
        """Read what the commands say off this thread, then draw it: on a busy
        machine each may take its 20 seconds, and the icon and its menu stood
        still for all of them."""
        if self.reading:
            self.again = True
            return
        self.reading = True
        # The space figures change once a round: read every tenth poll, and
        # when the menu opens, rather than a second process every 30 s.
        usage = opening or self.polls % 10 == 0 or update_kind(self.update_said)[0] == "busy"
        self.polls += 1
        threading.Thread(target=self.read, args=(usage,), daemon=True).start()

    def read(self, usage):
        """On a thread of its own: it touches nothing of the toolkit."""
        brief = interval = ""
        space = update = None
        try:
            brief = (self.run(["status", "--brief"]) or "").strip()
            interval = (self.run(["interval"]) or "").strip()
            if usage:
                space = self.run(["space", "--brief"]) or ""
                update = self.run(["update", "--brief", "--lang", self.lang])
        finally:
            self.glib.idle_add(self.done, brief, interval, space, update)

    def done(self, brief, interval, space, update=None):
        """Back on the interface's thread."""
        self.reading = False
        if space is not None:
            self.usage = space
        if update is not None:
            self.update_said = update
            self.tell_update()
        self.draw(brief, interval)
        if self.again:
            self.again = False
            self.update()
        return False

    def tell_update(self):
        kind, _ = update_kind(self.update_said)
        said = update_notice(self.last_update, self.update_said)
        if kind not in ("", "busy"):
            self.last_update = self.update_said
        if said:
            self.notify(said, "normal")
        if said and kind == "fresh":
            detach([self.exe] + cli_args(self.instance, ["update", "--told"]))

    def notify(self, text, urgency):
        if shutil.which("notify-send"):
            detach(["notify-send", "--app-name=ITSaNAS", "--urgency=" + urgency, self.label, text])

    def fill(self, gtk_menu, items):
        for item in items:
            if item["kind"] == "sep":
                gtk_menu.append(self.gtk.SeparatorMenuItem())
            elif item["kind"] == "status":
                shown = self.gtk.MenuItem(label=item["text"])
                shown.set_sensitive(False)
                gtk_menu.append(shown)
            elif item["kind"] == "menu":
                parent = self.gtk.MenuItem(label=item["text"])
                sub = self.gtk.Menu()
                self.fill(sub, item["children"])
                parent.set_submenu(sub)
                gtk_menu.append(parent)
            else:
                if item["checked"]:
                    shown = self.gtk.CheckMenuItem(label=item["text"])
                    shown.set_active(True)
                else:
                    shown = self.gtk.MenuItem(label=item["text"])
                shown.connect("activate", lambda _widget, chosen=item: self.choose(chosen))
                gtk_menu.append(shown)

    def draw(self, brief, interval):
        state, age = split_brief(brief)
        gtk_menu = self.gtk.Menu()
        self.fill(gtk_menu, update_entries(self.update_said, self.lang) + menu(brief, interval, self.label, self.usage))
        gtk_menu.show_all()
        self.menu = gtk_menu
        icon = self.icons[colour(state, brief)]
        tip = "\n".join(["%s: %s%s" % (self.label, state_words(brief), format_age(age))] + usage_lines(self.usage))
        now = int(time.time())
        said = notice(self.last_brief, brief, self.label, now - self.last_said_at, self.silence_said)
        self.silence_said = silence_after(brief, self.silence_said)
        # No answer (a busy machine, a command ended for being late) is no news:
        # taken for a state, the next answer told the same alert again.
        if brief:
            self.last_brief = brief
        if said:
            self.last_said_at = now
        if said:
            self.notify(said, "normal" if unseen_of(brief) else "critical")
        if self.indicator is not None:
            self.indicator.set_icon_full(icon, tip)
            self.indicator.set_menu(gtk_menu)
        else:
            self.status_icon.set_from_file(icon)
            self.status_icon.set_tooltip_text(tip)

    def popup(self, _icon, button, when):
        # What was last read, at once; what is read now is for the next one.
        # Held: a menu drawn meanwhile replaces it, and must not take it away.
        self.shown = self.menu
        self.shown.popup(None, None, None, None, button, when)
        self.update(opening=True)

    def ask(self, question):
        dialog = self.gtk.MessageDialog(
            message_type=self.gtk.MessageType.QUESTION,
            buttons=self.gtk.ButtonsType.OK_CANCEL,
            text=question,
        )
        dialog.set_title(self.label)
        answer = dialog.run()
        dialog.destroy()
        return answer == self.gtk.ResponseType.OK

    def tell(self, text):
        dialog = self.gtk.MessageDialog(
            message_type=self.gtk.MessageType.INFO, buttons=self.gtk.ButtonsType.OK, text=text
        )
        dialog.set_title(self.label)
        dialog.run()
        dialog.destroy()

    def confirmed(self, item):
        if not item["confirm"]:
            return True
        if item["action"] == ["signout"]:
            return self.ask("Sign out of %s on this machine?\n\n%s" % (self.label, SIGNOUT_WORDS))
        if item["action"] == ["leave"]:
            return self.ask("Remove this machine from %s?\n\n%s" % (self.label, REMOVE_WORDS))
        lasts = next(said for text, _, said in PAUSES if text == item["text"])
        return self.ask("Pause syncing on this machine %s?\n\n%s" % (lasts, PAUSE_WORDS))

    def choose(self, item):
        if not self.confirmed(item):
            return
        action = item["action"]
        if isinstance(action, list):
            self.command(action)
        elif action == "open-folder":
            self.open_folder()
        elif action == "open-log":
            self.open_log()
        elif action == "restart":
            self.restart()
        elif action == "quit":
            self.gtk.main_quit()
            return
        self.update()

    def command(self, argv):
        full = [self.exe] + cli_args(self.instance, argv)
        if argv[0] in ("settings", "photos"):
            # It serves the page for as long as the page is open: never waited on.
            detach(full)
        elif argv == ["signin"]:
            # It asks for the passphrase, which only a terminal may receive.
            shown = terminal_argv(full)
            if shown:
                detach(shown)
            else:
                self.tell("Open a terminal and run:\n\n  " + " ".join(full))
        elif argv == ["signout"]:
            self.watch(full, "Sign out")
        elif argv[0] == "update":
            _, lines = update_kind(self.update_said)
            if self.watched is None and len(lines) > 3:
                self.notify(lines[3], "normal")
            self.watch(full, "")
        elif argv == ["leave"]:
            # The daemon holds the store open: it stops before the drain can.
            subprocess.call(["systemctl", "--user", "stop", self.unit()],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            shown = terminal_argv(full)
            if shown:
                detach(shown)
            else:
                self.tell("Open a terminal and run:\n\n  " + " ".join(full))
        elif argv == ["sync-now"] and self.run(argv) is None:
            self.tell("Not asked: syncing is paused, or no daemon is running for %s." % self.label)
        elif argv != ["sync-now"]:
            self.run(argv)

    def watch(self, full, what):
        """Run without waiting, and say what it printed when it ends. An update
        (no `what`) says it all itself."""
        if self.watched is not None:
            return
        try:
            process = subprocess.Popen(
                full,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
            )
        except OSError as error:
            self.tell("%s did not start: %s" % (what or "The update", error))
            return
        self.watched = process

        def check():
            if process.poll() is None:
                return True
            said = (process.stdout.read() or "").strip()
            ending = "done" if process.returncode == 0 else "did not work"
            self.watched = None
            self.tell("%s %s.\n\n%s" % (what, ending, said) if what else said)
            self.update(opening=True)
            return False

        self.glib.timeout_add(1000, check)

    def open_folder(self):
        name = self.instance or "(unnamed)"
        for line in (self.run(["instances"]) or "").splitlines():
            if line.startswith(name + ":"):
                found = re.search(r", folder (.+?) (reachable|UNREACHABLE),", line)
                if found and os.path.isdir(found.group(1)):
                    detach(["xdg-open", found.group(1)])
                    return
        self.tell(
            "No synced folder is set for %s, or it is not reachable. Set one in Settings..."
            % self.label
        )

    def unit(self):
        return "itsanas@%s" % self.instance if self.instance else "itsanas"

    def open_log(self):
        # The daemon logs to the journal under systemd: there is no file to open.
        command = ["journalctl", "--user-unit", self.unit(), "-f"]
        shown = terminal_argv(command)
        if shown:
            detach(shown)
        else:
            self.tell("Open a terminal and run:\n\n  " + " ".join(command))

    def restart(self):
        if detach(["systemctl", "--user", "restart", self.unit()]) is None:
            self.tell("No systemd here to restart %s; start it with: itsanas daemon" % self.unit())


def system_language():
    """The two letters of the session's language."""
    for name in ("LC_ALL", "LC_MESSAGES", "LANG"):
        if os.environ.get(name):
            return os.environ[name][:2].lower()
    return "en"


def own_age():
    """When this file was last written, None when it cannot be read."""
    try:
        return os.stat(os.path.abspath(__file__)).st_mtime
    except OSError:
        return None


def entry_file(instance):
    """This node's entry in the desktop's list of programs."""
    name = "itsanas-settings%s.desktop" % ("-" + instance if instance else "")
    return os.path.join(os.path.expanduser("~"), ".local", "share", "applications", name)


def make_entry(instance):
    """Give this node its entry, once: an entry a person deleted stays deleted
    (the mark), and one already there stays as it is. install/clean.sh and
    the Settings page's "Remove this machine" remove both."""
    share = os.path.join(os.path.expanduser("~"), ".local", "share", "itsanas")
    mark = os.path.join(share, "app-entry" + ("-" + instance if instance else ""))
    path = entry_file(instance)
    if os.path.exists(mark):
        return
    words = [os.path.abspath(__file__)]
    chosen = os.environ.get("ITSANAS_BIN")
    # A character with a meaning in an Exec line: no entry rather than a wrong one.
    if any(ord(c) < 32 or c in "\"`$\\%" for c in words[0] + (chosen or "")):
        return
    line = 'python3 "%s"%s --open' % (words[0], " " + instance if instance else "")
    if chosen:
        line = 'env ITSANAS_BIN="%s" %s' % (chosen, line)
    try:
        os.makedirs(share, exist_ok=True)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        if not os.path.exists(path):
            with open(path, "w", encoding="utf-8") as out:
                out.write(
                    "[Desktop Entry]\nType=Application\nName=ITSaNAS%s\n"
                    "Comment=Opens the settings of ITSaNAS on this machine\nExec=%s\n"
                    "Icon=folder-remote\nTerminal=false\nCategories=Utility;\n"
                    % (" " + instance if instance else "", line)
                )
        with open(mark, "w", encoding="utf-8"):
            pass
    except OSError:
        pass


def tray_runs(instance):
    """Whether this node's icon runs already, from its exact arguments."""
    wanted = [os.path.abspath(__file__)] + ([instance] if instance else [])
    for pid in filter(str.isdigit, os.listdir("/proc") if os.path.isdir("/proc") else []):
        try:
            with open("/proc/%s/cmdline" % pid, "rb") as said:
                words = said.read().decode("utf-8", "replace").rstrip("\0").split("\0")
        except OSError:
            continue
        if words[1:] == wanted:
            return True
    return False


def open_entry(instance):
    """What the entry runs: the settings, and the icon if it does not run."""
    detach([itsanas_binary()] + cli_args(instance, ["settings"]))
    if not tray_runs(instance):
        detach(["python3", os.path.abspath(__file__)] + ([instance] if instance else []))


def detach(argv):
    try:
        return subprocess.Popen(
            argv,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
    except OSError:
        return None


def itsanas_binary():
    """ITSANAS_BIN, else where install/linux.sh puts it, else the PATH: a
    session started at login often has no ~/.local/bin on its PATH."""
    chosen = os.environ.get("ITSANAS_BIN")
    if chosen:
        return chosen
    local = os.path.expanduser("~/.local/bin/itsanas")
    if os.access(local, os.X_OK):
        return local
    return shutil.which("itsanas") or "itsanas"


def write_icons():
    folder = os.path.join(
        os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache"), "itsanas"
    )
    os.makedirs(folder, exist_ok=True)
    paths = {}
    for name in COLOURS:
        path = os.path.join(folder, "tray-%s.svg" % name)
        with open(path, "w", encoding="utf-8") as out:
            out.write(svg(name))
        paths[name] = path
    return paths


def load_appindicator():
    import gi  # pylint: disable=import-outside-toplevel

    for namespace in ("AyatanaAppIndicator3", "AppIndicator3"):
        try:
            gi.require_version(namespace, "0.1")
            return __import__("gi.repository." + namespace, fromlist=[namespace])
        except (ImportError, ValueError):
            continue
    return None


def main(argv):
    instance, brief, interval, describing, previous, said_ago, usage = "", None, "", False, "", 0, ""
    update = previous_update = entry_only = ""
    rest = list(argv)
    while rest:
        word = rest.pop(0)
        if word == "--describe" and rest:
            brief, describing = rest.pop(0), True
        elif word == "--interval" and rest:
            interval = rest.pop(0)
        elif word == "--previous" and rest:
            previous = rest.pop(0)
        elif word == "--said-ago" and rest:
            said_ago = int(rest.pop(0))
        elif word == "--usage" and rest:
            usage = rest.pop(0)
        elif word == "--update" and rest:
            update = rest.pop(0)
        elif word == "--previous-update" and rest:
            previous_update = rest.pop(0)
        elif word in ("--open", "--entry-only"):
            entry_only = word
        elif word in ("-h", "--help"):
            print(__doc__.strip().splitlines()[0])
            print("usage: itsanas-tray.py [NAME] [--describe BRIEF [--interval LINE] [--previous BRIEF] [--usage LINES]]")
            return 0
        else:
            instance = word
    if describing:
        label = "ITSaNAS %s" % instance if instance else "ITSaNAS"
        print("icon " + colour(split_brief(brief)[0], brief))
        said = notice(previous, brief, label, said_ago, silence_after(previous, set()))
        if said:
            print("notice " + said)
        said = update_notice(previous_update, update)
        if said:
            print("notice " + said)
        print("\n".join(describe(update_entries(update, "en") + menu(brief, interval, label, usage), instance)))
        return 0
    if entry_only == "--open":
        open_entry(instance)
        return 0
    if entry_only:
        make_entry(instance)
        return 0
    try:
        import gi  # pylint: disable=import-outside-toplevel

        gi.require_version("Gtk", "3.0")
        from gi.repository import GLib, Gtk  # pylint: disable=import-outside-toplevel
    except (ImportError, ValueError):
        print(NO_TOOLKIT)
        return 0
    if not Gtk.init_check(sys.argv)[0]:
        print("itsanas-tray: no display to draw on; the web Settings page: itsanas settings")
        return 0
    make_entry(instance)
    Tray(Gtk, GLib, instance)
    Gtk.main()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
