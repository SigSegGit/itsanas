#!/usr/bin/env bash
# The fleet tests: the acceptance kit's phases across the real machines,
# driven from one place, each ending in PASS, FAIL or SKIP with the numbers.
#
#   FLEET_HOSTS="pi vm" bash scripts/fleet/run.sh
#
# Why this exists
# ---------------
#
# docs/FLEET-CI.md. In short: the hand test of 2026-10-22 took a day and an
# ordeal for the partner beside Nicolas, and most of it needed no hand. Each
# machine runs `scripts/fleet/agent.sh` behind a key that can run nothing
# else; this script asks each agent for one phase at a time, waits for the
# result to cross the network, and says what it saw.
#
# How a host is reached
# ---------------------
#
# By `ssh <host> <request>`, with whatever ~/.ssh/config says about <host>
# (the workflow writes it from a secret: jump host, port, pinned key). Or,
# when FLEET_AGENT_<host> names an agent configuration, by running the agent
# here with that configuration: that is how the runner takes part as a member
# of the account on a network that is not home (test O), and how
# scripts/check-fleet.sh tests this file without any fleet.
#
# Environment
# -----------
#
#   FLEET_HOSTS     the hosts, in order; the first that answers writes (required)
#   FLEET_SCAN      "host:account ..." -- homes of *other* accounts to scan for
#                   the canary (test C); none means C is SKIP
#   FLEET_WAIT      seconds a change has to reach another machine (default 900)
#   FLEET_POLL      seconds between looks (default 20)
#   FLEET_STALE     a snapshot older than this many intervals is a daemon not
#                   taking rounds (default 3)
#   FLEET_SSH       the ssh program (default ssh)
#   FLEET_TIMEOUT   seconds a host has to answer a request (default 20)
#   FLEET_SCAN_TIMEOUT  seconds a C scan may take (default 600)
#   FLEET_SETTLE    seconds after F before looking again that the file stayed
#                   gone: longer than a round (default 360)
#   FLEET_SKIPS     a file that carries, from one night to the next, each
#                   row SKIP since when (default .fleet-member/skips when that
#                   directory exists, else none: a SKIP is never counted)
#   FLEET_PLANNED   the skips that wait on a named action (default
#                   scripts/fleet/planned-skips)
#   FLEET_SKIP_NIGHTS  nights an unplanned SKIP may last before it is FAIL
#                   (default 7)
#   FLEET_TODAY     today, YYYY-MM-DD in UTC (for scripts/check-fleet.sh)

set -uo pipefail

