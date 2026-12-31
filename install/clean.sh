#!/bin/sh
#
# Remove everything an ITSaNAS install put on this machine.
#
#   sh install/clean.sh              # show what would go, change nothing
#   sh install/clean.sh --yes        # remove the programs and the service
#   sh install/clean.sh --yes --purge-account   # and the account, after a drain
#   sh install/clean.sh --yes --purge-account --purge-folder  # and the synced folder
#   sudo sh install/clean.sh --yes --purge-coordinator  # a coordinator host
#   sh install/clean.sh --yes --instance bob   # one named instance, nothing else
#   (--purge-account asks the account's passphrase; --without-passphrase skips it)
#
# Why this exists
# ---------------
#
# Three scripts install things here — `linux.sh` and `macos.sh` put programs in
# place, `provision.sh` creates the account and the service — and until now
# nothing took them away. Uninstalling meant remembering six paths, two of them
# written by a script the person may never have read, and one of them a file
# holding a passphrase.
#
# An install that cannot be undone is not an install anybody should trust with
# a disk. It is also, in practice, how a machine ends up with two versions of
# the same daemon and a unit pointing at a binary that is no longer there.
#
# What it will not do without being asked twice
# ---------------------------------------------
#
# **The account.** `keystore.bin` holds this machine's sealed copy of the master
# secret, and the store holds the only copy of anything not yet replicated
# elsewhere. Deleting them is not "uninstalling a program", it is losing data,
# so it takes a separate flag and it says what it is about to do first.
#
# The dry run is the default for the same reason: the first thing anybody does
# with an unfamiliar clean-up script is run it to see what it says.
set -eu

DO_IT=0
PURGE=0
PURGE_FOLDER=0
DRAIN_FOR=30
PURGE_COORD=0
SKIP_PASSPHRASE=0
PREFIX="${ITSANAS_PREFIX:-$HOME/.local}"
NODE_HOME="${ITSANAS_HOME:-$HOME/.itsanas}"
INSTANCE=""
ENV_DIR="$HOME/.config/itsanas"

say()  { printf '%s\n' "$*"; }
plan() { printf '  %s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }

usage() {
    sed -n '3,10p' "$0" | sed 's/^# \{0,1\}//'
    exit 0
}

while [ $# -gt 0 ]; do
    case "$1" in
        --yes|-y) DO_IT=1; shift ;;
        --purge-account) PURGE=1; shift ;;
        --purge-folder) PURGE_FOLDER=1; shift ;;
        --drain-for)
            # Checked here, not by `leave`: a bad value there fails the drain
            # and the purge would go on without one.
            DRAIN_FOR="${2:-}"
            case "$DRAIN_FOR" in ''|*[!0-9]*) say "--drain-for takes minutes, a whole number"; exit 2 ;; esac
            shift 2 ;;
        --purge-coordinator) PURGE_COORD=1; shift ;;
        --without-passphrase) SKIP_PASSPHRASE=1; shift ;;
        --prefix) PREFIX="$2"; shift 2 ;;
        --prefix=*) PREFIX="${1#--prefix=}"; shift ;;
        --home) NODE_HOME="$2"; shift 2 ;;
        --home=*) NODE_HOME="${1#--home=}"; shift ;;
        --instance) [ $# -ge 2 ] || { say "--instance needs a name"; exit 2; }; INSTANCE="$2"; shift 2 ;;
        --instance=*) INSTANCE="${1#--instance=}"; shift ;;
        -h|--help) usage ;;
        *) say "unknown option: $1"; exit 2 ;;
    esac
done

