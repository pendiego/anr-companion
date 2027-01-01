#!/bin/sh
# Publishes the version in Cargo.toml as a GitHub release, which installed apps then update to. With --prerelease, for
# testing, they do not: later, `gh release edit <tag> --prerelease=false --latest` sends the same files to everyone.
set -e
cd "$(dirname "$0")/.."
tag=v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
git fetch -q --tags
mkdir -p target
dev/notes.sh "$tag" >target/notes.md # First: it stops here when the version has no notes.
dev/run.sh cargo xwin build --profile dev-fast --target x86_64-pc-windows-msvc
IMAGE=linux dev/run.sh dev/linux.sh
# Installed copies look for these names: they must not change.
cp target/x86_64-pc-windows-msvc/dev-fast/anr-companion.exe target/linux/dist/
cd target/linux/dist
files="anr-companion.exe anr-companion-linux-x86_64 anr-companion-linux-x86_64.AppImage anr-companion-linux-x86_64.flatpak"
sha256sum $files >SHA256SUMS.txt
gh release create "$tag" $files SHA256SUMS.txt --target "$(git rev-parse HEAD)" \
    --title "ANR Companion $tag" --notes-file ../../notes.md "$@"
