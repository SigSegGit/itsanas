#!/usr/bin/env sh
# Take a machine with nothing on it to a running ITSaNAS node, in one command.
#
#   curl -fsSL https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/provision.sh |
#     ITSANAS_PASSPHRASE='...' sh -s -- --username nicolas --pledge 100G --keep 10G
#
# What this is, and why it is not `linux.sh`
# ------------------------------------------
#
# `install/linux.sh` compiles and installs. That is all it does, deliberately:
# it touches no keys, creates no account, and writes no secret anywhere. Getting
# from "installed" to "a node that is actually a member of something" was five
# more commands typed by hand, in an order nobody had written down, and half of
# them needed values from another machine.
#
# This is that order, written down and made repeatable. It is the artefact you
# keep when you rebuild the machine: run it again on a fresh install and you get
# the same node back.
#
# **It handles the passphrase, and that is the whole reason it is separate.** A
# daemon cannot be prompted, so the passphrase has to be put somewhere systemd
# can read it. That is a real trade — anything running as you can read that file
# — and it belongs in a script you read before running, not buried in an
# installer's last step.
#
# Why not a container
# -------------------
#
# The question comes up because a Pi carrying several services invites the crash
# that takes the rest down with it, and because a rebuild should be one command.
# The first is answered by cgroups, which the systemd units already set. The
# second is answered by this file.
#
# What a container would add is a prebuilt image — and there is not one, so on
# aarch64 you would build it on the Pi, which costs exactly what building the
# binary costs. You would pay `--network host` (discovery is a UDP broadcast a
# bridge does not carry) and a bind mount (redb memory-maps its index) for a
# benefit that does not arrive until somebody publishes images. `docs/PORTING.md`
# §3b has the long form and the conditions that would reverse it.
#
# Same constraints as the other scripts here: POSIX sh, no `set -e`, idempotent.

set -u

VERSION="1.0"
INSTALLER="https://raw.githubusercontent.com/SigSegGit/itsanas/main/install/linux.sh"

if [ -t 1 ] && [ -z "${NO_COLOR:-}" ]; then
    C_OK=$(printf '\033[32m'); C_WARN=$(printf '\033[33m')
    C_ERR=$(printf '\033[31m'); C_DIM=$(printf '\033[2m'); C_OFF=$(printf '\033[0m')
else
    C_OK=''; C_WARN=''; C_ERR=''; C_DIM=''; C_OFF=''
fi

step()  { printf '\n%s==>%s %s\n' "$C_DIM" "$C_OFF" "$*"; }
ok()    { printf '  %sok%s   %s\n' "$C_OK" "$C_OFF" "$*"; }
warn()  { printf '  %swarn%s %s\n' "$C_WARN" "$C_OFF" "$*"; }
info()  { printf '       %s\n' "$*"; }
die() {
    printf '\n%serror%s %s\n' "$C_ERR" "$C_OFF" "$1"
    shift
    for line in "$@"; do printf '       %s\n' "$line"; done
    printf '\n'
    exit 1
}
have() { command -v "$1" >/dev/null 2>&1; }

USERNAME=""
PHRASE_FILE=""
COORDINATOR=""
COORDINATOR_DEVICE=""
ANNOUNCE=""
INVITE=""
PLEDGE=""
KEEP=""
LISTEN=""
FOLDER=""
PEER=""
REMOTE=""
INSTANCE=""
DO_SERVICE=1
SERVICE_OK=0
DO_INSTALL=1