# The tray icon's autostart, as scripts/tray-autostart.sh names it: fixed
# names, so a clean-up needs no checkout. A plist is ours only when it runs the
# menu-bar script -- net.itsanas.menubar is also the daemon's LaunchAgent of an
# instance named menubar (install/testbed.sh's naming).
AUTOSTART_DIR="$HOME/.config/autostart"
AGENT_DIR="$HOME/Library/LaunchAgents"
TRAY_SHARE="$HOME/.local/share/itsanas"
# The entry in the list of programs, and the mark that it was made: written by
# the tray itself.
ENTRY_DIR="$HOME/.local/share/applications"
is_tray_agent() { [ -f "$1" ] && grep -q 'itsanas-menubar.js' "$1"; }
# The application tray-autostart.sh and `itsanas setup` write: ours only when
# its Info.plist names net.itsanas.app (a program of the person's may share
# the name).
APP_DIR="$HOME/Applications"
is_our_app() {
    sed -n '/<key>CFBundleIdentifier<\/key>/{n;p;q;}' "$1/Contents/Info.plist" 2>/dev/null \
        | grep -Eq '^ *<string>net\.itsanas\.app(\.[a-z0-9-]+)?</string> *$'
}
# One node's: $1 is the instance, empty for the default node.
tray_files() {
    if [ -f "$AUTOSTART_DIR/itsanas-tray${1:+-$1}.desktop" ]; then
        printf '%s\n' "$AUTOSTART_DIR/itsanas-tray${1:+-$1}.desktop"
    fi
    for file in "$ENTRY_DIR/itsanas-settings${1:+-$1}.desktop" "$TRAY_SHARE/app-entry${1:+-$1}"; do
        if [ -f "$file" ]; then printf '%s\n' "$file"; fi
    done
    if is_tray_agent "$AGENT_DIR/net.itsanas.menubar${1:+.$1}.plist"; then
        printf '%s\n' "$AGENT_DIR/net.itsanas.menubar${1:+.$1}.plist"
    fi
    if is_our_app "$APP_DIR/ITSaNAS${1:+-$1}.app"; then
        printf '%s\n' "$APP_DIR/ITSaNAS${1:+-$1}.app"
    fi
}
# Every node's, and the copies of the scripts they run.
all_tray_files() {
    for file in "$AUTOSTART_DIR"/itsanas-tray.desktop "$AUTOSTART_DIR"/itsanas-tray-*.desktop \
                "$ENTRY_DIR"/itsanas-settings.desktop "$ENTRY_DIR"/itsanas-settings-*.desktop \
                "$ENTRY_DIR"/itsanas-link.desktop \
                "$TRAY_SHARE"/app-entry "$TRAY_SHARE"/app-entry-* \
                "$TRAY_SHARE/itsanas-tray.py" "$TRAY_SHARE/itsanas-menubar.js"; do
        if [ -f "$file" ]; then printf '%s\n' "$file"; fi
    done
    for file in "$AGENT_DIR"/net.itsanas.menubar.plist "$AGENT_DIR"/net.itsanas.menubar.*.plist; do
        if is_tray_agent "$file"; then printf '%s\n' "$file"; fi
    done
    for app in "$APP_DIR"/ITSaNAS.app "$APP_DIR"/ITSaNAS-*.app; do
        if is_our_app "$app"; then printf '%s\n' "$app"; fi
    done
}
remove_tray_file() {
    case "$1" in
        *.plist) if command -v launchctl >/dev/null 2>&1; then
                     launchctl bootout "gui/$(id -u)/$(basename "$1" .plist)" >/dev/null 2>&1 || true
                 fi ;;
    esac
    case "$1" in
        *.app) rm -rf "$1" ;;
        *) rm -f "$1" ;;
    esac
}
plan_tray_file() { plan "remove the tray icon's $1"; }
# Calls $1 on each line of $TRAYS. Not `while read`: piped to sh, standard
# input is the script itself, so no installer reads it (check-installers.sh).
each_tray_file() {
    saved_ifs=$IFS
    IFS='
'
    set -f
    for file in $TRAYS; do "$1" "$file"; done
    set +f
    IFS=$saved_ifs
}

# The synced folder of $NODE_HOME, for --purge-folder: read from its config,
# and only a directory holding the folder's marker (.itsanas-folder), so a
# config pointing at a home directory or a disk root never empties it.
synced_folder() {
    [ "$PURGE_FOLDER" -eq 1 ] && [ -f "$1/config" ] || return 0
    found=$(sed -n 's/^folder = //p' "$1/config" | head -n 1)
    [ -n "$found" ] && [ -f "$found/.itsanas-folder" ] && printf '%s\n' "$found"
    return 0
}