HOSTS=${FLEET_HOSTS:?FLEET_HOSTS names the hosts, e.g. "pi vm"}
SCAN=${FLEET_SCAN:-}
WAIT=${FLEET_WAIT:-900}
POLL=${FLEET_POLL:-20}
STALE=${FLEET_STALE:-3}
SSH=${FLEET_SSH:-ssh}
TIMEOUT=${FLEET_TIMEOUT:-20}
SETTLE=${FLEET_SETTLE:-360}
SCAN_TIMEOUT=${FLEET_SCAN_TIMEOUT:-600}
# How long a machine may take to rebuild: a Pi compiles the whole client.
UPDATE_WAIT=${FLEET_UPDATE_WAIT:-5400}
# The release the machines must run, from the workflow; empty, row V only
# compares them with each other.
LATEST=${FLEET_LATEST:-}
LATEST=${LATEST#v}
AGENT="$(cd "$(dirname "$0")" && pwd)/agent.sh"
# The fleet workflow restores .fleet-member from last night and saves it even
# on a red run, so the count lives there with no change to fleet.yml.
SKIPS=${FLEET_SKIPS-}
[ -z "${FLEET_SKIPS+set}" ] && [ -d .fleet-member ] && SKIPS=.fleet-member/skips
PLANNED=${FLEET_PLANNED:-"$(cd "$(dirname "$0")" && pwd)/planned-skips"}
SKIP_NIGHTS=${FLEET_SKIP_NIGHTS:-7}
TODAY=${FLEET_TODAY:-$(date -u +%F)}

failures=0
tested=0
results=()
skipped=()

# A row's stable name: what comes before its first ": " ("C vm:nicolas",
# "V", "pi does not answer"), never its reason, which changes night to night.
label() { printf '%s' "${1%%: *}"; }
# The item of "Waiting on Nicolas" a planned skip waits on, or nothing.
planned() {
    [ -f "$PLANNED" ] || return 0
    awk -F'	' -v l="$1" '$0 !~ /^#/ && $1 == l { print $2; exit }' "$PLANNED"
}
# The night a row was first SKIP in the current run of SKIPs, or nothing.
skipped_since() {
    [ -n "$SKIPS" ] && [ -f "$SKIPS" ] || return 0
    awk -F'	' -v l="$1" '$1 == l { print $2; exit }' "$SKIPS"
}

say() { printf '%s\n' "$*"; }
# One row of the verdict table. FAIL counts; SKIP is said, with why, and
# never counts as a pass.
row() {
    local result=$1
    shift
    # A SKIP said the same way every night is green for ever unless it is
    # counted: C was SKIP from 2026-10-24 to 2026-10-29 over a setup defect
    # nobody had named (HANDOVER §8 0x). A SKIP that waits on an item of
    # "Waiting on Nicolas" is planned and stays SKIP, as CI's planned skips
    # stay green; any other turns FAIL on its SKIP_NIGHTS-th night.
    if [ "$result" = SKIP ]; then
        local name item since nights
        name=$(label "$*")
        item=$(planned "$name")
        if [ -n "$item" ]; then
            set -- "$* (planned: Waiting on Nicolas item $item)"
        elif [ -n "$SKIPS" ]; then
            since=$(skipped_since "$name")
            since=${since:-$TODAY}
            skipped+=("$name"$'	'"$since")
            nights=$(( ( $(date -u -d "$TODAY" +%s) - $(date -u -d "$since" +%s) ) / 86400 + 1 ))
            if [ "$nights" -ge "$SKIP_NIGHTS" ]; then
                result=FAIL
                set -- "$name: SKIP $nights nights in a row since $since: ${*#"$name: "}"
            fi
        fi
    fi
    results+=("$result  $*")
    say "$result  $*"
    case "$result" in
        FAIL) failures=$((failures + 1)); tested=$((tested + 1)) ;;
        PASS) tested=$((tested + 1)) ;;
    esac
}

# Ask a host's agent for one request; its output on stdout, its exit status.
ask() {
    local host=$1
    shift
    local var="FLEET_AGENT_$host" conf
    conf=${!var:-}
    if [ -n "$conf" ]; then
        SSH_ORIGINAL_COMMAND="$*" ITSANAS_FLEET_CONF="$conf" timeout "$TIMEOUT" sh "$AGENT"
    else
        # BatchMode: a host asking for a password or a new host key is a
        # host that does not answer, not a run that hangs.
        timeout "$TIMEOUT" "$SSH" -o BatchMode=yes -o ConnectTimeout="$TIMEOUT" "$host" "$*" </dev/null
    fi
}

# Ask until a request's output starts with PASS, or the deadline passes.
# Prints the last answer and how long it took.
until_pass() {
    local host=$1
    shift
    local started out
    started=$(date +%s)
    while :; do
        out=$(ask "$host" "$@" 2>&1)
        case "$out" in
            PASS*) printf '%s (after %ss)' "$(printf '%s' "$out" | head -1 | cut -c7- | cut -d'[' -f1)" "$(( $(date +%s) - started ))"; return 0 ;;
        esac
        if [ $(( $(date +%s) - started + POLL )) -gt "$WAIT" ]; then
            printf '%s (gave up after %ss)' "$(printf '%s' "$out" | head -1 | cut -d'[' -f1)" "$(( $(date +%s) - started ))"
            return 1
        fi
        sleep "$POLL"
    done
}

# ------------------------------------------------------------------ who answers

up=()
for host in $HOSTS; do
    if answer=$(ask "$host" hello 2>&1) && [ "${answer%% *}" = hello ]; then
        up+=("$host")
        say "up    $host: $answer"
    else
        row SKIP "$host does not answer: $(printf '%s' "$answer" | head -1)"
    fi
done

# ------------------------------------- U: the latest release, before testing it
# A machine checks for a new version now and then; a test of a release must not
# wait for that (Nicolas, 2026-11-03). Asked of all at once, because a machine
# already there answers at once and the slow one is the Pi either way.
updating=()
for host in "${up[@]}"; do
    [ "$host" != runner ] || continue
    out=$(ask "$host" update 2>&1)
    case "$out" in
        UPTODATE*) row PASS "U $host: already on ${out#UPTODATE }" ;;
        UPDATING*) updating+=("$host") ;;
        REFUSED*"unknown request"* | REFUSED*"cannot update"*)
            # Not a SKIP row, which turns red after seven nights: the laptop's
            # agent has no such request. Row V says it if that leaves it behind.
            say "note  U $host: its agent cannot update (run scripts/fleet/setup.sh there again)"
            ;;
        *) row FAIL "U $host: $(printf '%s' "$out" | head -1)" ;;
    esac