usage() {
    cat <<'USAGE'
Provision an ITSaNAS node

  ITSANAS_PASSPHRASE='...' sh install/provision.sh --username NAME [options]

The account
  --username NAME        the account this machine belongs to (required)
  --phrase-file PATH     restore an existing account from its 24 words
                         instead of creating a new one

The network
  --announce HOST:PORT          what to publish, if members outside this
                                network reach this machine at a forwarded
                                port or a public IPv6 address. Leave it out
                                on a machine that moves
  --coordinator HOST:PORT        where members find each other
  --coordinator-device ID        the coordinator's device id, which you pin
  --invite CODE                  an invitation, if the coordinator needs one
  --peer HOST:PORT               a peer to sync with directly (repeatable)

This machine
  --pledge SIZE          space offered to other members, e.g. 100G
  --keep SIZE            space this machine may use for your own data, e.g. 10G
                         (or `all`; bounded by the disk and by what --pledge
                         earns, and refused here rather than a fortnight later)
  --listen HOST:PORT     address this node serves on (default 0.0.0.0:9797)
  --folder PATH          the directory kept in step with the account
  --instance NAME        a further node on this machine, for another account:
                         its own home (~/.itsanas-NAME), passphrase file and
                         service (itsanas@NAME). Lowercase letters, digits, -
                         Remove one with: sh install/clean.sh --instance NAME
  --remote-settings on|off
                         whether your other machines and your phone may change
                         the space this one offers, and pause it. Off unless
                         chosen; change it later: itsanas tend allow on|off
  --no-service           do not enable the systemd user unit
  --no-install           the binary is already here; only configure
  --clean                remove what a previous install put here, then stop
                         (a dry run; add --yes to actually do it)
  --help                 this

The passphrase comes from ITSANAS_PASSPHRASE and nowhere else. It unlocks this
machine's keystore, and the service needs it at every start, so it is written to
~/.config/itsanas/environment with mode 600. Anything running as you can read
that file. That is the trade a background service makes; it is not a default
this script picked for you.

Run it twice and the second run changes nothing.
USAGE
}

# ------------------------------------------------------------------- clean-up
#
# Delegation, not a second implementation. There is one uninstaller and it lives
# in `clean.sh`; three copies of a list of paths is how a machine ends up with a
# service pointing at a binary that was removed by the other copy.
#
# Every entry point in this directory takes --clean, checked by
# scripts/check-installers.sh, because "which script do I run to undo this?" is
# a question nobody should have to answer from memory at the wrong moment.
#
# Piped from the network there is no sibling to delegate to, and downloading a
# second script to delete things with is not a thing this should do quietly. It
# says where the script is instead.
run_clean() {
    # `[ -f "$0" ]` first, and it is the whole guard.
    #
    # Piped from the network -- which is the entry point the header of this file
    # advertises -- `$0` is `sh` or `-`, `dirname` answers `.`, and the old
    # version then ran `./clean.sh` from **whatever directory the person happened
    # to be in**. Demonstrated: put a `clean.sh` saying `echo PWNED` in a
    # directory, run the advertised one-liner with --clean from it, and it runs.
    # A script that deletes a service and a passphrase file is a good one to be
    # able to substitute.
    #
    # A `$0` that names a real file means this script was run from a path, so
    # its directory is the checkout it came from. Anything else falls through to
    # the message below.
    if [ -f "$0" ]; then
        here=$(dirname -- "$0")
        if [ -f "$here/clean.sh" ]; then
            exec sh "$here/clean.sh" "$@"
        fi
    fi
    die "--clean needs the checkout" \
        "This was run without install/clean.sh beside it, which happens when" \
        "the script is piped from the network. Clone the repository and:" \
        "" \
        "  sh install/clean.sh          # show what would go" \
        "  sh install/clean.sh --yes    # do it"
}