plan_folder() {
    [ "$PURGE_FOLDER" -eq 1 ] || return 0
    folder=$(synced_folder "$1")
    if [ -n "$folder" ]; then
        plan "REMOVE $folder - the synced folder and every file in it, on this machine"
    else
        plan "no synced folder of this node to remove (none set, or no .itsanas-folder marker in it)"
    fi
}

remove_folder() {
    folder=$(synced_folder "$1")
    [ -n "$folder" ] && rm -rf "$folder" && say "synced folder removed: $folder"
    return 0
}

# Deleting an account takes its passphrase, typed (or ITSANAS_PASSPHRASE from
# the caller), never the service's file: on a machine several people share,
# one of them cleaning up must not remove another's node by mistake (Nicolas,
# 2026-10-14). It guards against mistakes, not against someone with this
# login, who can delete the directory by hand. --without-passphrase is for a
# scripted wipe of one's own machine (scripts/fleet-*).
require_passphrase() {
    [ "$PURGE" -eq 1 ] && [ -f "$NODE_HOME/keystore.bin" ] || return 0
    if [ "$SKIP_PASSPHRASE" -eq 1 ]; then
        warn "--without-passphrase: removing $NODE_HOME without checking it is yours"
        return 0
    fi
    check_exe="$PREFIX/bin/itsanas"
    [ -x "$check_exe" ] || check_exe=$(command -v itsanas 2>/dev/null) || {
        say "no itsanas program here to check the passphrase of $NODE_HOME with;"
        say "nothing was removed. Pass --without-passphrase to remove it unchecked."
        exit 1
    }
    if ! "$check_exe" --home "$NODE_HOME" check-passphrase; then
        say "that is not the passphrase of $NODE_HOME: nothing was removed."
        say "Lost it? Restore the account elsewhere from its 24 words; this node can then go with --without-passphrase."
        exit 1
    fi
}

# The account is about to go, and with it what this machine holds for other
# members: drain first (§8 0w (7)), with the service already stopped because
# one process at a time holds a node. `leave` asks each owner to re-place what
# rests here alone, waits up to --drain-for minutes, and never refuses to
# finish. The passphrase is read the way the service reads it
# (`setup/service/passphrase_file.rs`): the first ITSANAS_PASSPHRASE= line of $1; without one,
# `leave` prompts on the terminal.
drain_before_purge() {
    [ "$PURGE" -eq 1 ] && [ -f "$NODE_HOME/keystore.bin" ] || return 0
    exe="$PREFIX/bin/itsanas"
    [ -x "$exe" ] || exe=$(command -v itsanas 2>/dev/null) || {
        warn "no itsanas program to drain with; the owners stop counting this machine after their next audits"
        return 0
    }
    secret=""
    [ -f "$1" ] && secret=$(sed -n 's/^ITSANAS_PASSPHRASE=//p' "$1" | head -n 1)
    drained=yes
    if [ -n "$secret" ]; then
        ITSANAS_PASSPHRASE="$secret" "$exe" --home "$NODE_HOME" leave --drain-for "$DRAIN_FOR" || drained=no
    else
        "$exe" --home "$NODE_HOME" leave --drain-for "$DRAIN_FOR" || drained=no
    fi
    unset secret
    if [ "$drained" = no ]; then
        warn "the drain did not run; the owners stop counting this machine after their next audits"
    fi
}

if [ "$PURGE_FOLDER" -eq 1 ] && [ "$PURGE" -ne 1 ]; then
    say "--purge-folder goes with --purge-account: the folder of an account that stays is its own business"
    exit 2
fi