done
started=$(date +%s)
while [ ${#updating[@]} -gt 0 ]; do
    still=()
    for host in "${updating[@]}"; do
        out=$(ask "$host" update status 2>&1)
        case "$out" in
            UPDATED*) row PASS "U $host: updated to $(printf '%s' "$out" | cut -d' ' -f2) in $(($(date +%s) - started))s" ;;
            UPDATEFAILED*) row FAIL "U $host: stays on its old build, $(printf '%s' "$out" | cut -d' ' -f2,4-)" ;;
            *) still+=("$host") ;;
        esac
    done
    updating=("${still[@]+"${still[@]}"}")
    [ ${#updating[@]} -gt 0 ] || break
    if [ $(($(date +%s) - started)) -ge "$UPDATE_WAIT" ]; then
        row FAIL "U ${updating[*]}: still updating after ${UPDATE_WAIT}s"
        break
    fi
    sleep "$POLL"
done

# ----------------------------- P: the test accounts place by measurement
# HANDOVER §8 7(a), Nicolas 2026-11-18: `measured` runs on the fleet's test
# accounts for a week before it is ever the default. Each run sets it (the
# first one restarts the daemon on it); row S below prints the figures.
for host in "${up[@]}"; do
    [ "$host" != runner ] || continue
    out=$(ask "$host" placement measured 2>&1)
    case "$out" in
        PLACEMENT*) row PASS "P $host: ${out#PLACEMENT }" ;;
        # A FAIL, not a note: said as a note every night from 2026-11-18 to
        # 2026-12-01, it hid that `measured` never ran. Row U installs the
        # release's agent, so after it an agent that does not know the
        # request is one nothing updates.
        REFUSED*"unknown request"*)
            row FAIL "P $host: its agent cannot set the placement (run scripts/fleet/setup.sh there again)"
            ;;
        *) row FAIL "P $host: $(printf '%s' "$out" | head -1)" ;;
    esac
done

# ------------------------------ Q: a store made before packs converts (M10)
# `convert-packs` had never run on a real node. The laptop's agent runs it on
# its test node, through the daemon, once; afterwards it says so. The
# containers' agent has no such request yet: a note, not a row.
for host in "${up[@]}"; do
    [ "$host" != runner ] || continue
    out=$(ask "$host" convert packs 2>&1)
    case "$out" in
        PACKS*) row PASS "Q $host: ${out#PACKS }" ;;
        REFUSED*"unknown request"*)
            say "note  Q $host: its agent does not convert to pack files (a container's, or older than this row)"
            ;;
        *) row FAIL "Q $host: $(printf '%s' "$out" | head -1)" ;;
    esac
done