while [ $# -gt 0 ]; do
    case "$1" in
        --username) [ $# -ge 2 ] || die "--username needs a name"; USERNAME="$2"; shift 2 ;;
        --username=*) USERNAME="${1#--username=}"; shift ;;
        --phrase-file) [ $# -ge 2 ] || die "--phrase-file needs a path"; PHRASE_FILE="$2"; shift 2 ;;
        --phrase-file=*) PHRASE_FILE="${1#--phrase-file=}"; shift ;;
        --announce) [ $# -ge 2 ] || die "--announce needs host:port"; ANNOUNCE="$2"; shift 2 ;;
        --announce=*) ANNOUNCE="${1#--announce=}"; shift ;;
        --coordinator) [ $# -ge 2 ] || die "--coordinator needs host:port"; COORDINATOR="$2"; shift 2 ;;
        --coordinator=*) COORDINATOR="${1#--coordinator=}"; shift ;;
        --coordinator-device) [ $# -ge 2 ] || die "--coordinator-device needs an id"; COORDINATOR_DEVICE="$2"; shift 2 ;;
        --coordinator-device=*) COORDINATOR_DEVICE="${1#--coordinator-device=}"; shift ;;
        --invite) [ $# -ge 2 ] || die "--invite needs a code"; INVITE="$2"; shift 2 ;;
        --invite=*) INVITE="${1#--invite=}"; shift ;;
        --pledge) [ $# -ge 2 ] || die "--pledge needs a size"; PLEDGE="$2"; shift 2 ;;
        --keep) [ $# -ge 2 ] || die "--keep needs a size"; KEEP="$2"; shift 2 ;;
        --keep=*) KEEP="${1#--keep=}"; shift ;;
        --listen) [ $# -ge 2 ] || die "--listen needs host:port"; LISTEN="$2"; shift 2 ;;
        --listen=*) LISTEN="${1#--listen=}"; shift ;;
        --pledge=*) PLEDGE="${1#--pledge=}"; shift ;;
        --folder) [ $# -ge 2 ] || die "--folder needs a path"; FOLDER="$2"; shift 2 ;;
        --folder=*) FOLDER="${1#--folder=}"; shift ;;
        --peer) [ $# -ge 2 ] || die "--peer needs host:port"; PEER="$PEER $2"; shift 2 ;;
        --peer=*) PEER="$PEER ${1#--peer=}"; shift ;;
        --instance) [ $# -ge 2 ] || die "--instance needs a name"; INSTANCE="$2"; shift 2 ;;
        --instance=*) INSTANCE="${1#--instance=}"; shift ;;
        --remote-settings) [ $# -ge 2 ] || die "--remote-settings is on or off"; REMOTE="$2"; shift 2 ;;
        --remote-settings=*) REMOTE="${1#--remote-settings=}"; shift ;;
        --no-service) DO_SERVICE=0; shift ;;
        --no-install) DO_INSTALL=0; shift ;;
        --help|-h) usage; exit 0 ;;
        --clean) shift; run_clean "$@" ;;
        *) die "unknown option: $1" "Run with --help for the list." ;;
    esac
done
case "$REMOTE" in
    "" | on | off) ;;
    *) die "--remote-settings is on or off, not: $REMOTE" ;;
esac

printf '%sITSaNAS provisioning %s%s\n' "$C_DIM" "$VERSION" "$C_OFF"

# ------------------------------------------------------------- what is needed

step "Checking what was asked for"

[ -n "$USERNAME" ] || die "--username is required" \
    "It is the account this machine belongs to. On the first machine it is a" \
    "name you choose; on the second it is the same name, with --phrase-file." \
    "" \
    "  sh install/provision.sh --username nicolas --pledge 100G"

# The passphrase is checked here rather than at the moment it is needed, because
# the moment it is needed is after a forty-minute build.
[ -n "${ITSANAS_PASSPHRASE:-}" ] || die "ITSANAS_PASSPHRASE is not set" \
    "The keystore on this machine is sealed under it, and the service needs it" \
    "at every start. Provide it in the environment:" \
    "" \
    "  ITSANAS_PASSPHRASE='...' sh install/provision.sh --username $USERNAME" \
    "" \
    "Use the same one you used on your other machines only if you want to; the" \
    "passphrase is per-machine and protects this machine's copy of the keys."
ok "passphrase supplied"

# A named instance is a second node on this machine, usually for a second
# account. Everything that would collide gets the name: the home, the
# passphrase file, the unit. The listen port is chosen by `itsanas init` and
# `login`, which look at the other nodes beside this one.
SERVICE=itsanas
UNIT_FILE=itsanas.service
ENV_NAME=environment
if [ -n "$INSTANCE" ]; then
    case "$INSTANCE" in
        *[!a-z0-9-]*|-*|*-) die "--instance must be lowercase letters, digits and inner dashes" \
            "It names a systemd unit, a directory and a file, so nothing that needs quoting." ;;
        # ~/.itsanas-passphrase is the default node's passphrase file; the CLI
        # refuses this name too (config::instance_home).
        passphrase) die "--instance passphrase is reserved" \
            "$HOME/.itsanas-passphrase is the default node's passphrase file, not a node." ;;
    esac
    [ "${#INSTANCE}" -le 32 ] || die "--instance is longer than 32 characters"
    if [ -n "${ITSANAS_HOME:-}" ] && [ "$ITSANAS_HOME" != "$HOME/.itsanas-$INSTANCE" ]; then
        die "ITSANAS_HOME and --instance disagree" \
            "--instance $INSTANCE keeps its node in $HOME/.itsanas-$INSTANCE." \
            "Unset ITSANAS_HOME, or leave --instance out."
    fi
    ITSANAS_HOME="$HOME/.itsanas-$INSTANCE"
    export ITSANAS_HOME
    SERVICE="itsanas@$INSTANCE"
    UNIT_FILE="itsanas@.service"
    ENV_NAME="$INSTANCE.environment"
    ok "instance $INSTANCE: node in $ITSANAS_HOME, service $SERVICE"