# One named instance, and nothing that other nodes on this machine share: the
# programs, the unit template and the other instances stay.
if [ -n "$INSTANCE" ]; then
    case "$INSTANCE" in
        *[!a-z0-9-]*|-*|*-) say "--instance must be lowercase letters, digits and inner dashes"; exit 2 ;;
        # ~/.itsanas-passphrase is the default node's passphrase file, never an
        # instance; provision.sh and the CLI refuse the name as well.
        passphrase) say "--instance passphrase is reserved: $HOME/.itsanas-passphrase is a file"; exit 2 ;;
    esac
    NODE_HOME="$HOME/.itsanas-$INSTANCE"
    SERVICE="itsanas@$INSTANCE"
    SECRET="$ENV_DIR/$INSTANCE.environment"
    # The LaunchAgent install/testbed.sh loads for an instance on a Mac.
    AGENT="$HOME/Library/LaunchAgents/net.itsanas.$INSTANCE.plist"
    # Instance "menubar": that file may be the default node's menu-bar item.
    if is_tray_agent "$AGENT"; then AGENT=""; fi
    TRAYS=$(tray_files "$INSTANCE")
    say "ITSaNAS clean-up, instance $INSTANCE"
    say ""
    say "Only this instance. The programs, the unit template and every other node"
    say "on this machine stay; run without --instance to remove the whole install."
    say ""
    plan "stop and disable $SERVICE"
    [ -f "$SECRET" ] && plan "remove $SECRET"
    [ -f "$AGENT" ] && plan "unload and remove $AGENT"
    each_tray_file plan_tray_file
    if [ -d "$NODE_HOME" ]; then
        if [ "$PURGE" -eq 1 ]; then
            plan "REMOVE $NODE_HOME - the sealed master secret and every chunk of this instance"
            plan_folder "$NODE_HOME"
        else
            plan "keep $NODE_HOME (pass --purge-account to remove it)"
        fi
    else
        plan "no node at $NODE_HOME"
    fi
    if [ "$DO_IT" -eq 0 ]; then
        say ""
        say "Nothing was changed. Add --yes to do it."
        exit 0
    fi
    require_passphrase
    if command -v systemctl >/dev/null 2>&1; then
        systemctl --user disable --now "$SERVICE" >/dev/null 2>&1 || true
    fi
    if [ -f "$AGENT" ] && command -v launchctl >/dev/null 2>&1; then
        launchctl bootout "gui/$(id -u)/net.itsanas.$INSTANCE" >/dev/null 2>&1 || true
    fi
    drain_before_purge "$SECRET"
    rm -f "$SECRET" "$AGENT"
    each_tray_file remove_tray_file
    if [ "$PURGE" -eq 1 ] && [ -d "$NODE_HOME" ]; then
        remove_folder "$NODE_HOME"
        rm -rf "$NODE_HOME"
    fi
    say "instance $INSTANCE removed"
    exit 0
fi

UNIT="$HOME/.config/systemd/user/itsanas.service"
TEMPLATE="$HOME/.config/systemd/user/itsanas@.service"
COORD_UNIT="$HOME/.config/systemd/user/itsanas-coordinator.service"
# The name install/macos.sh writes. This said fr.ngas.itsanas for months while
# macos.sh wrote net.itsanas.daemon, so a clean-up on a Mac left the agent loaded.
PLIST="$HOME/Library/LaunchAgents/net.itsanas.daemon.plist"

say "ITSaNAS clean-up"
say ""

# ------------------------------------------------------------------ the service

RUNNING=0
if command -v systemctl >/dev/null 2>&1 && systemctl --user is-active itsanas >/dev/null 2>&1; then
    RUNNING=1
fi
if command -v launchctl >/dev/null 2>&1 && launchctl list 2>/dev/null | grep -q 'net\.itsanas\.daemon'; then
    RUNNING=1
fi

say "the service"
[ "$RUNNING" -eq 1 ] && plan "stop and disable it (it is running now)" || plan "not running"
[ -f "$UNIT" ] && plan "remove $UNIT"
[ -f "$TEMPLATE" ] && plan "remove $TEMPLATE, stopping every itsanas@ instance"
[ -f "$COORD_UNIT" ] && plan "remove $COORD_UNIT"
[ -f "$PLIST" ] && plan "remove $PLIST"
# Every node's: the programs they call go too.
TRAYS=$(all_tray_files)
each_tray_file plan_tray_file

# ----------------------------------------------------------------- the programs

say ""
say "the programs"
for name in itsanas itsanas-coordinator itsanas-drive; do
    [ -f "$PREFIX/bin/$name" ] && plan "remove $PREFIX/bin/$name"
