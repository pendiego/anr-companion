# Exit 0 when it is safe to open a test window on the desktop: no game running and 10 minutes idle.
$games = Get-Process -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -match '\\steamapps\\common\\|\\Epic Games\\|\\XboxGames\\' }
if ($games) { Write-Output "game running: $($games[0].ProcessName)"; exit 1 }
# quser's IDLE TIME column: "." or "none" (active), "37" (minutes), "2:05" or "1+03:00".
$line = quser 2>$null | Select-String -Pattern '\sconsole\s' | Select-Object -First 1
if (-not $line) { Write-Output "no console session"; exit 1 }
$idle = if ($line.Line -match '\s(\.|none|\d+|\d+:\d+|\d+\+\d+:\d+)\s+\d{1,4}[-/.]\d') { $Matches[1] } else { "." }
$minutes = switch -Regex ($idle) {
    '^\d+$' { [int]$idle; break }
    '^(\d+):(\d+)$' { 60 * [int]$Matches[1] + [int]$Matches[2]; break }
    '^\d+\+' { 24 * 60; break }
    default { 0 }
}
if ($minutes -lt 10) { Write-Output "user active (idle $minutes min)"; exit 1 }
Write-Output "idle $minutes min"
exit 0
