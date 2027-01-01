#!/bin/sh
# Runs a command in the build container: dev/run.sh cargo test
# IMAGE=linux picks the one that builds what Linux users download: IMAGE=linux dev/run.sh dev/linux.sh
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
case ${IMAGE-} in
    '') image=anr-companion-dev dockerfile=Dockerfile target=$here/target ;;
    linux) image=anr-companion-linux dockerfile=Dockerfile.linux target=$here/target/linux ;;
    *) echo "unknown IMAGE: $IMAGE" >&2 && exit 2 ;;
esac
docker image inspect "$image" >/dev/null 2>&1 || docker build -t "$image" -f "$here/dev/$dockerfile" "$here/dev"
mkdir -p "$HOME/.cache/anr-companion/cargo" "$HOME/.cache/anr-companion/xwin"

# A new build takes the place of the old one. Cargo never deletes what other dependencies, another version or another
# compiler left in the folder, and that is gigabytes each time.
inputs() { { docker image inspect -f '{{.Id}}' "$image" && cat "$here/Cargo.toml" "$here/Cargo.lock"; } | sha256sum; }
mkdir -p "$target"
if [ "$(cat "$target/.inputs" 2>/dev/null)" != "$(inputs)" ]; then
    find "$target" -mindepth 1 -maxdepth 1 ! -name linux ! -name screens -exec rm -rf {} +
fi

status=0
docker run --rm ${SCREENS+-e SCREENS} ${ANR_PACKAGES+-e ANR_PACKAGES} --user "$(id -u):$(id -g)" -e HOME=/tmp \
    -v "$here:/work" \
    -v "$HOME/.cache/anr-companion/cargo:/cache/cargo" \
    -v "$HOME/.cache/anr-companion/xwin:/cache/xwin" \
    "$image" "$@" || status=$?
# After the build: Cargo may have written the lock file.
inputs >"$target/.inputs"
exit $status