fi

if [ -n "$PHRASE_FILE" ]; then
    [ -r "$PHRASE_FILE" ] || die "cannot read $PHRASE_FILE" \
        "It should hold the 24 recovery words, separated by spaces."
    words=$(tr -s '[:space:]' ' ' < "$PHRASE_FILE" | wc -w)
    [ "$words" -eq 24 ] || die "$PHRASE_FILE has $words words, not 24" \
        "A recovery phrase is exactly twenty-four words."
    ok "recovery phrase: 24 words, so this machine joins an existing account"
else
    ok "no phrase given, so this machine creates the account"
fi

if [ -n "$COORDINATOR" ] && [ -z "$COORDINATOR_DEVICE" ]; then
    warn "a coordinator without --coordinator-device is not pinned"
    info "A coordinator hands out addresses and is never trusted to say who"
    info "lives at one. Without the device id, this node will believe whatever"
    info "answers at that address. Get it from the coordinator's operator."
fi

# The same reason as the check above, for a passphrase `itsanas init` would
# refuse after the build. Only for an account about to be made: a node already
# here keeps the passphrase it has, whatever its length. The binary holds the
# whole rule (6 to 128 characters); this is the early word on the usual mistake.
if [ ! -f "${ITSANAS_HOME:-$HOME/.itsanas}/keystore.bin" ] && [ "${#ITSANAS_PASSPHRASE}" -lt 6 ]; then
    die "ITSANAS_PASSPHRASE is too short for a new account" \
        "A new passphrase is 6 to 128 characters."
fi

# ------------------------------------------------------------------- install

BIN="$HOME/.local/bin/itsanas"

if [ "$DO_INSTALL" -eq 1 ]; then
    step "Installing"
    if [ -x "$BIN" ]; then
        ok "$($BIN --version 2>/dev/null) is already here"
        info "Re-run with --no-install to skip this check entirely."
    fi
    if have curl; then
        curl -fsSL "$INSTALLER" | sh -s -- --yes --no-smoke \
            || die "the installer failed" "Its output is above."
    elif have wget; then
        wget -q -O - "$INSTALLER" | sh -s -- --yes --no-smoke \
            || die "the installer failed" "Its output is above."
    else
        die "neither curl nor wget is here" \
            "Install one, or run install/linux.sh from a checkout and then" \
            "re-run this with --no-install."
    fi
fi

[ -x "$BIN" ] || die "no itsanas binary at $BIN" \
    "The install step did not produce one. Its output is above."
ok "$($BIN --version 2>/dev/null)"

# -------------------------------------------------------------- the account

step "A node that is already running"

# Everything below this line opens the node's state, and redb allows exactly
# one writer: with the daemon up, `pledge`, `folder`, `coordinator`, `register`
# and `status` all refuse with "already open in another process". That is the
# correct behaviour from the store and it makes this script fail on precisely
# the machines it has already succeeded on -- the second run of an installer is
# the run where the service exists.
#
# So: stop it, configure, and start it again in the service step below.
WAS_ACTIVE=0
if have systemctl && systemctl --user is-active "$SERVICE" >/dev/null 2>&1; then
    WAS_ACTIVE=1
    if systemctl --user stop "$SERVICE" 2>/dev/null; then
        ok "stopped $SERVICE so the store can be opened"
    else
        die "itsanas.service is running and could not be stopped"             "Only one process may hold the node's state. Stop it with:"             "  systemctl --user stop itsanas"
    fi
