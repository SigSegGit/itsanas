#!/usr/bin/env sh
# ITSaNAS installer for macOS, Apple silicon and Intel.
#
#   sh install/macos.sh
#   sh install/macos.sh --help
#
# What is different from Linux
# ----------------------------
#
# **The Command Line Tools are not installed by default and Rust cannot link
# without them.** A fresh Mac has no `cc`; typing `cc` triggers a graphical
# prompt, and a script that ignores it leaves the user staring at a dialog they
# did not ask for while the build fails. So it is checked, triggered on purpose
# with an explanation, and waited for: a fresh Mac is one command.
#
# **The PATH.** `~/.local/bin` is on nobody's PATH on a Mac. The installer
# offers to add one marked line to the login profile (`~/.zprofile` for zsh,
# the default shell), does it under --yes, and `--clean` removes that line.
#
# **launchd, not systemd.** A LaunchAgent under ~/Library/LaunchAgents runs in
# the user's session, which is where a daemon holding the user's keys belongs.
#
# **Gatekeeper.** A binary built here is not signed or notarised. Running it
# from a terminal is fine — Gatekeeper only quarantines things that arrive with
# the quarantine attribute, which a local build does not have. Downloading a
# prebuilt binary would be a different story, and this installer does not.
#
# The same constraints as the Linux one: POSIX sh, no `set -e`, no parsing that
# is not checked, and safe to run twice.
#
# This runs in CI on every push, on `macos-latest` — Apple silicon — and
# finishes with `scripts/smoke.sh`. Before that job existed it had never been
# executed anywhere, by anybody, which is a thing a fresh-machine installer
# should not be able to say about itself.

set -u

VERSION="1.0"
MIN_RUST_MAJOR=1
MIN_RUST_MINOR=88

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

PREFIX="${ITSANAS_PREFIX:-$HOME/.local}"
SOURCE_DIR=""
DO_SERVICE=1
DO_BUILD=1
DO_SMOKE=1
ASSUME_YES=0

# ------------------------------------------------------------------- clean-up
#
# Delegation, not a second implementation. There is one uninstaller and it lives
# in `clean.sh`; three copies of a list of paths is how a machine ends up with a
# service pointing at a binary that was removed by the other copy.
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
        "the installer is piped from the network. Clone the repository and:" \
        "" \
        "  sh install/clean.sh          # show what would go" \
        "  sh install/clean.sh --yes    # do it"
}

usage() {
    cat <<'USAGE'
ITSaNAS installer for macOS

  sh install/macos.sh [options]

Options
  --prefix DIR     where to put the binaries (default: ~/.local)
  --source DIR     build from this checkout instead of looking for one
  --no-service     do not write the LaunchAgent
  --no-build       check the machine and stop, changing nothing
  --no-smoke       skip storing a test file once it is installed
  --yes            do not ask before installing anything
  --clean          remove what a previous install put here, then stop
                   (a dry run; add --yes to actually do it)
  --help           this

It is safe to run this twice.
USAGE
}

while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) [ $# -ge 2 ] || die "--prefix needs a directory"; PREFIX="$2"; shift 2 ;;
        --prefix=*) PREFIX="${1#--prefix=}"; shift ;;
        --source) [ $# -ge 2 ] || die "--source needs a directory"; SOURCE_DIR="$2"; shift 2 ;;
        --source=*) SOURCE_DIR="${1#--source=}"; shift ;;
        --no-service) DO_SERVICE=0; shift ;;
        --no-build) DO_BUILD=0; shift ;;
        --no-smoke) DO_SMOKE=0; shift ;;
        --yes|-y) ASSUME_YES=1; shift ;;
        --clean) shift; run_clean "$@" ;;
        --help|-h) usage; exit 0 ;;
        *) die "unknown option: $1" "Run with --help for the list." ;;
    esac
done