if [ ${#up[@]} -lt 2 ]; then
    row FAIL "fewer than two machines answered (${up[*]:-none}): nothing crossed a network, so nothing was tested"
else
    writer=${up[0]}
    others=("${up[@]:1}")

    # ---------------------------------------------------- S: daemons take rounds
    # A snapshot is written after every round; one older than a few intervals
    # is a daemon that stopped, hung, or is not running at all -- which is
    # what the laptop's three daemons on 0.1.8 looked like (hand test).
    versions=""
    declare -A copies_of=() files_of=() version_of=() every_of=() now_of=()
    for host in "${up[@]}"; do
        out=$(ask "$host" status test 2>&1)
        read -r _ taken every _ now <<<"$(printf '%s' "$out" | head -1)"
        copies_of[$host]=$(printf '%s\n' "$out" | sed -n 's/^copies //p' | head -1)
        files_of[$host]=$(printf '%s\n' "$out" | sed -n 's/^  files  *//p' | head -1)
        version_of[$host]=$(printf '%s\n' "$out" | sed -n 's/^version //p' | head -1)
        every_of[$host]=$every
        now_of[$host]=$now
        # What `measured` reads, for the week before it is the default.
        while IFS= read -r figure; do
            [ -n "$figure" ] && say "note  P $host: $figure"
        done <<<"$(printf '%s\n' "$out" | sed -n 's/^figure //p')"
        # The runner (member.sh) runs this checkout, not a release: only the
        # machines' own daemons are compared below.
        if [ "$host" != runner ]; then
            version=$(printf '%s\n' "$out" | sed -n 's/^version //p' | head -1)
            versions="$versions $host=${version:-unknown}"
        fi
        if [[ "$taken" =~ ^[0-9]+$ && "$every" =~ ^[0-9]+$ && "$now" =~ ^[0-9]+$ ]]; then
            age=$((now - taken))
            if [ "$age" -le $((STALE * every + 60)) ]; then
                row PASS "S $host: the test node's last round was ${age}s ago (every ${every}s)"
            else
                row FAIL "S $host: the test node's last round was ${age}s ago, more than $STALE intervals of ${every}s: its daemon is not taking rounds"
            fi
        else
            row FAIL "S $host: no snapshot: $(printf '%s' "$out" | head -1)"
        fi
    done

    # ------------------------------------------- V: every machine runs one build
    # An update that restarted nothing leaves daemons on the old program
    # while the new one is on disk (the laptop, 2026-10-22). The snapshot
    # says which build the running daemon is.
    known=$(printf '%s\n' $versions | sed -n 's/^[^=]*=//p' | grep -v '^unknown$' | sort -u)
    if [ -z "$versions" ]; then
        :
    elif [ -z "$known" ]; then
        row SKIP "V: no machine's snapshot names its version (daemons from 0.1.12 or before)"
    elif [ "$(printf '%s\n' "$known" | wc -l)" -gt 1 ]; then
        row FAIL "V: the machines run different builds:$versions"
    elif [ -n "$LATEST" ] && [ "$known" != "$LATEST" ]; then
        # Agreeing is not enough: the whole fleet on an old build tests nothing
        # new and stays green, as on 2026-11-03.
        row FAIL "V: the latest release is $LATEST, and the machines run:$versions"
    else
        row PASS "V: every machine that says runs $known:$versions"
    fi

    # -------------------------------- L: each machine says whether it is safe
    # What the test node counts is what its icon draws (MVP.md L: told,
    # unasked, that the files are not safe yet). The row tests the telling:
    # short is said in the row, and is a PASS; a daemon that stores files
    # and counts nothing is a FAIL, because its icon cannot say it.
    for host in "${up[@]}"; do
        copies=${copies_of[$host]:-}
        files=${files_of[$host]:-}
        files=${files//[^0-9]/}
        files=${files:-0}
        version=${version_of[$host]:-unknown}
        if [ -z "$copies" ]; then
            row SKIP "L $host: its agent does not report copies yet (run scripts/fleet/setup.sh there again)"
        elif [[ "$copies" =~ ^([0-9]+)\ of\ ([0-9]+)(\ since\ ([0-9]+))?$ ]]; then
            have=${BASH_REMATCH[1]} want=${BASH_REMATCH[2]} since=${BASH_REMATCH[4]}
            if [ "$have" -ge "$want" ]; then
                row PASS "L $host: the test node counts $have of $want copies elsewhere: safe"
            # `Copies::exposed` (safety.rs), to the second: >=, not >.
            # What the icon shows also depends on a pause, which this row
            # does not know: it says what the copies rule says.
            elif [ -z "$since" ] || [ $(( ${now_of[$host]:-0} - since )) -ge $(( 2 * ${every_of[$host]:-300} )) ]; then
                row PASS "L $host: the test node counts $have of $want copies elsewhere: NOT safe, past the grace, so it reads exposed"
            else
                row PASS "L $host: the test node counts $have of $want copies elsewhere: NOT safe, within the grace of two rounds, so it does not read exposed yet"
            fi
        elif [ "$version" = unknown ]; then
            row SKIP "L $host: its daemon is from 0.1.12 or before, which counts no copies"
        elif [[ "$files" =~ ^[1-9] ]]; then
            row FAIL "L $host: its daemon ($version) stores $files file(s) and counts no copies: its icon cannot say they are not safe"
        else
            row SKIP "L $host: the test node stores nothing yet, so there are no copies to count"
        fi
    done

    # ------------------------------------------------- B: a file appears elsewhere
    out=$(ask "$writer" B write 2>&1)
    read -r verdict _ _ name _ sha _ <<<"$(printf '%s' "$out" | head -1)"
    if [ "$verdict" != PASS ] || [ -z "${sha:-}" ]; then
        row FAIL "B $writer could not write: $(printf '%s' "$out" | head -1)"
    else
        b_ok=1
        for host in "${others[@]}"; do
            if said=$(until_pass "$host" B check "$name" "$sha"); then
                row PASS "B $writer -> $host: $said"
            else
                row FAIL "B $writer -> $host: $said"
                b_ok=0
            fi
        done

        # ------------------------------------------- F: deleting means deleting
        if [ "$b_ok" = 1 ]; then
            out=$(ask "$writer" F delete "$name" 2>&1)
            if [ "${out%% *}" != PASS ]; then
                row FAIL "F $writer could not delete $name: $(printf '%s' "$out" | head -1)"
            else
                for host in "${others[@]}"; do
                    if said=$(until_pass "$host" F check "$name"); then
                        row PASS "F $writer -> $host: $said"
                    else
                        row FAIL "F $writer -> $host: $said"
                    fi
                done
                # Gone once is half of F: a peer that had not heard of the
                # delete can push the file back at its next round. Looked at
                # again after a settle long enough for every daemon's round.
                sleep "$SETTLE"
                for host in "${others[@]}"; do
                    out=$(ask "$host" F check "$name" 2>&1)
                    case "$out" in
                        PASS*) row PASS "F $host: still absent ${SETTLE}s later" ;;
                        *) row FAIL "F $host: came back within ${SETTLE}s: $(printf '%s' "$out" | head -1)" ;;
                    esac
                done
            fi
        else
            row SKIP "F: B did not arrive everywhere, so there is nothing to delete everywhere"
        fi
    fi

    # ---------------------------------------------- O: from home to the away member
    # B and F only go out from the runner, so until 2026-12-01 nothing written at
    # home was ever read away from it (MVP.md, test O; issue #90).
    if [ "$writer" = runner ]; then
        home=${others[0]}
        out=$(ask "$home" B write 2>&1)
        read -r verdict _ _ name _ sha _ <<<"$(printf '%s' "$out" | head -1)"
        if [ "$verdict" != PASS ] || [ -z "${sha:-}" ]; then
            row FAIL "O $home could not write: $(printf '%s' "$out" | head -1)"
        else
            if said=$(until_pass runner B check "$name" "$sha"); then
                row PASS "O $home -> runner: $said"
            else
                row FAIL "O $home -> runner: $said"
            fi
            ask "$home" F delete "$name" >/dev/null 2>&1 || true
        fi
    fi

    # ------------------------------------------- C: the host cannot read it
    if [ -z "$SCAN" ]; then
        row SKIP "C: FLEET_SCAN names no other account's home to scan"
    else
        out=$(ask "$writer" C plant 2>&1)
        read -r verdict _ _ file _ canary _ <<<"$(printf '%s' "$out" | head -1)"
        if [ "$verdict" != PASS ] || [ -z "${canary:-}" ]; then
            row FAIL "C $writer could not plant a canary: $(printf '%s' "$out" | head -1)"
        else
            # The canary's chunks have left the writer once the file is whole
            # on another machine of the account: wait for that first, or the
            # scan below looks at a host that has not been sent anything yet.
            # Its digest is known here: c_plant writes exactly this text.
            canary_sha=$(printf 'A private note.\n%s\n' "$canary" | sha256sum | cut -d' ' -f1)
            if said=$(until_pass "${others[0]}" B check "$file" "$canary_sha"); then
                say "      the canary reached ${others[0]}: $said"
            else
                row FAIL "C: the canary never reached ${others[0]}, so no host can be said to hold it: $said"
            fi
            for target in $SCAN; do
                host=${target%%:*}
                account=${target#*:}
                if [[ " ${up[*]} " != *" $host "* ]]; then
                    row SKIP "C $host:$account: $host does not answer"
                    continue
                fi
                out=$(TIMEOUT=$SCAN_TIMEOUT ask "$host" C scan "$canary" "$account" 2>&1)
                case "$out" in
                    PASS*) row PASS "C $host:$account: $(printf '%s' "$out" | head -1 | cut -c7- | cut -d'[' -f1)" ;;
                    NOTHOSTED*) row SKIP "C $host:$account: ${out#NOTHOSTED }" ;;
                    *) row FAIL "C $host:$account: $(printf '%s' "$out" | tail -1)" ;;
                esac
            done
            ask "$writer" F delete "$file" >/dev/null 2>&1 || true
        fi
    fi

    # ------------------------- T: the trash holds a delete, then lets it go
    # F turns the trash off to test a delete reaching everyone at once. With
    # it on (the default for every member), a delete waits in the account's
    # trash and `itsanas trash delete` sends it later: that purge had never
    # run across real machines (HANDOVER §8 10h). Only an agent that drives a
    # native program offers it; a container's says so in a note, and a run
    # where none does is a SKIP. The runner is asked last: it is there every
    # night, a person's laptop is not.
    t_writer=""
    t_asked=()
    for host in "${up[@]}"; do [ "$host" = runner ] || t_asked+=("$host"); done
    [[ " ${up[*]} " != *" runner "* ]] || t_asked+=(runner)
    for host in "${t_asked[@]}"; do
        out=$(ask "$host" T ready 2>&1)
        case "$out" in
            TREADY*) t_writer=$host; break ;;
            REFUSED*) say "note  T $host: ${out#REFUSED }" ;;
            *) row FAIL "T $host: $(printf '%s' "$out" | head -1)" ;;
        esac
    done
    if [ -z "$t_writer" ]; then
        # A SKIP, not a note: counted, it turns FAIL on its seventh night, so
        # the laptop's agent losing T cannot leave the purge untested for good.
        row SKIP "T: no agent here drives a trash, so the purge across machines was not run"
    else
        t_others=()
        for host in "${up[@]}"; do [ "$host" = "$t_writer" ] || t_others+=("$host"); done
        out=$(ask "$t_writer" B write 2>&1)
        read -r verdict _ _ t_name _ t_sha _ <<<"$(printf '%s' "$out" | head -1)"
        t_ok=0
        if [ "$verdict" != PASS ] || [ -z "${t_sha:-}" ]; then
            row FAIL "T $t_writer could not write: $(printf '%s' "$out" | head -1)"
        else
            t_ok=1
            for host in "${t_others[@]}"; do
                said=$(until_pass "$host" B check "$t_name" "$t_sha") ||
                    { row FAIL "T: $t_name never reached $host, so its purge proves nothing there: $said"; t_ok=0; }
            done
        fi
        if [ "$t_ok" = 1 ]; then
            out=$(ask "$t_writer" T trash "$t_name" 2>&1)
            if [ "${out%% *}" != PASS ]; then
                row FAIL "T $t_writer could not delete $t_name: $(printf '%s' "$out" | head -1)"
            elif ! said=$(until_pass "$t_writer" T held "$t_name"); then
                row FAIL "T $t_writer: the delete was not held in the trash: $said"
            else
                row PASS "T $t_writer: the delete waits in the trash: $said"
                out=$(ask "$t_writer" T purge "$t_name" 2>&1)
                case "$out" in
                    PURGED*)
                        if said=$(until_pass "$t_writer" T gone "$t_name"); then
                            row PASS "T $t_writer: deleted for good, out of the trash: $said"
                        else
                            row FAIL "T $t_writer: deleted for good, yet still in the trash: $said"
                        fi
                        for host in "${t_others[@]}"; do
                            if said=$(until_pass "$host" F check "$t_name"); then
                                row PASS "T $t_writer -> $host: the purge reached it: $said"
                            else
                                row FAIL "T $t_writer -> $host: the purge never reached it: $said"
                            fi
                        done
                        # As F: gone once is half of it, a peer that had not
                        # heard can push the file back at its next round.
                        sleep "$SETTLE"
                        for host in "${t_others[@]}"; do
                            out=$(ask "$host" F check "$t_name" 2>&1)
                            case "$out" in
                                PASS*) row PASS "T $host: still absent ${SETTLE}s after the purge" ;;
                                *) row FAIL "T $host: came back within ${SETTLE}s of the purge: $(printf '%s' "$out" | head -1)" ;;
                            esac
                        done
                        ;;
                    *) row FAIL "T $t_writer could not delete $t_name for good: $(printf '%s' "$out" | head -1)" ;;
                esac
            fi
        fi
    fi
fi

# ------------------------------------------------------------------ verdict

# Only tonight's unplanned SKIPs carry over: a PASS, a FAIL, or a row that
# was not reached clears its count.
if [ -n "$SKIPS" ]; then
    printf '%s
' "${skipped[@]}" | grep -v '^$' >"$SKIPS.new" || true
    mv "$SKIPS.new" "$SKIPS"
fi

say
say "fleet: $tested checked, $failures failed, ${#up[@]} of $(wc -w <<<"$HOSTS" | tr -d ' ') machines answered"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    {
        echo "### Fleet tests"
        echo
        echo '```'
        printf '%s\n' "${results[@]}"
        echo '```'
    } >>"$GITHUB_STEP_SUMMARY"
fi
[ "$failures" -eq 0 ]