else
    ok "nothing is holding the node's state"
fi

step "The account"

# `init` refuses to overwrite an existing node, and that refusal is the thing
# that makes this script safe to re-run: it will not destroy a master secret
# because somebody repeated a command.
#
# The test is for the keystore, not for `itsanas status`. Status was the
# first version and it does not discriminate: it exits non-zero when there
# is no node *and* when there is one the running daemon holds open, so on a
# machine where this script had already succeeded -- daemon up, which is the
# whole point -- the second run decided the node was missing and went on to
# `init`. That was caught by `init` refusing, so nothing was destroyed; the
# guard was still asking a question whose answer it could not read.
#
# keystore.bin is the sealed master secret. Its presence is what "there is a
# node here" means, and reading a directory entry needs no lock and no
# passphrase.
NODE_HOME="${ITSANAS_HOME:-$HOME/.itsanas}"
if [ -f "$NODE_HOME/keystore.bin" ]; then
    ok "a node already exists here; leaving it alone"
elif [ -n "$PHRASE_FILE" ]; then
    $BIN login --username "$USERNAME" --phrase-file "$PHRASE_FILE" \
        || die "could not restore the account" \
               "The phrase and the username have to match the ones used when" \
               "the account was created."
    ok "restored $USERNAME on this machine"
else
    PHRASE_OUT=$(mktemp)
    if $BIN init --username "$USERNAME" > "$PHRASE_OUT" 2>&1; then
        cat "$PHRASE_OUT"
        printf '\n'
        warn "WRITE THOSE TWENTY-FOUR WORDS DOWN, ON PAPER, NOW"
        info "They are the only way to recover this account on a new machine."
        info "They are not stored anywhere else and cannot be reissued."
        rm -f "$PHRASE_OUT"
    else
        cat "$PHRASE_OUT"
        rm -f "$PHRASE_OUT"
        die "could not create the account" "The output is above."
    fi
fi

# ------------------------------------------------------------ configuration

step "Configuring this machine"

# Both numbers go through `space --apply`, which is the one place the arithmetic
# lives: it knows the free space on the disk this node actually sits on, and it
# knows the 30/70 split that says what a pledge earns. Setting them
# separately here would be a third copy of a rule that already has two homes,
# and the failure mode of a third copy is a machine that accepts numbers the
# coordinator will refuse a fortnight later.
if [ -n "$PLEDGE" ] || [ -n "$KEEP" ]; then
    set -- space
    [ -n "$PLEDGE" ] && set -- "$@" --pledge "$PLEDGE"
    [ -n "$KEEP" ] && set -- "$@" --keep "$KEEP"
    $BIN "$@" --apply || die "these numbers do not fit this machine" \
        "The reason is above. Lower --keep, raise --pledge, or free some disk."
else
    warn "no --pledge, so this node offers nothing and hosts nobody"
    info "A node that pledges nothing is a client, not a member."
fi

if [ -n "$REMOTE" ]; then
    $BIN tend allow "$REMOTE" || die "could not set the settings from your other machines to $REMOTE"
fi

# Before the coordinator step, not after: `register` publishes this address,
# so setting it afterwards would leave the directory handing other members a
# port this node does not answer on.
if [ -n "$LISTEN" ]; then
    $BIN listen "$LISTEN" || die "could not set the listen address to $LISTEN"
fi

# Same reason, one step further out: what gets published is this, when it is
# set. Nothing here can check that the address reaches this machine -- that is
# a router forward or an IPv6 firewall rule, on equipment this script has no
# business touching -- so a wrong one makes the node unreachable silently.
if [ -n "$ANNOUNCE" ]; then
    $BIN announce "$ANNOUNCE" || die "could not set the announced address to $ANNOUNCE"
fi

if [ -n "$FOLDER" ]; then
    mkdir -p "$FOLDER" || die "could not create $FOLDER"
    $BIN folder "$FOLDER" || die "could not set the synced folder"
fi

for address in $PEER; do
    $BIN peer add "$address" || warn "could not add the peer $address"
done

