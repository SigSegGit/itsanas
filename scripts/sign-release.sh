#!/bin/sh
# Sign and publish the ITSaNAS release CI has just built -- the Linux/macOS
# twin of scripts/sign-release.ps1 (double-click scripts/sign-release.cmd on
# Windows).
#
#   sh scripts/sign-release.sh [TAG]
#
# The release workflow (.github/workflows/release.yml) builds the binaries on a
# v* tag and leaves a DRAFT release holding them and an unsigned manifest.txt.
# This script: makes the release key the first time (asking first), finds the
# newest draft with `gh`, downloads its binaries and refuses unless each one
# matches manifest.txt and the manifest's version is the tag's (printing each
# SHA-256), shows what it is about to sign, signs it with
# `itsanas-release sign` -- which asks the passphrase itself, hidden; this
# script never sees, prints or stores it -- uploads manifest.txt.sig, publishes
# the release and says what it published.
#
# Environment:
#   ITSANAS_RELEASE_KEY  the sealed key file
#                        (default: ~/itsanas-release-key/release-signing.key;
#                        not under ~/.itsanas*, which install/clean.sh removes)
#   ITSANAS_REPO         owner/name (default: SigSegGit/itsanas)

set -u

KEY="${ITSANAS_RELEASE_KEY:-$HOME/itsanas-release-key/release-signing.key}"
REPO="${ITSANAS_REPO:-SigSegGit/itsanas}"
TAG="${1:-}"
CHECKOUT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 1

fail() { printf '\nerror: %s\n' "$1" >&2; exit 1; }

# An empty line asks again, three times at most, instead of meaning no: on
# Windows a keypress made during the wait before the question was read as an
# empty answer and stopped the release (hand test, 2026-10-22).
confirm() {  # question [hint]
    tries=0
    while [ "$tries" -lt 3 ]; do
        printf '%s [y/N] ' "$1"
        read -r answer < /dev/tty || return 1
        case "$answer" in
            y|Y|yes|YES|o|oui) return 0 ;;
            '') echo "${2:-type y for yes, n for no}" ;;
            *) return 1 ;;
        esac
        tries=$((tries + 1))
    done
    return 1
}

# Built from this checkout, so the code that touches the key is the code in the
# repository, not a binary downloaded from anywhere.
release_tool() {
    cargo run -q --release --manifest-path "$CHECKOUT/Cargo.toml" -p itsanas-release -- "$@"
}

command -v gh >/dev/null 2>&1 \
    || fail "the GitHub command line (gh) is not installed: https://cli.github.com, then gh auth login"
command -v cargo >/dev/null 2>&1 \
    || fail "cargo is not installed here: install Rust from https://rustup.rs and run this again"
gh auth status >/dev/null 2>&1 \
    || fail "gh is not logged in to GitHub: run  gh auth login  then this again"

# ------------------------------------------------------------ the key, once
if [ ! -f "$KEY" ]; then
    echo "There is no release key at $KEY."
    echo "The release key signs every ITSaNAS version; nodes install only what it signed."
    echo "It is made once, here, sealed under a passphrase you choose."
    confirm "Create it now?" \
        || fail "nothing was done. If your key file is elsewhere, set ITSANAS_RELEASE_KEY to its path."
    release_tool keygen --out "$KEY" \
        || fail "the key was not created (the reason is just above): run this again"
    echo
    echo "Do the offline copy now, before publishing anything: copy the file above to a"
    echo "USB stick, put the stick in a drawer, and keep the passphrase on paper elsewhere."
    printf 'Press Enter once the copy is made. '
    read -r _ < /dev/tty
fi

# ------------------------------------------------------- the draft to sign
if [ -z "$TAG" ]; then
    TAG=$(gh release list -R "$REPO" --limit 30 --json tagName,isDraft \
        --jq '[.[] | select(.isDraft)][0].tagName // empty') \
        || fail "could not list the releases of $REPO: check your network and gh auth status"
    [ -n "$TAG" ] \
        || fail "no draft release in $REPO: push a v* tag and wait for the release workflow to finish"
fi

# What is signed is what is checked out here, never what GitHub says a tag is:
# a tag is moved by whoever holds a GitHub token.
COMMIT=$(git -C "$CHECKOUT" rev-parse HEAD) || fail "$CHECKOUT is no git checkout"
same_commit() {
    [ -z "$(git -C "$CHECKOUT" status --porcelain)" ] \
        || fail "uncommitted changes in $CHECKOUT: nothing was signed"
    tagged=$(gh api "repos/$REPO/commits/$TAG" --jq .sha) \
        || fail "could not read the commit of $TAG: nothing was signed"
    [ "$tagged" = "$COMMIT" ] \
        || fail "$TAG is on $tagged on GitHub and this checkout is on $COMMIT: somebody moved it, or this is not the tag's checkout (git switch --detach $TAG); nothing was signed"
}
same_commit

