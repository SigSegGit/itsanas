#!/bin/sh
# Pull this checkout's main (fast-forward only) and rebuild the container if
# it is of another commit. For cron or a systemd timer, as the checkout's owner (in the
# docker group): 0 4 * * * sh ~/itsanas/install/docker/update.sh
set -eu
cd "$(dirname -- "$0")/../.."
git fetch --quiet origin main
git merge --ff-only --quiet origin/main
# The commit the container was last built from, written once it runs: a build
# that failed is made up the next night, though the checkout moves no more.
installed=$(git rev-parse --git-path itsanas-installed)
[ "$(cat "$installed" 2>/dev/null)" != "$(git rev-parse HEAD)" ] || exit 0
docker compose -f install/docker/compose.yml up -d --build
git rev-parse HEAD > "$installed"
docker image prune -f >/dev/null
echo "itsanas-coordinator rebuilt at $(git rev-parse --short HEAD)"
