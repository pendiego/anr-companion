#!/bin/sh
# Builds what Linux users download into target/linux/dist. In the Linux image: IMAGE=linux dev/run.sh dev/linux.sh
set -eu
cd "$(dirname "$0")/.."
cargo build --profile dev-fast
dist=$CARGO_TARGET_DIR/dist
rm -rf "$dist"
mkdir -p "$dist"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
id=io.github.pendiego.anr-companion
bin=$CARGO_TARGET_DIR/dev-fast/anr-companion
cp "$bin" "$dist/anr-companion-linux-x86_64"

# The program with the few libraries a desktop may lack. What belongs to the host's drivers stays the host's.
usr=$work/usr
mkdir -p "$usr/bin" "$usr/lib"
cp "$bin" "$usr/bin/anr-companion"
for library in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
    cp -L "/usr/lib/x86_64-linux-gnu/$library" "$usr/lib/"
done
# RPATH, not RUNPATH: it also counts for what those libraries load. No variable to leak into games.
patchelf --force-rpath --set-rpath '$ORIGIN/../lib' "$usr/bin/anr-companion"

entry() {
    printf '[Desktop Entry]\nType=Application\nName=ANR Companion\nExec=%s\nIcon=%s\nCategories=Game;Utility;\nStartupWMClass=%s\n' \
        "$1" "$id" "$id"
}

image=$work/AppDir
mkdir "$image"
cp -r "$usr" "$image/usr"
ln -s usr/bin/anr-companion "$image/AppRun"
entry anr-companion >"$image/$id.desktop"
cp assets/impulso.svg "$image/$id.svg"
ARCH=x86_64 /opt/appimagetool/AppRun --no-appstream --runtime-file /opt/runtime-x86_64 "$image" \
    "$dist/anr-companion-linux-x86_64.AppImage"

# A sandbox would hide the games' processes, sensors and prefixes: the Flatpak only carries the program to the host.
flat=$work/flatpak
mkdir -p "$flat/files/bin" "$flat/export/share/applications" "$flat/export/share/icons/hicolor/scalable/apps"
cp -r "$usr/lib" "$flat/files/lib"
cp "$usr/bin/anr-companion" "$flat/files/bin/anr-companion"
cat >"$flat/files/bin/anr-companion.sh" <<'END'
#!/bin/sh
path=$(sed -n 's/^app-path=//p' /.flatpak-info)
exec flatpak-spawn --host --env=ANR_COMPANION_PACKAGE=flatpak "$path/bin/anr-companion" "$@"
END
chmod +x "$flat/files/bin/anr-companion.sh"
cat >"$flat/metadata" <<END
[Application]
name=$id
runtime=org.freedesktop.Platform/x86_64/25.08
sdk=org.freedesktop.Sdk/x86_64/25.08
command=anr-companion.sh

[Session Bus Policy]
org.freedesktop.Flatpak=talk
END
entry anr-companion.sh >"$flat/export/share/applications/$id.desktop"
cp assets/impulso.svg "$flat/export/share/icons/hicolor/scalable/apps/$id.svg"
# The icon check would want a sandbox inside this container.
flatpak build-export --disable-sandbox "$work/repo" "$flat"
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo \
    "$work/repo" "$dist/anr-companion-linux-x86_64.flatpak" "$id"

ls -l "$dist"
