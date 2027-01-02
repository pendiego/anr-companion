# ANR Companion

A Windows and Linux app in Rust and GPUI. It installs Apex Neural Rendering (ANR) in games, edits its settings and shows an overlay while a game runs. ANR itself is closed source and made by Apex Compute: this project is independent of it.

`README.md` is the short presentation, and `docs/guide.md` tells users how everything works. Every file in `src/` starts with a `//!` that tells what it is for: read those before you open a whole file.

**Pull requests from outside:** `CONTRIBUTING.md` is all we ask of them, and "Rules" below protects the users in every change. "Before you call it done" and "Git and releases" are the maintainers' work: a contributor may do any part of it, and the maintainers do the rest before they merge.

## Commands

Everything runs in a container on Linux. The first run builds the image.

```sh
# One group of logic tests: seconds
dev/run.sh cargo test --profile dev-fast --test logic telemetry

# All tests. The screen tests take about a minute and write target/screens/*.png
dev/run.sh cargo test --profile dev-fast

# Only the screens whose name contains one of these
SCREENS=en-1200-games,hud dev/run.sh cargo test --profile dev-fast --test screens

# target/x86_64-pc-windows-msvc/dev-fast/anr-companion.exe
dev/run.sh cargo xwin build --profile dev-fast --target x86_64-pc-windows-msvc

# The Linux downloads, in target/linux/dist/. A second image, built on the first run
IMAGE=linux dev/run.sh dev/linux.sh

# The app on a real X server, with a Wine program as the game. Screens in target/screens/linux-*.png
IMAGE=linux dev/run.sh dev/e2e.sh
```

- `dev-fast` is the only profile. Another one costs gigabytes in `target/`.
- `dev/run.sh` deletes the old build when `Cargo.toml`, `Cargo.lock` or the image changes, and the next one takes about 8 minutes. A compiler cache makes that seconds, but it needs more disk: with kache on ext4, 3.0 GB instead of 2.2.
- The image has no `rustfmt` and no `clippy`. Follow the style around your change, with lines up to 120 characters.
- The linker's `LNK4099` warnings about missing `.pdb` files are harmless.

## Before you call it done

- Logic changed: run its tests in `tests/logic.rs`.
- Interface changed: render the screens and look at the images, in every language and at the small size. `*-install-dialog.png` and `*-add-*.png` differ on every run, because they show a temporary path.
- `src/platform.rs` or `src/platform/` changed: build for Windows. The Linux tests do not compile the Windows code.
- `src/platform/linux/`, focus or window code changed: run `dev/e2e.sh`.
- The app's window does not open under Wine. Test programs without a window do run there: build them with `cargo xwin test --no-run`.
- Say what you did not try on a real Windows PC.

## Rules

- **The `.ini` files own the game options.** Never copy one into the app's own settings. Edit them through `src/ini.rs`, which keeps comments and order.
- **Nothing about the user leaves the PC except through `src/report.rs`,** which scrubs it and only sends when asked to. The covers in `src/covers.rs` come from the PC for the same reason. `docs/error-reports.md` and its translations promise the user what a report has: change them together with it. The reports are in the Sentry project `anr-companion`.
- **Every write to disk that belongs to the app's state goes through `src/state.rs`.**
- **Text lives in `locales/app.yml`,** in `en`, `pt-BR` and `de`, in that order. A test checks it. German is optional: without a text, or the `.de.md` of a page in `docs/`, the app shows the English one. Write for a player, not for a programmer. A contributor who does not speak Portuguese repeats the English in `pt-BR`, and the maintainers translate it before they merge.
- **System code lives in `src/platform.rs` (Windows) and `src/platform/linux/`.** Whatever the rest of the app calls has to exist in both, with the same signature.
- **On Windows, load system libraries with `platform::driver::library`,** from System32 only. The app often sits in Downloads, next to who knows what.
- **Only read the graphics driver.** Never change one of its settings.
- **Change a game's files only while the game is closed.** In a game with an anti-cheat, change nothing unless the user asks.
- **Never add ANR's files to this repository or to the `.exe`.** The app downloads the official release.
- **This repository is public.** No addresses, user names, paths of someone's PC or keys.
- Options depend on the card: extend `Field::suits`, `Field::offers` and `Field::help` in `src/game.rs`, and their test.
- The design is black and white. Colours, sizes and controls come from `src/theme.rs` and `src/ui/widgets.rs`. Shape, icon and text tell a state, never a colour. Only the covers and the user's accent, in the overlay, have one.
- The overlay's window is exactly as big as its content. When you change what `src/ui/hud.rs` shows, change the sizes there too.

## Traps

- **ANR has no API.** All live numbers come from its logs, and `src/telemetry.rs` explains each line. Frame counts need super resolution or ray reconstruction. With frame generation alone, the FPS comes every 10 seconds.
- **The FPS with frame generation is calculated:** real FPS times the multiplier. ANR does not log when generated frames appear.
- **OptiScaler's FPS limit counts generated frames too.**
- **A Flatpak's process shows paths of its own.** Pass them through `outside` in `src/platform/linux/process.rs`.
- **Under Wine a process is `wine*`.** `platform::exe_of` finds the `.exe` it runs; never use `sysinfo`'s on Linux.
- **GPUI has no window system on Linux without the `x11` feature,** and Debian bookworm's Mesa leaves its windows black on Xvfb.
- **GPUI's version is pinned.** After you change it, run `dev/shaders.sh` and commit `dev/shaders/`.

## Style

- Take the shortest change that solves the problem. No dependency for what a few lines can do.
- Comments are short sentences in plain English that give the reason, not a description of the code. `ponytail:` marks a deliberate shortcut, with its limit and the way out.
- Test what a user would notice, not how the code is written.
- Behaviour a user can see also changes `docs/guide.md`, and `README.md` only when it mentions that behaviour. `docs/overlay.webp` is a cropped in-game screenshot from The Witcher 3, and `docs/games.webp` is a screenshot of a real library, in English.

## Git and releases

- Work in a branch, open a pull request and squash it into `main`. Titles follow Conventional Commits: `fix: show the text on every GPU`.
- Commit, push or publish only when the user asks.
- `docs/releases/v<version>.md` has the notes of each release, under `### Added`, `### Changed` and `### Fixed`. Each item is a bold name and a sentence or two for a player: `- **Overlay:** Shows the FPS over the game.` The same in Portuguese goes in `v<version>.pt-BR.md`, under `### Novo`, `### Mudou` and `### Corrigido`. Add yours to the next version's files in the same pull request. The app carries both and shows them after an update, so it does not build without them. On GitHub, `dev/notes.sh` adds the downloads to the English ones.
- A release reaches everyone who has the app. Raise `version` in `Cargo.toml`, merge, then run `dev/release.sh` from an updated and clean `main`: it builds the files in the folder and tags the last commit. Installed apps only take a higher version.

## Other folders

- `videos/`: the launch film. Git ignores it, so it may be missing.