# Ask on the *terminal*, not on standard input. A script fed to `sh` through a
# pipe has the script itself on stdin, so a bare `read` eats the lines the shell
# has not run yet. /dev/tty is the terminal whatever stdin happens to be, and
# when there is no terminal there is nobody to ask.
#
# The test opens it rather than asking about it: `[ -r /dev/tty ]` reads the
# permission bits of a device node that exists whether or not this process has a
# controlling terminal, and answers yes on a machine where the open then fails
# with ENXIO.
confirm() {
    [ "$ASSUME_YES" -eq 1 ] && return 0
    # A subshell: `:` is a POSIX special built-in, and a redirection error on
    # one makes a non-interactive shell exit. dash obeys that and bash does not,
    # so the brace-group form killed install/linux.sh outright on Debian.
    if ! (exec 2>/dev/null; : < /dev/tty); then
        warn "nothing to ask on: this is not running from a terminal"
        info "Re-run with --yes to accept, or save the script and run it."
        return 1
    fi
    printf '  %s [y/N] ' "$1"
    reply=""
    read -r reply < /dev/tty || return 1
    case "$reply" in y|Y|yes|YES) return 0 ;; *) return 1 ;; esac
}

ORIGINAL_PATH="$PATH"

# >>> path-line: identical in linux.sh and macos.sh; check-installers.sh
# compares the two copies and runs this one in a throwaway HOME.
#
# One line, marked, so `clean.sh` can remove exactly it and nothing a person
# wrote. Found on the first real Mac (2026-10-05): the install succeeded and
# `itsanas` was "command not found", because this only warned. A newcomer
# reads a warning after the fact, if at all.
PATH_MARK='# added by the ITSaNAS installer'

# The file a new login shell of this user reads: zsh reads ~/.zprofile; bash
# reads ~/.bash_profile and ignores ~/.profile when that exists; anything else
# gets ~/.profile, which every POSIX login shell reads.
path_profile() {
    case "${SHELL:-}" in
        */zsh) printf '%s\n' "$HOME/.zprofile" ;;
        */bash)
            if [ -f "$HOME/.bash_profile" ]; then
                printf '%s\n' "$HOME/.bash_profile"
            else
                printf '%s\n' "$HOME/.profile"
            fi ;;
        *) printf '%s\n' "$HOME/.profile" ;;
    esac
}

# add_path_line PROFILE DIR: 0 added, 1 already there, 2 could not write.
# "Already there" also covers Debian's stock ~/.profile, which puts
# "$HOME/.local/bin" on the PATH at login if it exists: a second line would
# only put it there twice.
add_path_line() {
    _profile=$1
    _dir=$2
    _line="export PATH=\"$_dir:\$PATH\" $PATH_MARK"
    if [ -f "$_profile" ]; then
        grep -qxF -- "$_line" "$_profile" && return 1
        if [ "$_dir" = "$HOME/.local/bin" ] \
            && grep -qF -- '$HOME/.local/bin' "$_profile"; then
            return 1
        fi
        # A file whose last line has no newline would glue ours onto it.
        if [ -s "$_profile" ] && [ -n "$(tail -c 1 "$_profile")" ]; then
            printf '\n' >> "$_profile" || return 2
        fi
    fi
    printf '%s\n' "$_line" >> "$_profile" || return 2
    return 0
}
# <<< path-line

printf '%sITSaNAS installer %s%s\n' "$C_DIM" "$VERSION" "$C_OFF"
have() { command -v "$1" >/dev/null 2>&1; }

# ------------------------------------------------------------- what is this

step "Looking at this machine"

[ "$(uname -s)" = "Darwin" ] || die "this is not macOS" \
    "uname says $(uname -s). Use install/linux.sh instead."

