# ANR Companion

A better overlay and settings menu for Apex Neural Rendering (ANR), in Rust with GPUI. Windows only; it runs
next to the game, so the game must be in **borderless window**. Metrics come from ANR's logs.

- F11 shows or hides the overlay, Ctrl+F11 opens the menu (over the game or on the desktop).
- Per game: ANR features, frame generation, quality, recording and OptiScaler options; install and uninstall
  with the official scripts of the latest ANR release (downloaded on demand and checked against `SHA256SUMS.txt`).

The menu is liquid glass: its edges bend the running game, live, and on the desktop the selected game's Steam
artwork. The picture comes from the game's own window, so the menu still shows up in Sunshine, Parsec and OBS.
It is captured only while the menu is open; the overlay never captures anything.

ANR itself is kept up to date in the games that have it: a new release is looked for at start and every 6 hours, and
installed once the game is closed, keeping your settings. If it fails, the previous files come back. Turn it off in
Settings; each game's page then offers an Update button.

Use it only in single-player or offline games.

Unofficial: not made or endorsed by Apex Compute. It ships none of ANR's files; they come from its official releases.

## Build

Everything runs in the container of `dev/Dockerfile`:

```sh
dev/run.sh cargo test --profile dev-fast # logic tests, and screenshots in target/screens/ (SCREENS=hud,overlay for some)
dev/shaders.sh                           # once per GPUI version (Windows: dev/shaders.ps1)
dev/run.sh cargo xwin build --profile dev-fast --target x86_64-pc-windows-msvc
```

The result is `target/x86_64-pc-windows-msvc/dev-fast/anr-companion.exe`, a single file.

`assets/fonts/` holds Inter (SIL Open Font License, see `assets/fonts/LICENSE.txt`).