done
# The one line linux.sh / macos.sh may have added to a login profile, found
# by its mark so nothing a person wrote is touched.
PATH_MARK='# added by the ITSaNAS installer'
PATH_LINE_RE="^export PATH=.* $PATH_MARK\$"
for profile in "$HOME/.zprofile" "$HOME/.bash_profile" "$HOME/.profile"; do
    if [ -f "$profile" ] && grep -q -- "$PATH_LINE_RE" "$profile"; then
        plan "remove the PATH line the installer added to $profile"
    fi
done
[ -d "$HOME/src-itsanas" ] && plan "leave the source checkout at $HOME/src-itsanas (not ours to remove)"

# ------------------------------------------------------------------- the secret

say ""
say "the passphrase"
FOUND_SECRET=0
for secret in "$HOME/.itsanas-passphrase" "$NODE_HOME/passphrase" "$ENV_DIR/environment" "$ENV_DIR"/*.environment; do
    if [ -f "$secret" ]; then
        plan "remove $secret"
        FOUND_SECRET=1
    fi
done
[ "$FOUND_SECRET" -eq 0 ] && plan "none found"

# ------------------------------------------------------------------ the account

say ""
say "the account"
if [ -d "$NODE_HOME" ]; then
    if [ "$PURGE" -eq 1 ]; then
        plan "REMOVE $NODE_HOME — the sealed master secret and every chunk on this machine"
        plan "anything here and nowhere else is gone for good"
        plan_folder "$NODE_HOME"
    else
        plan "keep $NODE_HOME (pass --purge-account to remove it)"
    fi
else
    plan "no node at $NODE_HOME"
fi
for instance_home in "$HOME"/.itsanas-*; do
    [ -d "$instance_home" ] && plan "keep $instance_home (an instance: clean.sh --instance NAME --purge-account)"
done

# --------------------------------------------------------------- the coordinator
#
# `coordinator.sh` installs somewhere else entirely: a **system** unit in /etc,
# a binary in /usr/local/bin, a system user, and state in /var/lib. None of that
# is under $HOME, so the member clean-up above walks straight past it.
#
# This was found by reading `coordinator.sh` after writing the rest of this
# script, not by running it — which means the first version of this file would
# have reported "everything removed" on a machine still running a coordinator
# as a system service. That is the exact shape of failure this project keeps
# producing: a claim of completeness over a list assembled from memory.
#
# The state directory is the member directory. Removing it does not destroy
# anybody's files, but it does mean members who have not pinned each other
# cannot find each other again, so it takes its own flag and takes the system
# user with it — a user without its files is an orphan uid on the disk.

COORD_UNIT_SYS="/etc/systemd/system/itsanas-coordinator.service"
COORD_BIN="/usr/local/bin/itsanas-coordinator"
COORD_STATE="/var/lib/itsanas-coordinator"
COORD_USER="itsanas-coord"

COORD_FOUND=0
[ -f "$COORD_UNIT_SYS" ] && COORD_FOUND=1
[ -f "$COORD_BIN" ] && COORD_FOUND=1
[ -d "$COORD_STATE" ] && COORD_FOUND=1

say ""
say "the coordinator"
if [ "$COORD_FOUND" -eq 0 ]; then
    plan "no coordinator installed here"
else
    [ -f "$COORD_UNIT_SYS" ] && plan "stop and remove $COORD_UNIT_SYS"
    [ -f "$COORD_BIN" ] && plan "remove $COORD_BIN"
    if [ "$PURGE_COORD" -eq 1 ]; then
        [ -d "$COORD_STATE" ] && plan "REMOVE $COORD_STATE - the member directory"
        plan "remove the system user $COORD_USER"
    else
        [ -d "$COORD_STATE" ] && plan "keep $COORD_STATE (pass --purge-coordinator to remove it)"
    fi
    # Saying it now, while nothing has happened yet, rather than failing on the
    # first rm and leaving a half-removed service.
    if [ "$(id -u)" -ne 0 ]; then
        plan "NOTE: this needs root. Re-run with sudo, or the coordinator stays."
    fi
fi

if [ "$DO_IT" -eq 0 ]; then
    say ""
    say "Nothing was changed. Add --yes to do it."
    exit 0
fi

# Before anything stops: a refused passphrase leaves the machine as it was.
require_passphrase

say ""

# The service first. Removing a binary out from under a running daemon leaves a
# process with a deleted executable, which restarts into nothing and reports it
# in a journal nobody is reading.
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now itsanas >/dev/null 2>&1 || true
    systemctl --user disable --now itsanas-coordinator >/dev/null 2>&1 || true
    for running in $(systemctl --user list-units --all --plain --no-legend 'itsanas@*' 2>/dev/null | awk '{print $1}'); do
        systemctl --user disable --now "$running" >/dev/null 2>&1 || true
    done
fi
if command -v launchctl >/dev/null 2>&1 && [ -f "$PLIST" ]; then
    launchctl unload "$PLIST" >/dev/null 2>&1 || true
fi

rm -f "$UNIT" "$TEMPLATE" "$COORD_UNIT" "$PLIST"
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload >/dev/null 2>&1 || true
fi
say "service removed"
drain_before_purge "$ENV_DIR/environment"
if [ -n "$TRAYS" ]; then
    each_tray_file remove_tray_file
    say "tray icons removed"
fi

for name in itsanas itsanas-coordinator itsanas-drive; do
    rm -f "$PREFIX/bin/$name"
done
say "programs removed from $PREFIX/bin"

# Rewritten in place (cat >, not mv) so a profile that is a symlink into a
# dotfiles repository stays one, with its permissions.
for profile in "$HOME/.zprofile" "$HOME/.bash_profile" "$HOME/.profile"; do
    [ -f "$profile" ] && grep -q -- "$PATH_LINE_RE" "$profile" || continue
    kept=$(mktemp)
    grep -v -- "$PATH_LINE_RE" "$profile" > "$kept" || true
    cat "$kept" > "$profile"
    rm -f "$kept"
    say "PATH line removed from $profile"
done

for secret in "$HOME/.itsanas-passphrase" "$NODE_HOME/passphrase" "$ENV_DIR/environment" "$ENV_DIR"/*.environment; do
    [ -f "$secret" ] && rm -f "$secret"
done
say "passphrase files removed"

if [ "$PURGE" -eq 1 ] && [ -d "$NODE_HOME" ]; then
    remove_folder "$NODE_HOME"
    rm -rf "$NODE_HOME"
    say "account removed from $NODE_HOME"
elif [ -d "$NODE_HOME" ]; then
    say "account left at $NODE_HOME"
fi

if [ "$COORD_FOUND" -eq 1 ]; then
    if [ "$(id -u)" -ne 0 ]; then
        warn "not root: the coordinator was left alone"
        say "  Re-run with sudo to remove $COORD_UNIT_SYS and $COORD_BIN."
    else
        if command -v systemctl >/dev/null 2>&1; then
            systemctl disable --now itsanas-coordinator >/dev/null 2>&1 || true
            systemctl disable --now itsanas-coordinator-update.timer >/dev/null 2>&1 || true
        fi
        rm -f "$COORD_UNIT_SYS" "$COORD_BIN" \
            /etc/systemd/system/itsanas-coordinator-update.service \
            /etc/systemd/system/itsanas-coordinator-update.timer \
            /usr/local/sbin/itsanas-coordinator-update
        if command -v systemctl >/dev/null 2>&1; then
            systemctl daemon-reload >/dev/null 2>&1 || true
        fi
        say "coordinator service and binary removed"

        if [ "$PURGE_COORD" -eq 1 ]; then
            rm -rf "$COORD_STATE"
            # The user last, and only with its files: a system user whose
            # directory is gone is tidy, a directory whose owner is gone is an
            # orphan uid that the next system user to be created inherits.
            if command -v userdel >/dev/null 2>&1; then
                userdel "$COORD_USER" >/dev/null 2>&1 || true
            elif command -v deluser >/dev/null 2>&1; then
                deluser --system "$COORD_USER" >/dev/null 2>&1 || true
            fi
            say "coordinator state and system user removed"
        elif [ -d "$COORD_STATE" ]; then
            say "coordinator state left at $COORD_STATE"
        fi
    fi
fi

# A daemon that is gone is still a holder in somebody else's ledger until they
# notice. Saying so is the difference between "I uninstalled it" and "my
# friend's replica count silently dropped".
say ""
say "Note: other members still count this machine as holding their data until"
say "their next audit withdraws it. If this was a host for somebody, tell them."
