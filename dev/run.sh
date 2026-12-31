#!/bin/sh
# Runs a command in the build container: dev/run.sh cargo test
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
docker image inspect anr-companion-dev >/dev/null 2>&1 || docker build -t anr-companion-dev "$here/dev"
mkdir -p "$HOME/.cache/anr-companion/cargo" "$HOME/.cache/anr-companion/xwin"
exec docker run --rm ${SCREENS+-e SCREENS} --user "$(id -u):$(id -g)" -e HOME=/tmp \
    -v "$here:/work" \
    -v "$HOME/.cache/anr-companion/cargo:/cache/cargo" \
    -v "$HOME/.cache/anr-companion/xwin:/cache/xwin" \
    anr-companion-dev "$@"
