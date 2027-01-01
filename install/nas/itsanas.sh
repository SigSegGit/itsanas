#!/bin/sh
# `itsanas` inside the NAS image (install/nas/Dockerfile): what the container
# starts, and what a person gets who opens a terminal in it.
#
# A NAS has no screen and its owner may have no terminal, so everything is
# said in the container's settings (install/nas/compose.yml) and the first
# start does what `itsanas setup` asks a person. Later starts change nothing,
# unless those settings changed.
#
# Started as root, it takes the identity PUID:PGID before running anything of
# ITSaNAS: the synced files then belong to a user of the NAS, and a command
# typed in the container's terminal leaves nothing the service cannot read.
# Started as somebody else (`user:` in the compose file), it stays that user.
#
# POSIX sh, no bashisms; tested by scripts/check-installers/nas.sh.
set -u

PROGRAM="${ITSANAS_PROGRAM:-/usr/local/lib/itsanas/itsanas}"
DATA="${ITSANAS_DATA_DIR:-/data}"
FILES="${ITSANAS_FILES_DIR:-/files}"
MOUNTS="${ITSANAS_MOUNTS:-/proc/self/mountinfo}"
export ITSANAS_HOME="$DATA/home"
# What this script remembers from one start to the next.
STATE="$DATA/start"
export HOME="$STATE"

say() { printf 'itsanas: %s\n' "$*"; }

# Stay up and quiet: a container that ends is started again at once by the
# NAS, and would ask the network the same refused question every minute.
# A time in seconds wakes it; without one, only a stop does.
hold() {
    # The health check reads it: waiting for a person is not healthy.
    sleep "${1:-2147483647}" &
    nap=$!
    trap 'kill "$nap" 2>/dev/null; exit 0' TERM INT
    wait "$nap"
    trap - TERM INT
}

# A setting this script cannot work with: said once, then wait.
stop_here() {
    say "$*"
    say "Change the container's settings, then start it again."
    hold
    exit 1
}

# Whether the directory mounted at $1 is the one mounted at $2, or inside it.
# The two have other names in here, so the NAS's own are compared: the disk,
# and the path on it.
inside() {
    awk -v a="$1" -v b="$2" '
        $5 == a { disk_a = $3; path_a = $4 }
        $5 == b { disk_b = $3; path_b = $4 }
        END {
            sub(/\/$/, "", path_a); sub(/\/$/, "", path_b)
            exit !(disk_a == disk_b && index(path_a "/", path_b "/") == 1)
        }' "$MOUNTS"
}

mounted() {
    awk -v at="$1" '$5 == at { found = 1 } END { exit !found }' "$MOUNTS"
}

number() {
    case "$1" in '' | *[!0-9]*) return 1 ;; esac
}

# A value inside the 'single quotes' of an answers file.
plain() {
    case "$2" in
        *"'"* | *'
'*) stop_here "$1 holds a quote or a line break." ;;
    esac
}

# Docker makes a missing directory as root, so an empty one is given to the
# user. A share that holds something keeps its owner: that is the person's to
# decide, and the start says so if nothing can be written there.
give_the_directories() {
    mkdir -p "$DATA" "$FILES"
    for at in "$DATA" "$FILES"; do
        [ -n "$(ls -A "$at")" ] || chown "$uid:$gid" "$at"
    done
    mkdir -p "$ITSANAS_HOME" "$STATE"
    was=$(stat -c %u:%g "$ITSANAS_HOME")
    [ "$was" != "$uid:$gid" ] || return 0
    # Another user than last time, or a first start: what is ITSaNAS's goes to
    # the new one, and so do the files it had written for the one before.
    chown -R "$uid:$gid" "$ITSANAS_HOME" "$STATE"
    [ "${was%%:*}" = 0 ] || find "$FILES" -user "${was%%:*}" -exec chown -h "$uid:$gid" {} +
}

