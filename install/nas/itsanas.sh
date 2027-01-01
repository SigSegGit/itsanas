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
export HOME="$DATA"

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

become_the_user() {
    [ "$(id -u)" = 0 ] || return 0
    uid="${PUID:-1000}"
    gid="${PGID:-1000}"
    number "$uid" && number "$gid" || stop_here "PUID and PGID are numbers: on the NAS, \`id NAME\` shows them."
    [ "$uid" != 0 ] || stop_here "PUID is 0, the administrator: choose the user your files belong to."
    if [ "${1:-}" = start ]; then
        mkdir -p "$ITSANAS_HOME" "$FILES"
        # Docker makes a missing directory as root. One that holds something
        # else is left alone: its owner is the person's to decide.
        chown "$uid:$gid" "$DATA" "$FILES" 2>/dev/null
        [ "$(stat -c %u "$ITSANAS_HOME")" = "$uid" ] || chown -R "$uid:$gid" "$ITSANAS_HOME"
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
    printf "folder = '%s'\nservice = false\ntray = false\nverify_seconds = 5\n" "$FILES"
}

there() { [ -f "$ITSANAS_HOME/keystore.bin" ]; }

# An account with an address needs the code mailed there. Asked for once per
# ten minutes at most, whatever restarts the container.
mail_a_code() {
    asked="$DATA/code-asked"
    [ -z "$(find "$asked" -mmin -10 2>/dev/null)" ] || return 0
    : > "$asked"
    set -- email code "$ITSANAS_USERNAME"
    [ -z "${ITSANAS_COORDINATOR:-}" ] || set -- "$@" --coordinator "$ITSANAS_COORDINATOR"
    [ -z "${ITSANAS_COORDINATOR_DEVICE:-}" ] || set -- "$@" --device "$ITSANAS_COORDINATOR_DEVICE"
    "$PROGRAM" "$@"
}

set_up() {
    wanted="$DATA/answers.toml"
    done_with="$DATA/answers.done"
    if [ -z "${ITSANAS_USERNAME:-}" ]; then
        there && return 0
        stop_here "ITSANAS_USERNAME is the name of your account. Make the account on a phone or a computer first."
    fi
    plain ITSANAS_USERNAME "$ITSANAS_USERNAME"
    plain ITSANAS_OFFER "${ITSANAS_OFFER:-}"
    plain ITSANAS_COORDINATOR "${ITSANAS_COORDINATOR:-}"
    plain ITSANAS_COORDINATOR_DEVICE "${ITSANAS_COORDINATOR_DEVICE:-}"
    answers > "$wanted"
    # What the person changed since from their phone or computer stays: only
    # changed container settings are applied again.
    there && cmp -s "$wanted" "$done_with" && return 0
    pause=60
    while :; do
        said="$DATA/setup.said"
        "$PROGRAM" setup --answers "$wanted" 2>&1 | tee "$said"
        # Judged by what is there, not by the last check: a NAS whose router
        # lets nobody in is set up all the same.
        if there && grep -q 'already holds the account' "$said"; then
            stop_here "this data directory is another account's. ITSANAS_USERNAME changed?"
        fi
        if there && [ -f "$ITSANAS_HOME/registered" ]; then
            cp "$wanted" "$done_with"
            return 0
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
    for at in "$DATA" "$FILES"; do
        [ -w "$at" ] || stop_here "$at cannot be written by user $(id -u):$(id -g). Give that user the directory, or set PUID and PGID."
    done
    [ -n "${ITSANAS_PASSPHRASE:-}" ] || stop_here "ITSANAS_PASSPHRASE is your account's passphrase."
    mkdir -p "$ITSANAS_HOME"
    chmod 700 "$ITSANAS_HOME"
    set_up
    unset ITSANAS_EMAIL_CODE
    # Left to the daemon, it would be a container started again every minute.
    "$PROGRAM" check-passphrase >/dev/null 2>&1 ||
        stop_here "ITSANAS_PASSPHRASE does not open this machine's keys: it is the one it joined with."
    exec "$PROGRAM" daemon
}

healthy() {
    case "$("$PROGRAM" status --brief 2>/dev/null)" in
        '' | stopped* | unknown* | departed* | unwritable*) exit 1 ;;
    esac
    exit 0
}

umask "${UMASK:-022}"
[ -n "${ITSANAS_DROPPED:-}" ] || become_the_user "$@"
case "${1:-start}" in
    start) read_the_passphrase; start ;;
    healthy) healthy ;;
    *) read_the_passphrase; exec "$PROGRAM" "$@" ;;
esac