MACOS_VERSION=$(sw_vers -productVersion 2>/dev/null || echo unknown)
MACOS_MAJOR=${MACOS_VERSION%%.*}
case "$MACOS_MAJOR" in
    ''|*[!0-9]*) warn "could not read the macOS version" ;;
    *)
        if [ "$MACOS_MAJOR" -lt 12 ]; then
            warn "macOS $MACOS_VERSION is older than the toolchain is tested on"
            info "Rust supports macOS 10.12 and newer; this may still work."
        else
            ok "macOS $MACOS_VERSION"
        fi ;;
esac

case "$(uname -m)" in
    arm64) ok "Apple silicon (arm64)" ;;
    x86_64)
        # Rosetta makes an Apple silicon Mac claim to be x86_64 when the shell
        # itself is translated. Building under Rosetta produces an x86 binary
        # that runs, slowly, on hardware that could have run a native one.
        if sysctl -n sysctl.proc_translated 2>/dev/null | grep -q '^1$'; then
            warn "this shell is running under Rosetta on Apple silicon"
            info "The build would produce an x86 binary and run translated."
            info "Open a native terminal (right-click Terminal in Finder, uncheck"
            info "\"Open using Rosetta\") and run this again."
        else
            ok "Intel (x86_64)"
        fi
        ;;
    *) die "unsupported architecture: $(uname -m)" ;;
esac

# --------------------------------------------------------------- resources

step "Checking there is enough to build with"

MEM_BYTES=$(sysctl -n hw.memsize 2>/dev/null || echo 0)
case "$MEM_BYTES" in ''|*[!0-9]*) MEM_BYTES=0 ;; esac
if [ "$MEM_BYTES" -gt 0 ]; then
    ok "$((MEM_BYTES / 1024 / 1024 / 1024)) GB of memory"
else
    warn "could not read the memory size"
fi

FREE_MB=$(df -Pm "$HOME" 2>/dev/null | awk 'NR==2 {print $4}')
case "${FREE_MB:-}" in
    ''|*[!0-9]*) warn "could not measure free space" ;;
    *)
        if [ "$FREE_MB" -lt 4000 ]; then
            warn "${FREE_MB} MB free; the build wants about 4 GB"
        else
            ok "${FREE_MB} MB free"
        fi ;;
esac

# --------------------------------------------------------------- toolchain

step "Checking the build tools"

# The Command Line Tools. A fresh Mac has none, and `cc` is a stub that pops a
# graphical installer. A script that just runs cargo leaves the user looking at
# a dialog with no idea where it came from.
if xcode-select -p >/dev/null 2>&1; then
    ok "Xcode command line tools at $(xcode-select -p)"
else
    warn "the Xcode command line tools are missing"
    info "Rust links with Apple's linker, which comes from these tools."
    confirm "Trigger the installer now?" \
        || die "stopping: the command line tools are needed" \
               "Install them with:  xcode-select --install"
    xcode-select --install 2>/dev/null
    # Wait rather than die. Dying asked a person on a fresh Mac to notice the
    # end of a 1 GB download and run the command again; the whole point of
    # one command is that they do not have to. clang is the last thing the
    # package puts in place, and the linker Rust needs comes with it. An hour
    # bounds it: a stalled download should end in a message, not a terminal
    # that waits for ever.
    CLT_CLANG=/Library/Developer/CommandLineTools/usr/bin/clang
    info "A window should have appeared: accept it. It downloads about 1 GB."
    info "Waiting for it here (at most an hour); nothing to re-run."
    # Over ssh there is no screen for that window, and the wait would be an
    # hour of silence. Say so now, not when the hour is up.
    if [ -n "${SSH_CONNECTION:-}" ]; then
        warn "this is an ssh session: the window opens on the Mac's own screen, if anyone is logged in there"
        info "If nobody can click it, stop (Ctrl-C) and install the tools from the Mac itself."
    fi
    waited=0
    until [ -x "$CLT_CLANG" ] && xcode-select -p >/dev/null 2>&1; do
        [ "$waited" -ge 3600 ] && die "the command line tools did not arrive within an hour" \
            "If no window appeared, get them from" \
            "https://developer.apple.com/download/all/ and run this again."
        sleep 10
        waited=$((waited + 10))
        [ $((waited % 60)) -eq 0 ] && info "still waiting ($((waited / 60)) min)"
    done
    ok "Xcode command line tools at $(xcode-select -p)"
