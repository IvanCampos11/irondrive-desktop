#!/usr/bin/env bash
# Starts the installed app on a virtual screen and checks that it stays up and
# that a second launch hands over to it. Run inside xvfb-run and
# dbus-run-session. Writes a screenshot and the log to smoke/.
set -euo pipefail
mkdir -p smoke
export WEBKIT_DISABLE_COMPOSITING_MODE=1

irondrive-desktop > smoke/app.log 2>&1 &
app=$!
trap 'kill "$app" 2>/dev/null || true; cat smoke/app.log' EXIT

sleep 20
kill -0 "$app" || { echo "::error::The app exited on its own"; exit 1; }
import -window root smoke/about.png

# Single instance: the second copy exits by itself, the first keeps running.
timeout 20 irondrive-desktop >> smoke/app.log 2>&1 || { echo "::error::A second launch did not exit cleanly"; exit 1; }
kill -0 "$app" || { echo "::error::The second launch stopped the app"; exit 1; }
