# Sourced by scripts/check-installers.sh, in its shell and in its order:
# the coordinator's nightly update, by systemd and by docker, tries again after a build that failed.

# red_team: the checkout moved to the new commit, the build failed once (no
# network, no memory), and every later night found the checkout where it was
# and stopped there: the old program stayed until somebody pushed again, the
# timer green. Run here with stand-ins for cargo, docker, systemctl and
# runuser, against a checkout of a throwaway repository: a night that fails, a
# night that builds, a night with nothing to do. Sabotage: compare the commit
# with the one of before the fetch.

if command -v git >/dev/null 2>&1; then
    night=$(mktemp -d)
    mkdir -p "$night/fake" "$night/owner/.cargo"
    : > "$night/owner/.cargo/env"
    night_git() { git -C "$1" -c user.name=x -c user.email=x@example.invalid -c commit.gpgsign=false "${@:2}" >/dev/null 2>&1; }
    git init -q "$night/origin" && night_git "$night/origin" checkout -b main
    mkdir -p "$night/origin/install/docker"
    cp install/docker/update.sh "$night/origin/install/docker/"
    printf 'target/\n' > "$night/origin/.gitignore"
    night_git "$night/origin" add -A
    night_git "$night/origin" commit -m one
    git clone -q "$night/origin" "$night/checkout" 2>/dev/null
    printf '#!/bin/sh\nshift 3\nexec "$@"\n' > "$night/fake/runuser"
    printf '#!/bin/sh\necho "$*" >> "%s/restarts"\n' "$night" > "$night/fake/systemctl"
    # Builds the program of the commit that is checked out, unless told to fail.
    cat > "$night/fake/cargo" <<'FAKE'
#!/bin/sh
echo x >> "$NIGHT/builds"
[ ! -e "$NIGHT/offline" ] || exit 1
mkdir -p target/release
printf '#!/bin/sh\n# %s\n' "$(git rev-parse HEAD)" > target/release/itsanas-coordinator
chmod +x target/release/itsanas-coordinator
FAKE
    cat > "$night/fake/docker" <<'FAKE'
#!/bin/sh
case "$1" in compose) ;; *) exit 0 ;; esac
echo x >> "$NIGHT/builds"
[ ! -e "$NIGHT/offline" ] || exit 1
git rev-parse HEAD > "$NIGHT/installed"
FAKE
    chmod +x "$night/fake/"*
    # The script coordinator.sh writes, with its variables as it sets them.
    {
        printf 'cat <<UPDATE\n'
        sed -n '/itsanas-coordinator-update <<UPDATE$/,/^UPDATE$/p' install/coordinator.sh | sed 1d
    } > "$night/write.sh"
    env OWNER=owner OWNER_HOME="$night/owner" CHECKOUT="$night/checkout" BIN_DST="$night/installed" \
        sh "$night/write.sh" > "$night/systemd.sh"
    # A night of `$1`: its exit code, and how many builds it took.
    night_run() {
        : > "$night/builds"
        env PATH="$night/fake:$PATH" NIGHT="$night" HOME="$night/owner" sh "$1" >"$night/out" 2>&1
        night_code=$?
        night_builds=$(grep -c x "$night/builds")
    }
    for way in systemd docker; do
        case "$way" in
            systemd) script="$night/systemd.sh" ;;
            *) script="$night/checkout/install/docker/update.sh" ;;
        esac
        rm -f "$night/offline" "$night/installed"
        night_run "$script"
        # Something new comes, on a night without a network for the build.
        echo "$way" >> "$night/origin/new"
        night_git "$night/origin" add -A
        night_git "$night/origin" commit -m "for $way"
        wanted=$(git -C "$night/origin" rev-parse HEAD)
        : > "$night/offline"
        night_run "$script"
        failed_night=$night_code
        rm -f "$night/offline"
        night_run "$script"
        if [ "$failed_night" -eq 0 ]; then
            bad "red_team: the nightly update ($way) says a build that failed went well"
        elif ! grep -q "$wanted" "$night/installed" 2>/dev/null; then
            bad "red_team: the nightly update ($way) skips for good a version whose build failed once"
            sed 's/^/    /' "$night/out"
        else
            night_run "$script"
            if [ "$night_code" -ne 0 ] || [ "$night_builds" -ne 0 ]; then
                bad "the nightly update ($way) builds again with nothing new (exit $night_code)"
                sed 's/^/    /' "$night/out"
            else
                say "red_team: the nightly update ($way) builds the next night what failed, then nothing until something new"
            fi
        fi
    done
    rm -rf "$night"
else
    say "git is not here; the coordinator's nightly update was not run"
fi
