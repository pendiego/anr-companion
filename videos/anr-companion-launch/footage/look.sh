#!/bin/sh
# footage/look.sh 0,2.5,4.1 [cols]   snapshots these seconds on the PC and brings one sheet back to snapshots/look.jpg
set -e
here=$(cd "$(dirname "$0")" && pwd)
cols=${2:-3}
n=$(echo "$1" | tr ',' '\n' | wc -l)
sh "$here/pc.sh" sync
sh "$here/pc.sh" run "Remove-Item -Recurse -Force look -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force look | Out-Null; Remove-Item look\\*.png
  \$log = npx --yes hyperframes@0.10.84 snapshot . --no-end --at $1 2>&1 | % { \"\$_\" }
  \$dir = (\$log | Select-String 'saved to (.+)\$').Matches[0].Groups[1].Value
  \$i = 0; Get-ChildItem \$dir -Filter *.png | Where-Object Name -notmatch 'contact' | Sort-Object { [double][regex]::Match(\$_.Name, '(\d+(\.\d+)?)s').Groups[1].Value } | % { Copy-Item \$_.FullName ('look\{0:d3}.png' -f \$i); \$i++ }
  \"\$i frames\"; (Get-ChildItem \$dir | Select-Object -First 3).Name
  ffmpeg -y -v error -framerate 1 -i look/%03d.png -vf 'scale=$((1920 / cols)):-2,tile=${cols}x$(((n + cols - 1) / cols)):padding=6' -frames:v 1 -q:v 2 look/sheet.jpg"
mkdir -p "$here/../snapshots"
scp -q -o LogLevel=ERROR "$PC:C:/anr-film/video/look/sheet.jpg" "$here/../snapshots/look.jpg"