if [ -n "$COORDINATOR" ]; then
    if [ -n "$COORDINATOR_DEVICE" ]; then
        $BIN coordinator "$COORDINATOR" --device "$COORDINATOR_DEVICE" \
            || die "could not set the coordinator"
    else
        $BIN coordinator "$COORDINATOR" || die "could not set the coordinator"
    fi

    if [ -n "$INVITE" ]; then
        $BIN register --invite "$INVITE" || die "the coordinator refused this account" \
            "An invitation is good for one account and expires. Ask the member" \
            "who issued it for another:  itsanas invite"
    else
        $BIN register || die "the coordinator refused this account" \
            "If it admits by invitation, you need a code from a member:" \
            "  itsanas invite      (on a machine that is already a member)" \
            "then re-run this with --invite <code>."
    fi
fi

# Read the node's own summary here, while nothing holds the store. After the
# service starts, `itsanas status` cannot open it -- so the Done block below
# prints what was read at this point rather than running a command that will
# fail once the script has succeeded.
SUMMARY=$($BIN status 2>/dev/null | head -12)

# ----------------------------------------------------------------- service

if [ "$DO_SERVICE" -eq 1 ]; then
    step "The service"

    if ! have systemctl; then
        warn "no systemd here; start the daemon by hand with: itsanas daemon"
    else
        ENV_DIR="$HOME/.config/itsanas"
        mkdir -p "$ENV_DIR" || die "could not create $ENV_DIR"

        # 600 before the secret goes in, not after. Writing it first and
        # chmodding second leaves a window in which it is world-readable, and
        # the window is exactly as long as the machine is slow.
        ENV_FILE="$ENV_DIR/$ENV_NAME"
        : > "$ENV_FILE" || die "could not create $ENV_FILE"
        chmod 600 "$ENV_FILE" || die "could not restrict $ENV_FILE"
        printf 'ITSANAS_PASSPHRASE=%s\n' "$ITSANAS_PASSPHRASE" >> "$ENV_FILE"
        ok "$ENV_FILE (mode 600)"

        # The unit itself comes from install/linux.sh. It used to be told
        # --no-service here, on the reasoning that the service must not start
        # before the passphrase is in place. That reasoning was wrong in a way
        # that made this whole branch dead code: linux.sh *writes* the unit and
        # reloads systemd, and never enables or starts anything. So the flag
        # suppressed the only step that creates the file, this branch found no
        # unit on every run, and the summary at the bottom still told the reader
        # to run `journalctl --user -u itsanas`. Found by reading the Pi after a
        # green run -- the script reported success and the unit was not there.
        # `systemctl --user` has to find the user manager's bus, and it looks
        # for it through XDG_RUNTIME_DIR. A login shell sets that; a detached
        # context does not -- `ssh host 'command'`, cron, a nohup'd
        # provisioning run -- and systemctl then fails with a message about
        # $DBUS_SESSION_BUS_ADDRESS that says nothing about this service. Which
        # is how a reinstall script is actually run: not by somebody sitting at
        # a prompt.
        if [ -z "${XDG_RUNTIME_DIR:-}" ] && [ -d "/run/user/$(id -u)" ]; then
            XDG_RUNTIME_DIR="/run/user/$(id -u)"
            export XDG_RUNTIME_DIR
            ok "XDG_RUNTIME_DIR was unset; using $XDG_RUNTIME_DIR"
        fi

        UNIT="$HOME/.config/systemd/user/$UNIT_FILE"
        if [ -f "$UNIT" ]; then
            ok "the unit is already installed"
        else
            warn "no unit at $UNIT"
            info "Run install/linux.sh without --no-service to write it, then"
            info "re-run this with --no-install."
        fi

        if [ -f "$UNIT" ]; then
            systemctl --user daemon-reload 2>/dev/null
            if systemctl --user enable --now "$SERVICE" 2>/dev/null; then
                ok "$SERVICE is enabled and running"
                SERVICE_OK=1
            else
                warn "could not enable the service"
                info "Look at:  systemctl --user status $SERVICE"
            fi

            # Without lingering, a user service stops when the last session
            # ends. On a headless machine that means it runs only while
            # somebody is logged in over ssh, which is the opposite of what a
            # storage node is for.
            if have loginctl; then
                if loginctl show-user "$(id -un)" 2>/dev/null | grep -q '^Linger=yes'; then
                    ok "lingering is on: it keeps running with nobody logged in"
                else
                    warn "lingering is off, so the node stops when you log out"
                    info "  sudo loginctl enable-linger $(id -un)"
                fi
            fi
        fi
    fi