fi

# Rust. Compared as integers after an explicit split, for the same reason as
# everywhere else: the version string's shape is not a promise.
# rustup installs into ~/.cargo/bin and this script passes --no-modify-path, so
# a shell that has not sourced ~/.cargo/env will not see it. Without this, the
# second run of the installer reports "rust is not installed" about the Rust the
# first run installed -- nothing broken, everything looking broken, on a machine
# nobody has set up.
#
# --no-modify-path stays: silently editing somebody's shell profile is not an
# installer's business. Finding what it put there is.
if [ -x "$HOME/.cargo/bin/rustc" ]; then
    case ":$PATH:" in
        *":$HOME/.cargo/bin:"*) ;;
        *) PATH="$HOME/.cargo/bin:$PATH"; export PATH ;;
    esac
fi

rust_is_new_enough() {
    have rustc || return 1
    _v=$(rustc --version 2>/dev/null | awk '{print $2}')
    [ -n "$_v" ] || return 1
    _major=${_v%%.*}
    _rest=${_v#*.}
    _minor=${_rest%%.*}
    case "$_major$_minor" in ''|*[!0-9]*) return 1 ;; esac
    [ "$_major" -gt "$MIN_RUST_MAJOR" ] && return 0
    [ "$_major" -eq "$MIN_RUST_MAJOR" ] && [ "$_minor" -ge "$MIN_RUST_MINOR" ] && return 0
    return 1
}

if rust_is_new_enough; then
    ok "rust $(rustc --version 2>/dev/null | awk '{print $2}')"
else
    if have rustc; then
        warn "rust $(rustc --version 2>/dev/null | awk '{print $2}') is older than ${MIN_RUST_MAJOR}.${MIN_RUST_MINOR}"
    else
        warn "rust is not installed"
    fi

    if have rustup; then
        rustup update stable || die "rustup update failed"
    else
        # Homebrew's rust is a possibility and is deliberately not used: it
        # lags, and mixing it with a rustup toolchain later is a source of
        # confusion nobody enjoys. rustup is the supported path.
        confirm "Install the Rust toolchain with rustup?" \
            || die "stopping: Rust ${MIN_RUST_MAJOR}.${MIN_RUST_MINOR} or newer is needed"
        # In a directory of its own: under a fixed name in /tmp, another user
        # of this machine chooses what runs here.
        rustup_dir=$(mktemp -d) || die "could not make a temporary directory"
        curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o "$rustup_dir/init.sh" \
            || die "could not download rustup" "Check the network and try again."
        sh "$rustup_dir/init.sh" -y --no-modify-path --profile minimal \
            || die "rustup failed to install the toolchain"
        rm -rf "$rustup_dir"
        PATH="$HOME/.cargo/bin:$PATH"; export PATH
    fi
    rust_is_new_enough || die "Rust is still older than ${MIN_RUST_MAJOR}.${MIN_RUST_MINOR}" \
        "Open a new shell and run this again."
    ok "rust $(rustc --version 2>/dev/null | awk '{print $2}')"
fi

if [ -x "$HOME/.cargo/bin/rustc" ]; then
    case ":${ORIGINAL_PATH:-$PATH}:" in
        *":$HOME/.cargo/bin:"*) ;;
        *)
            warn "$HOME/.cargo/bin is not on your PATH"
            info "This run found it anyway. For your shells, add to ~/.profile:"
            info "  . \"\$HOME/.cargo/env\"" ;;
    esac
fi

if [ "$DO_BUILD" -eq 0 ]; then
    step "Stopping here (--no-build)"
    ok "this machine can build ITSaNAS"
    exit 0
fi

# ----------------------------------------------------------------- sources

