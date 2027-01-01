#!/bin/sh
# The app on a real X server, with a window manager and a Wine program as the game:
# IMAGE=linux dev/run.sh dev/e2e.sh
set -eu
cd "$(dirname "$0")/.."
# Not `exec`: as the first process of the container, xvfb-run never hears that its server is up.
xvfb-run -a -s "-screen 0 1280x800x24" sh -c '
    openbox >/dev/null 2>&1 &
    cargo test --profile dev-fast --test linux -- --ignored --nocapture --test-threads=1'