fi

# --------------------------------------------------------------------- tray

# The tray icon, on a desktop only: scripts/tray-autostart.sh writes nothing on
# a Pi or a server (no DISPLAY, no WAYLAND_DISPLAY) and says so in one line.
# Looked for beside this script only when it was run from a path -- piped from
# the network, `$0` is `sh` and its directory is wherever the person stood
# (run_clean says why that matters) -- else in the checkout linux.sh keeps.
TRAY_AUTOSTART=""
if [ -f "$0" ] && [ -r "$(dirname -- "$0")/../scripts/tray-autostart.sh" ]; then
    TRAY_AUTOSTART="$(dirname -- "$0")/../scripts/tray-autostart.sh"
elif [ -r "$HOME/.local/src/itsanas/scripts/tray-autostart.sh" ]; then
    TRAY_AUTOSTART="$HOME/.local/src/itsanas/scripts/tray-autostart.sh"
fi
if [ -n "$TRAY_AUTOSTART" ]; then
    step "The tray icon"
    ITSANAS_BIN="$BIN" sh "$TRAY_AUTOSTART" install "$INSTANCE" \
        || warn "the tray icon was not set up; the node itself is unaffected"
fi

# -------------------------------------------------------------------- check

step "Does it work here?"

HERE=$(CDPATH='' cd -- "$(dirname -- "$0")" 2>/dev/null && pwd)
SMOKE=""
for candidate in "$HERE/../scripts/smoke.sh" "$HOME/.local/src/itsanas/scripts/smoke.sh"; do
    [ -r "$candidate" ] && SMOKE="$candidate" && break
done

if [ -n "$SMOKE" ]; then
    (unset ITSANAS_HOME; sh "$SMOKE" "$BIN") || die "it installed and it does not work" \
        "The output above says which step. This is the interesting kind of" \
        "failure and is worth reporting."
else
    # The smoke script needs a home of its own, so falling back to --version is
    # a real loss rather than an equivalent check. Say so.
    warn "scripts/smoke.sh was not found; only checked that the binary runs"
    info "It is in the checkout at ~/.local/src/itsanas."
fi

# --------------------------------------------------------------------- next

step "Done"

[ -n "$SUMMARY" ] && printf '%s
' "$SUMMARY"

# If this script stopped the daemon and did not start one, it owes the machine
# the state it found it in.
if [ "$WAS_ACTIVE" -eq 1 ] && [ "$SERVICE_OK" -eq 0 ]; then
    if systemctl --user start "$SERVICE" 2>/dev/null; then
        SERVICE_OK=1
    else
        warn "$SERVICE was running when this started and is now stopped"
        info "  systemctl --user start $SERVICE"
    fi
fi

# What this prints is what the machine is, not what the script meant to do.
# The first version printed the journalctl line unconditionally, on a machine
# where the unit had never been written -- a summary that reports intent is a
# summary that lies on exactly the runs you needed it not to.
if [ "$SERVICE_OK" -eq 1 ]; then
    cat <<NEXT

       Watch it:      journalctl --user-unit $SERVICE -f
                      (--user-unit, not --user -u: the second asks for a
                       per-user journal, which Debian 13 does not keep,
                       and answers "No journal files were found" while
                       the service is running fine)
       Stop it:       systemctl --user stop $SERVICE
       Ask it:        itsanas status

       To rebuild this machine, keep the command you just ran. That is the
       whole point of this script: it is the artefact, not the machine.
NEXT
else
    cat <<NEXT

       There is no background service on this machine. Run the daemon by
       hand when you want the node up:

           itsanas daemon

       Ask it:        itsanas status

       To rebuild this machine, keep the command you just ran. That is the
       whole point of this script: it is the artefact, not the machine.
NEXT
fi