become_the_user() {
    [ "$(id -u)" = 0 ] || return 0
    uid="${PUID:-1000}"
    gid="${PGID:-1000}"
    number "$uid" && number "$gid" || stop_here "PUID and PGID are numbers: on the NAS, \`id NAME\` shows them."
    [ "$uid" != 0 ] || stop_here "PUID is 0, the administrator: choose the user your files belong to."
    if [ "${1:-}" = start ]; then
        give_the_directories
    fi
    export ITSANAS_DROPPED=1
    exec setpriv --reuid="$uid" --regid="$gid" --clear-groups --no-new-privs \
        --inh-caps=-all --bounding-set=-all "$0" "$@"
}

read_the_passphrase() {
    if [ -n "${ITSANAS_PASSPHRASE_FILE:-}" ]; then
        ITSANAS_PASSPHRASE=$(cat "$ITSANAS_PASSPHRASE_FILE" 2>/dev/null) ||
            stop_here "the file of ITSANAS_PASSPHRASE_FILE cannot be read: $ITSANAS_PASSPHRASE_FILE"
        export ITSANAS_PASSPHRASE
    fi
    # Set and empty would be taken for a passphrase; unset, a terminal asks.
    [ -n "${ITSANAS_PASSPHRASE:-}" ] || unset ITSANAS_PASSPHRASE
}

answers() {
    at="${ITSANAS_COORDINATOR:-itsanas.ngas.fr:9898}"
    printf "account = 'join'\nusername = '%s'\nfrom = '%s'\ncoordinator = '%s'\n" \
        "$ITSANAS_USERNAME" "$at" "$at"
    [ -z "${ITSANAS_COORDINATOR_DEVICE:-}" ] ||
        printf "coordinator_device = '%s'\n" "$ITSANAS_COORDINATOR_DEVICE"
    [ -z "${ITSANAS_OFFER:-}" ] || printf "pledge = '%s'\n" "$ITSANAS_OFFER"
    case "${ITSANAS_REMOTE_SETTINGS:-}" in
        on) printf 'remote_settings = true\n' ;;
        off) printf 'remote_settings = false\n' ;;
    esac
    printf "folder = '%s'\nservice = false\ntray = false\nverify_seconds = 5\n" "$FILES"
}

there() { [ -f "$ITSANAS_HOME/keystore.bin" ]; }

# An account with an address needs the code mailed there. Asked for once per
# ten minutes at most, whatever restarts the container -- unless the one mailed
# was tried: a code works once, whatever else was wrong.
mail_a_code() {
    asked="$STATE/code-asked"
    tried="$STATE/code-tried"
    if [ -n "${ITSANAS_EMAIL_CODE:-}" ] && [ "$(cat "$tried" 2>/dev/null)" != "$ITSANAS_EMAIL_CODE" ]; then
        printf '%s' "$ITSANAS_EMAIL_CODE" > "$tried"
        say "The code given is spent: a code works once. A new one is asked for."
        rm -f "$asked"
    fi
    [ -z "$(find "$asked" -mmin -10 2>/dev/null)" ] || return 0
    : > "$asked"
    set -- email code "$ITSANAS_USERNAME"
    [ -z "${ITSANAS_COORDINATOR:-}" ] || set -- "$@" --coordinator "$ITSANAS_COORDINATOR"
    [ -z "${ITSANAS_COORDINATOR_DEVICE:-}" ] || set -- "$@" --device "$ITSANAS_COORDINATOR_DEVICE"
    "$PROGRAM" "$@"
}