WORK=$(mktemp -d) || fail "could not make a temporary directory"
trap 'rm -rf "$WORK"' EXIT INT TERM

# Every binary too, not only the manifest: a draft is writable by anyone with
# write access to the repository, so the manifest is signed only once each
# binary it lists has been measured here and found identical.
gh release download "$TAG" -R "$REPO" -p manifest.txt -p 'ITSaNAS-*' -D "$WORK" \
    || fail "could not download release $TAG: did the release workflow finish? Look at its run on GitHub"
MANIFEST="$WORK/manifest.txt"
release_tool check --dir "$WORK" --tag "$TAG" \
    || fail "the draft $TAG does not match its own manifest (the reason is just above): do not sign it, nothing was signed"
# A manifest rewritten together with its binaries passes `check`: what is signed
# is what the workflow's run for this tag's commit kept, byte for byte, the
# Windows installer included. GitHub keeps a run's files 30
# days. Nor is anything published that was not looked at.
ASSETS=$(gh release view "$TAG" -R "$REPO" --json assets --jq '.assets[].name') \
    || fail "could not list the files of $TAG: nothing was signed"
printf '%s\n' "$ASSETS" | while IFS= read -r asset; do
    case "$asset" in manifest.txt|manifest.txt.sig) continue ;; esac
    [ -f "$WORK/$asset" ] || exit 1
done || fail "the draft $TAG has files no release has: nothing was signed"
RUN=$(gh run list -R "$REPO" --workflow release.yml --commit "$COMMIT" --branch "$TAG" --event push \
    --status success --limit 1 --json databaseId --jq '.[0].databaseId // empty') \
    || fail "could not list the runs of the release workflow: nothing was signed"
[ -n "$RUN" ] || fail "no successful run of the release workflow for $TAG: nothing was signed"
gh run download "$RUN" -R "$REPO" -D "$WORK/built" \
    || fail "the files of run $RUN are not there any more (GitHub keeps them 30 days): delete the draft, then run all the jobs of the release workflow again for $TAG; nothing was signed"
release_tool same-as-built --dir "$WORK" --run "$WORK/built" \
    || fail "the draft $TAG is not what the workflow built (the reason is just above): do not sign it, nothing was signed"
VERSION=$(sed -n 's/^version //p' "$MANIFEST" | head -n 1)
TARGETS=$(awk '$1 == "file" { print $2 }' "$MANIFEST")

echo
echo "Draft $TAG: ITSaNAS $VERSION, binaries for:"
printf '%s\n' "$TARGETS" | sed 's/^/  /'
confirm "Sign it and publish it?" "type y to sign and publish, n to stop" \
    || fail "nothing was signed or published"

same_commit
release_tool sign "$MANIFEST" --key "$KEY" \
    || fail "not signed (the reason is just above): nothing was published"
gh release upload "$TAG" -R "$REPO" "$MANIFEST.sig" --clobber \
    || fail "the signature could not be uploaded to $TAG: run this again, it is safe"
# The notes with this release's tag and version in each direct link.
# No Android link when this release carries no APK.
case "${TAG#v}" in *[!0-9.]*|'') fail "$TAG is not a release tag (vX.Y.Z)" ;; esac
case "$VERSION" in *[!0-9.]*|'') fail "the manifest's version $VERSION is not X.Y.Z" ;; esac
sed -e "s/{tag}/$TAG/g" -e "s/{version}/$VERSION/g" "$(dirname -- "$0")/../install/release-notes.md" > "$WORK/notes.md"
grep -q '^file android-apk ' "$MANIFEST" || { grep -v -- '-Android.apk' "$WORK/notes.md" > "$WORK/notes2.md"; mv "$WORK/notes2.md" "$WORK/notes.md"; }
gh release edit "$TAG" -R "$REPO" --draft=false --notes-file "$WORK/notes.md" \
    || fail "signed and uploaded, but $TAG is still a draft: run this again, or publish it on GitHub"

echo
echo "Published ITSaNAS $VERSION ($TAG), signed, for: $(printf '%s' "$TARGETS" | tr '\n' ' ')"
echo "Testers can now install it: see docs/RELEASING.md."