step "Getting the source"

if [ -n "$SOURCE_DIR" ]; then
    [ -f "$SOURCE_DIR/Cargo.toml" ] || die "$SOURCE_DIR is not an ITSaNAS checkout"
    BUILD_DIR="$SOURCE_DIR"
else
    HERE=$(CDPATH='' cd -- "$(dirname -- "$0")/.." 2>/dev/null && pwd)
    [ -n "${HERE:-}" ] && [ -f "$HERE/Cargo.toml" ] || die "nothing to build" \
        "Run this from inside a checkout, or pass --source DIR."
    BUILD_DIR="$HERE"
fi
ok "building from $BUILD_DIR"

# ------------------------------------------------------------------- build

step "Building (5-15 minutes the first time)"

( cd "$BUILD_DIR" && cargo build --release --locked ) || die "the build failed" \
    "If it mentioned a missing linker or SDK, the command line tools are" \
    "incomplete: xcode-select --install" \
    "" \
    "If it mentioned a checksum or a download, the network dropped: run this" \
    "again, cargo resumes."
ok "built"

# ----------------------------------------------------------------- install

step "Installing"

BIN_DIR="$PREFIX/bin"
mkdir -p "$BIN_DIR" || die "could not create $BIN_DIR"
for prog in itsanas itsanas-coordinator; do
    src="$BUILD_DIR/target/release/$prog"
    [ -x "$src" ] || die "$prog was not produced by the build" "Expected $src."
    # Copy beside it, then rename over it: a new file, not new bytes in the old
    # one. On Apple silicon `cp -f` over an existing binary keeps its inode, the
    # kernel keeps the old code signature for it, and the new program is killed
    # at launch (a partner's Mac, 2026-10-06: "the installed binary does not
    # run"). The rename also leaves a running daemon its old file.
    cp "$src" "$BIN_DIR/.$prog.new" && mv -f "$BIN_DIR/.$prog.new" "$BIN_DIR/$prog" \
        || die "could not copy $prog to $BIN_DIR"
    ok "$BIN_DIR/$prog"
done

case ":$PATH:" in
    *":$BIN_DIR:"*) ok "$BIN_DIR is already on your PATH" ;;
    *)
        PROFILE=$(path_profile)
        warn "$BIN_DIR is not on your PATH, so \`itsanas\` would be \"command not found\""
        if confirm "Add it to $PROFILE (one marked line; --clean removes it)?"; then
            add_path_line "$PROFILE" "$BIN_DIR"
            case $? in
                0) ok "added to $PROFILE; open a new terminal to use \`itsanas\`" ;;
                1) ok "$PROFILE already puts it there; open a new terminal" ;;
                *) warn "could not write $PROFILE"
                   info "Add this line to it yourself:"
                   info "  export PATH=\"$BIN_DIR:\$PATH\"" ;;
            esac
        else
            info "Add this to $PROFILE and open a new terminal:"
            info "  export PATH=\"$BIN_DIR:\$PATH\""
        fi ;;
esac

# ----------------------------------------------------------------- service

