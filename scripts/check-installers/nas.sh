# Sourced by scripts/check-installers.sh, in its shell and in its order:
# the start of the NAS image (install/nas/itsanas.sh), with a stub for the
# program, and what its compose file and its Unraid template say.
#
# The owner of a NAS sees a container that runs or does not, and its log.
# Each case below is one they meet, and a start that waits is stopped here
# once it has said why.

nasbed=$(mktemp -d)
nas=install/nas/itsanas.sh

for script in install/nas/*.sh; do
    sh -n "$script" || bad "$script does not parse"
    grep -vE '^[[:space:]]*#' "$script" | grep -qE "$BASHISM" && bad "$script uses bash-only syntax"
done

# The program: writes what it was asked, and sets a node up when OPENS is set.
cat > "$nasbed/program" <<'STUB'
#!/bin/sh
echo "$*" >> "$NASBED/asked"
case "$1" in
    setup)
        if [ -n "${OPENS:-}" ]; then
            mkdir -p "$ITSANAS_HOME"
            : > "$ITSANAS_HOME/keystore.bin"
            : > "$ITSANAS_HOME/registered"
            echo "the space asked for is more than this disk has"
            # At the very end, as behind a closed router, unless said.
            echo "error: setup stopped at step 9 (${STOPS:-Does it work?}). Fix what it says above"
            exit 1
        fi
        echo "${REFUSED:-nothing opens with this username and passphrase: either is wrong}"
        exit 1 ;;
    check-passphrase) [ "$ITSANAS_PASSPHRASE" = a-long-one ] ;;
    daemon) echo "the daemon runs; code=${ITSANAS_EMAIL_CODE-unset}" ;;
    status) echo "${BRIEF:-healthy 60}" ;;
esac
STUB
chmod 755 "$nasbed/program"

nas_fresh() {
    rm -rf "$nasbed/data" "$nasbed/files" "$nasbed/asked"
    mkdir -p "$nasbed/data" "$nasbed/files"
    printf '1 1 0:1 /nas/keys %s rw - ext4 a rw\n2 1 0:1 /nas/share %s rw - ext4 a rw\n' \
        "$nasbed/data" "$nasbed/files" > "$nasbed/mounts"
    : > "$nasbed/asked"
}

# The start, as the user it would have become, with the settings given.
# It runs at most three seconds: one that waits for a person is stopped.
run_nas() {
    env -u ITSANAS_PASSPHRASE -u ITSANAS_USERNAME \
        NASBED="$nasbed" ITSANAS_DROPPED=1 ITSANAS_PROGRAM="$nasbed/program" \
        ITSANAS_DATA_DIR="$nasbed/data" ITSANAS_FILES_DIR="$nasbed/files" \
        ITSANAS_MOUNTS="$nasbed/mounts" "$@" > "$nasbed/said" 2>&1 &
    naspid=$!
    for _ in $(seq 30); do
        kill -0 "$naspid" 2>/dev/null || break
        grep -q 'start it again\|tried again in' "$nasbed/said" && break
        sleep 0.1
    done
    kill "$naspid" 2>/dev/null
    wait "$naspid" 2>/dev/null
}
nas_says() {
    if grep -qF -- "$2" "$nasbed/said"; then say "NAS image: $1"
    else bad "NAS image: $1: it said: $(head -5 "$nasbed/said" | tr '\n' '|')"; fi
}
nas_never_ran() {
    grep -q "$2" "$nasbed/asked" && bad "NAS image: $1"
}

ready="ITSANAS_USERNAME=camille ITSANAS_PASSPHRASE=a-long-one"

nas_fresh
# shellcheck disable=SC2086
run_nas $ready OPENS=1 ITSANAS_OFFER=500G ITSANAS_EMAIL_CODE=01234567 sh "$nas"
nas_says "a first start joins the account and runs, though the last check failed" "the daemon runs; code=unset"
for line in "account = 'join'" "username = 'camille'" "pledge = '500G'" "service = false"; do
    grep -qxF "$line" "$nasbed/data/start/answers.toml" || bad "NAS image: the answers lack: $line"
done
grep -rq 'a-long-one' "$nasbed/data" && bad "NAS image: the passphrase was written beside the keys"
: > "$nasbed/asked"
# shellcheck disable=SC2086
run_nas $ready ITSANAS_OFFER=500G sh "$nas"
nas_never_ran "a restart with the same settings set the machine up again, over what was changed since" '^setup'
nas_says "a restart only runs" "the daemon runs"
run_nas ITSANAS_USERNAME=camille ITSANAS_PASSPHRASE=changed ITSANAS_OFFER=500G sh "$nas"
nas_says "a passphrase changed in the form alone is said, not retried for ever" "does not open this machine's keys"
# shellcheck disable=SC2086
run_nas $ready OPENS=1 ITSANAS_OFFER=1T sh "$nas"
grep -q '^setup' "$nasbed/asked" || bad "NAS image: a changed offer was ignored"

# Changed by other machines only where the person said so, in the form.
grep -q '^remote_settings' "$nasbed/data/start/answers.toml" && bad "NAS image: nothing was chosen, and the answers choose"
nas_never_ran "it lets the other machines change it, and nobody chose" '^tend'
: > "$nasbed/data/start/tended"
# shellcheck disable=SC2086
run_nas $ready OPENS=1 ITSANAS_OFFER=1T sh "$nas"
grep -qx 'tend allow off' "$nasbed/asked" || bad "NAS image: what 0.1.40 turned on by itself stays on"
: > "$nasbed/asked"
# shellcheck disable=SC2086
run_nas $ready OPENS=1 ITSANAS_OFFER=1T sh "$nas"
nas_never_ran "what the person chose since is undone at every start" '^tend'
for choice in "on true" "off false"; do
    # shellcheck disable=SC2086
    run_nas $ready OPENS=1 ITSANAS_REMOTE_SETTINGS="${choice% *}" sh "$nas"
    grep -qxF "remote_settings = ${choice#* }" "$nasbed/data/start/answers.toml" ||
        bad "NAS image: ITSANAS_REMOTE_SETTINGS=${choice% *} is not what setup is told"
done
# shellcheck disable=SC2086
run_nas $ready OPENS=1 ITSANAS_REMOTE_SETTINGS=yes sh "$nas"
nas_says "a choice that is neither on nor off is said, not guessed" "is on or off, not: yes"
grep -q 'ITSANAS_REMOTE_SETTINGS: "off"' install/nas/compose.yml ||
    bad "compose.yml lets the other machines change the NAS before anybody chose"

# Red team, 2027-01-01: an offer bigger than the disk left no folder and no
# offer, was noted as done, and the NAS ran for nothing.
nas_fresh
# shellcheck disable=SC2086
run_nas $ready OPENS=1 STOPS="Space offered to others" ITSANAS_OFFER=500G sh "$nas"
nas_says "an offer the disk refuses is said" "ITSANAS_OFFER was refused"
[ -e "$nasbed/data/start/answers.done" ] && bad "NAS image: a setup that stopped half way was noted as done"
nas_never_ran "it runs with a setup that stopped half way" '^daemon'
nas_fresh
# shellcheck disable=SC2086
run_nas $ready OPENS=1 STOPS="Your folder" sh "$nas"
nas_says "any other step that fails is tried again" "tried again in 60 seconds"
for title in "Space offered to others" "Connectivity" "Does it work?"; do
    grep -qF "=> \"$title\"" crates/itsanas-cli/src/setup/mod.rs || bad "$nas waits for a step setup no longer names: $title"
    grep -qF "$title" "$nas" || bad "$nas no longer knows the step: $title"
done

nas_fresh
# shellcheck disable=SC2086
run_nas $ready sh "$nas"
nas_says "an account that does not open says what to do" "ITSANAS_EMAIL_CODE"
grep -q '^email code camille$' "$nasbed/asked" || bad "NAS image: no code was mailed"
: > "$nasbed/asked"
# shellcheck disable=SC2086
run_nas $ready sh "$nas"
nas_never_ran "a container started again mailed a second code at once" '^email'
nas_never_ran "the daemon ran with no account" '^daemon'
# A code works once: tried with a wrong passphrase, it is spent.
# shellcheck disable=SC2086
run_nas $ready ITSANAS_EMAIL_CODE=01234567 sh "$nas"
nas_says "a code that was tried is said to be spent" "a code works once"
grep -q '^email' "$nasbed/asked" || bad "NAS image: a spent code was not replaced"
: > "$nasbed/asked"
# shellcheck disable=SC2086
run_nas $ready ITSANAS_EMAIL_CODE=01234567 sh "$nas"
nas_never_ran "the same spent code mailed another at every start" '^email'

nas_fresh
# shellcheck disable=SC2086
run_nas $ready REFUSED="coordinator: unreachable" sh "$nas"
nas_says "a network that is down is tried again" "tried again in 60 seconds"
nas_never_ran "a network that is down was taken for a wrong passphrase" '^email'

for gone in data files; do
    nas_fresh
    grep -v "/$gone " "$nasbed/mounts" > "$nasbed/fewer"
    mv "$nasbed/fewer" "$nasbed/mounts"
    # shellcheck disable=SC2086
    run_nas $ready OPENS=1 sh "$nas"
    nas_says "a $gone directory inside the container is refused" "lost with the container"
    nas_never_ran "keys were made in a container that forgets them" '^setup'
done

# The share given for the files holds the directory of the keys.
nas_fresh
printf '1 1 0:9 /share/appdata/itsanas %s rw - ext4 a rw\n2 1 0:9 /share %s rw - ext4 a rw\n' \
    "$nasbed/data" "$nasbed/files" > "$nasbed/mounts"
# shellcheck disable=SC2086
run_nas $ready OPENS=1 sh "$nas"
nas_says "keys inside the folder that is sent are refused" "the keys would be sent as files"
printf '1 1 0:9 /share-of-keys %s rw - ext4 a rw\n2 1 0:9 /share %s rw - ext4 a rw\n' \
    "$nasbed/data" "$nasbed/files" > "$nasbed/mounts"
# shellcheck disable=SC2086
run_nas $ready OPENS=1 sh "$nas"
nas_says "a neighbour with a longer name is not inside" "the daemon runs"

nas_fresh
run_nas ITSANAS_USERNAME=camille sh "$nas"
nas_says "no passphrase is said" "ITSANAS_PASSPHRASE is your account's"
nas_fresh
run_nas ITSANAS_USERNAME="a'b" ITSANAS_PASSPHRASE=x sh "$nas"
nas_says "a quote in a setting is refused" "holds a quote"

nas_fresh
printf 'from-a-file\n' > "$nasbed/secret"
run_nas ITSANAS_PASSPHRASE_FILE="$nasbed/secret" sh "$nas" whoami
grep -qx whoami "$nasbed/asked" || bad "NAS image: a command typed in the terminal did not reach the program"

for brief in "healthy 60" "exposed 60 1 2" stopped departed "isolated 60 9999" "stale 9999" "twin 60" "held 60 5"; do
    nas_fresh
    BRIEF=$brief NASBED="$nasbed" ITSANAS_DROPPED=1 ITSANAS_PROGRAM="$nasbed/program" \
        ITSANAS_DATA_DIR="$nasbed/data" sh "$nas" healthy
    got=$?
    case "$brief" in healthy* | exposed*) want=0 ;; *) want=1 ;; esac
    [ "$got" = "$want" ] || bad "NAS image: the health check says $got of '$brief'"
done

# Every setting the guide, the compose file and the template give is one the
# start reads, and the two files give the same ones.
settings() { grep -oE '\b(ITSANAS_[A-Z_]+|PUID|PGID|UMASK)\b' "$1" | sort -u; }
for file in install/nas/compose.yml install/nas/unraid.xml install/nas/README.md; do
    for name in $(settings "$file"); do
        grep -q "$name" "$nas" || bad "$file gives $name, which $nas does not read"
    done
done
for name in $(settings install/nas/compose.yml); do
    grep -q "Target=\"$name\"" install/nas/unraid.xml || bad "install/nas/unraid.xml lacks $name"
done
grep -q 'cpus:\|pids_limit:' install/nas/compose.yml &&
    bad "install/nas/compose.yml sets a limit a Synology's kernel refuses, and the container does not start"
rm -rf "$nasbed"