set_up() {
    wanted="$STATE/answers.toml"
    done_with="$STATE/answers.done"
    if [ -z "${ITSANAS_USERNAME:-}" ]; then
        there && return 0
        stop_here "ITSANAS_USERNAME is the name of your account. Make the account on a phone or a computer first."
    fi
    plain ITSANAS_USERNAME "$ITSANAS_USERNAME"
    plain ITSANAS_OFFER "${ITSANAS_OFFER:-}"
    case "${ITSANAS_REMOTE_SETTINGS:-}" in
        "" | on | off) ;;
        *) stop_here "ITSANAS_REMOTE_SETTINGS is on or off, not: $ITSANAS_REMOTE_SETTINGS" ;;
    esac
    plain ITSANAS_COORDINATOR "${ITSANAS_COORDINATOR:-}"
    plain ITSANAS_COORDINATOR_DEVICE "${ITSANAS_COORDINATOR_DEVICE:-}"
    answers > "$wanted"
    # What the person changed since from their phone or computer stays: only
    # changed container settings are applied again.
    there && cmp -s "$wanted" "$done_with" && return 0
    pause=60
    while :; do
        said="$STATE/setup.said"
        # Waited for rather than run in front, so that a stop is heard.
        "$PROGRAM" setup --answers "$wanted" > "$said" 2>&1 &
        busy=$!
        trap 'kill "$busy" 2>/dev/null; exit 0' TERM INT
        wait "$busy"
        ended=$?
        trap - TERM INT
        cat "$said"
        if there && grep -q 'already holds the account' "$said"; then
            stop_here "this data directory is another account's. ITSANAS_USERNAME changed?"
        fi
        # The last two steps look at the network and change nothing: a NAS
        # whose router lets nobody in is set up all the same. Any other that
        # failed left something undone, and running would hide it.
        if [ "$ended" = 0 ] || grep -q 'setup stopped at step [0-9]* (\(Connectivity\|Does it work?\))' "$said"; then
            cp "$wanted" "$done_with"
            return 0
        fi
        if grep -q 'setup stopped at step [0-9]* (Space offered to others)' "$said"; then
            stop_here "the space of ITSANAS_OFFER was refused, for the reason above: offer less, or put /data on a bigger disk."
        fi
        if grep -q 'nothing opens with this username' "$said"; then
            mail_a_code
            say "The account did not open. One of these:"
            say "- it has an email address: put the code mailed there in ITSANAS_EMAIL_CODE, within 15 minutes;"
            say "- it keeps no recovery copy: on your phone or computer, Settings, Account and security, \"Keep a recovery copy\";"
            say "- ITSANAS_USERNAME or ITSANAS_PASSPHRASE is not the account's."
            stop_here "Nothing was written here."
        fi
        say "Not set up yet; tried again in $pause seconds."
        hold "$pause"
        [ "$pause" -ge 1800 ] || pause=$((pause * 2))
    done
}

start() {
    mounted "$DATA" || stop_here "$DATA is not a directory of the NAS: this machine's keys would be lost with the container."
    mounted "$FILES" || stop_here "$FILES is not a directory of the NAS: your files would be lost with the container."
    mkdir -p "$ITSANAS_HOME" "$STATE" 2>/dev/null
    for at in "$ITSANAS_HOME" "$STATE" "$FILES"; do
        [ -w "$at" ] || stop_here "$at cannot be written by user $(id -u):$(id -g). Give that user the directory, or set PUID and PGID."
    done
    ! inside "$DATA" "$FILES" ||
        stop_here "the directory of /data is inside the one of /files: the keys would be sent as files. Put it elsewhere."
    [ -n "${ITSANAS_PASSPHRASE:-}" ] || stop_here "ITSANAS_PASSPHRASE is your account's passphrase."
    chmod 700 "$ITSANAS_HOME" "$STATE"
    set_up
    unset ITSANAS_EMAIL_CODE
    # Left to the daemon, it would be a container started again every minute.
    "$PROGRAM" check-passphrase >/dev/null 2>&1 ||
        stop_here "ITSANAS_PASSPHRASE does not open this machine's keys: it is the one it joined with."
    # 0.1.40 let the other machines change this one and nobody had chosen it:
    # ended once, unless the form says.
    if [ -e "$STATE/tended" ]; then
        [ -n "${ITSANAS_REMOTE_SETTINGS:-}" ] || "$PROGRAM" tend allow off ||
            stop_here "the settings from your other machines could not be turned off."
        rm -f "$STATE/tended"
    fi
    exec "$PROGRAM" daemon
}

healthy() {
    case "$("$PROGRAM" status --brief 2>/dev/null)" in
        # Another machine of the account is missing or a file has few copies:
        # said where there is a screen, and nothing to do on the NAS.
        healthy* | catching-up* | exposed* | unseen* | paused*) exit 0 ;;
    esac
    exit 1
}

umask "${UMASK:-022}"
[ -n "${ITSANAS_DROPPED:-}" ] || become_the_user "$@"
case "${1:-start}" in
    start) read_the_passphrase; start ;;
    healthy) healthy ;;
    *) read_the_passphrase; exec "$PROGRAM" "$@" ;;
esac