if [ "$DO_SERVICE" -eq 1 ]; then
    step "Writing the LaunchAgent"

    AGENT_DIR="$HOME/Library/LaunchAgents"
    mkdir -p "$AGENT_DIR" || die "could not create $AGENT_DIR"
    PLIST="$AGENT_DIR/net.itsanas.daemon.plist"

    if [ -f "$PLIST" ]; then
        ok "$PLIST already exists; left alone"
    else
        # Written but deliberately not loaded. The daemon needs the passphrase,
        # and a plist that carries one is a decision the user should make on
        # purpose rather than inherit from an installer: everything in
        # ~/Library/LaunchAgents is readable by anything running as them.
        cat > "$PLIST" <<PLIST_END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>net.itsanas.daemon</string>
  <key>ProgramArguments</key>
  <array>
    <string>$BIN_DIR/itsanas</string>
    <string>daemon</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict><key>SuccessfulExit</key><false/></dict>
  <key>StandardOutPath</key>
  <string>$HOME/Library/Logs/itsanas.log</string>
  <key>StandardErrorPath</key>
  <string>$HOME/Library/Logs/itsanas.log</string>
  <!-- The passphrase. Uncomment and fill in, or leave it out and run
       \`itsanas daemon\` by hand so it can ask. Anything running as you can
       read this file. -->
  <!--
  <key>EnvironmentVariables</key>
  <dict>
    <key>ITSANAS_PASSPHRASE</key>
    <string>your-passphrase-here</string>
  </dict>
  -->
</dict>
</plist>
PLIST_END
        ok "$PLIST (written, not loaded)"

        # plutil is part of macOS and validates the file. A malformed plist is
        # rejected by launchd with a message that says nothing useful.
        if have plutil; then
            if plutil -lint "$PLIST" >/dev/null 2>&1; then
                ok "the plist parses"
            else
                warn "plutil says the plist is malformed; launchd will refuse it"
                plutil -lint "$PLIST"
            fi
        fi

        info "Load it once you have decided about the passphrase:"
        info "  launchctl load -w $PLIST"
        info "  tail -f ~/Library/Logs/itsanas.log"
    fi
fi

# --------------------------------------------------------------- menu bar

# The menu-bar item goes with the service, written and not loaded like it:
# scripts/tray-autostart.sh writes ~/Library/LaunchAgents/net.itsanas.menubar.plist,
# which shows the dot from the next login (or at once with the launchctl line
# it prints). A dot for a node with no service would only ever say stopped.
if [ "$DO_SERVICE" -eq 1 ] && [ -r "$BUILD_DIR/scripts/tray-autostart.sh" ]; then
    step "Writing the menu-bar item"
    ITSANAS_BIN="$BIN_DIR/itsanas" sh "$BUILD_DIR/scripts/tray-autostart.sh" install \
        || warn "the menu-bar item was not written; the daemon is unaffected"
fi

# ------------------------------------------------------------------- check

step "Checking what was installed"
INSTALLED_VERSION=$("$BIN_DIR/itsanas" --version 2>/dev/null)
INSTALLED_STATUS=$?
[ -n "$INSTALLED_VERSION" ] || die "the installed binary does not run" \
    "Tried: $BIN_DIR/itsanas --version (exit status $INSTALLED_STATUS;" \
    "137 means the kernel killed it, usually a stale code signature:" \
    "  rm -f $BIN_DIR/itsanas, then run this again)"
ok "$INSTALLED_VERSION"

# `--version` proves the kernel can execute the file and nothing about whether
# the data path works. On Apple silicon that is a live question -- a different
# architecture, a different C compiler, and a filesystem that is case-insensitive
# by default -- and this is the machine nobody here has ever run the installer on.
if [ "$DO_SMOKE" -eq 1 ]; then
    step "Storing a file and reading it back, on this machine"
    if [ -r "$BUILD_DIR/scripts/smoke.sh" ]; then
        if ! sh "$BUILD_DIR/scripts/smoke.sh" "$BIN_DIR/itsanas"; then
            die "it installed but did not work" \
                "The binary runs and the data path does not, which is the" \
                "interesting kind of failure. The output above says which" \
                "step it got to." \
                "" \
                "Skip this check with --no-smoke if you need the install anyway."
        fi
    else
        warn "scripts/smoke.sh is not in this checkout; skipped"
    fi
fi

cat <<NEXT

${C_OK}Installed.${C_OFF}

Next:

  itsanas init --username <your-name>     create an account, print the 24 words
  itsanas pledge 100G                     offer space to other members
  itsanas folder ~/Sync                   the directory to keep in step
  itsanas peer add <host:port>            or point at a coordinator, see below
  itsanas daemon                          run it

  itsanas coordinator <host:port> --device <its-id>
  itsanas register

NEXT
