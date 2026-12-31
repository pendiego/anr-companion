#!/bin/sh
# Everything heavy runs on the Windows PC, over SSH, at the address in PC (user@host). From the server:
#   footage/pc.sh sync            sends this project (sources, not frames)
#   footage/pc.sh app             copies the app there, builds it and films it
#   footage/pc.sh world           renders the 3D game
#   footage/pc.sh cut             turns every frame into the clips of assets/ and brings them back
#   footage/pc.sh film            checks, renders and brings back renders/anr-companion-launch.mp4
#   footage/pc.sh run '<cmd>'     runs a PowerShell command in C:\anr-film\video
set -e
pc=${PC:?set PC to user@host of the Windows PC}
video=$(cd "$(dirname "$0")/.." && pwd)
repo=$(cd "$video/../.." && pwd)
commit=6f65da8 # The app as filmed.
ssh="ssh -o BatchMode=yes -o LogLevel=ERROR"
remote() {
    code=$(printf '%s' "\$ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; \$env:FRAMES='C:/anr-film/frames'; [Diagnostics.Process]::GetCurrentProcess().PriorityClass='BelowNormal'; $1" | iconv -t UTF-16LE | base64 -w0)
    $ssh "$pc" "powershell -NoProfile -ExecutionPolicy Bypass -EncodedCommand $code"
}
sync() {
    remote "New-Item -ItemType Directory -Force C:\anr-film\video | Out-Null"
    tar c -C "$video" --exclude=node_modules --exclude=renders --exclude=snapshots --exclude=look --exclude=assets/video . | $ssh "$pc" "tar x -C C:/anr-film/video"
}
case $1 in
sync) sync ;;
run) remote "Set-Location C:\anr-film\video; $2" ;;
world)
    sync
    remote "Set-Location C:\anr-film\video\footage; npm install --no-fund --no-audit --silent; Set-Location ..
        foreach (\$clip in 'ride 0 760 1', 'hook 0 624 4', 'hook 912 1110 1', 'steps 0 5 1', 'sharp 0 100 1', 'sharp 0 100 1 low', 'ray 0 100 1', 'ray 0 100 1 noisy', 'pass 0 100 1') { node footage/render.mjs clip \$clip.Split(' ') 2>&1 | Select-Object -Last 1 }"
    ;;
cut)
    sync
    remote "Set-Location C:\anr-film\video; node footage/cut.mjs"
    $ssh "$pc" "tar c -C C:/anr-film/video assets/video assets/frames" | tar x -C "$video"
    ;;
film)
    sync
    remote "Set-Location C:\anr-film\video; npx --yes hyperframes@0.10.84 check . 2>&1 | Select-Object -Last 5 | % { \"\$_\" }
        npx --yes hyperframes@0.10.84 render . --fps 60 --quality delivery --video-frame-format png -o renders/anr-companion-launch.mp4 2>&1 | Select-Object -Last 4 | % { \"\$_\" }"
    mkdir -p "$video/renders"
    scp -q -o LogLevel=ERROR "$pc:C:/anr-film/video/renders/anr-companion-launch.mp4" "$video/renders/"
    ;;
app)
    sync
    remote "New-Item -ItemType Directory -Force C:\anr-film\app | Out-Null"
    git -C "$repo" archive $commit | $ssh "$pc" "tar x -C C:/anr-film/app"
    remote "Set-Location C:\anr-film\app
        python C:\anr-film\video\footage\simulate.py src\ui\install.rs
        Set-Content build.rs 'fn main() {}' -Encoding ascii # It only embeds the icon in the .exe.
        Copy-Item C:\anr-film\video\footage\app.rs tests\film.rs -Force
        Copy-Item C:\anr-film\video\footage\take.json take.json -Force
        \$env:GPUI_SHADERS_DIR='C:\anr-film\app\dev\shaders'; \$env:CARGO_TERM_COLOR='never'; $PROBE
        cargo test --profile dev-fast --test film -- --test-threads=1 $2 2>&1 | % { \"\$_\" } | Select-Object -Last 40"
    ;;
esac
