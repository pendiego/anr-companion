#!/bin/sh
# Runs a command in the build container: dev/run.sh cargo test
# IMAGE=linux picks the one that builds what Linux users download: IMAGE=linux dev/run.sh dev/linux.sh
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
case ${IMAGE-} in
    '') image=anr-companion-dev dockerfile=Dockerfile ;;
    linux) image=anr-companion-linux dockerfile=Dockerfile.linux ;;
    *) echo "unknown IMAGE: $IMAGE" >&2 && exit 2 ;;
esac
docker image inspect "$image" >/dev/null 2>&1 || docker build -t "$image" -f "$here/dev/$dockerfile" "$here/dev"
mkdir -p "$HOME/.cache/anr-companion/cargo" "$HOME/.cache/anr-companion/xwin"
exec docker run --rm ${SCREENS+-e SCREENS} ${ANR_PACKAGES+-e ANR_PACKAGES} --user "$(id -u):$(id -g)" -e HOME=/tmp \
    -v "$here:/work" \
    -v "$HOME/.cache/anr-companion/cargo:/cache/cargo" \
    -v "$HOME/.cache/anr-companion/xwin:/cache/xwin" \
    "$image" "$@"
