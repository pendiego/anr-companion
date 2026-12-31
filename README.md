<p align="center">
  <img src="assets/impulso-tile.svg" width="160" height="160" alt="ANR Companion logo">
</p>

<h1 align="center">ANR Companion</h1>

<p align="center">
  Install, tune, and monitor <a href="https://apexcompute.com/neural-rendering">Apex Neural Rendering (ANR)</a> for each of your games.<br>
  For Windows and Linux. In English and Brazilian Portuguese.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-FFFFFF?labelColor=101820" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows_%7C_Linux-FFFFFF?labelColor=101820" alt="Windows and Linux">
  <img src="https://img.shields.io/badge/built_with-Rust_%2B_GPUI-FFFFFF?labelColor=101820" alt="Built with Rust and GPUI">
</p>

<p align="center">
  <a href="https://github.com/pendiego/anr-companion/releases/latest"><b>Download</b></a> ·
  <a href="#get-started">Get started</a> ·
  <a href="#overlay">Overlay</a> ·
  <a href="#fix-a-problem">Fix a problem</a> ·
  <a href="#contribute">Contribute</a>
</p>

![Games library with the Play button, feature switches, and frame generation settings for the selected game](docs/games.webp)

> [!IMPORTANT]
> Use ANR Companion only with single-player or offline games.
>
> This is an independent project. Apex Compute does not make or endorse it, and the app does not include ANR binaries.

## Features

- **One library:** Your Steam games are already there. Add any other game by its folder.
- **One-click ANR:** Install, update, and remove ANR. The app finds the right folder and the right package.
- **Settings for each game:** Super resolution, ray reconstruction, frame generation, quality, and OptiScaler.
- **Compatibility check:** See whether ANR works in a game, and why it is not running when it is not.
- **Overlay:** FPS, 1% low, ANR cost, and a live frame-time graph over the game.
- **Made for your card:** Load, temperature, and power of NVIDIA, AMD, and Intel cards. Options that cannot work on your card are hidden.

## Get started

ANR needs a game with DirectX 12 or Vulkan, and one of these cards or a newer one: GeForce GTX 16 or RTX 20, Radeon RX 5000, Intel Arc or Core Ultra.

1. Download `anr-companion.exe` from the [latest release](https://github.com/pendiego/anr-companion/releases/latest). Keep it in a folder you can write to, and run it.
2. In **Games**, select a game. If it is missing, use **Add game** and pick its folder.
3. Select **Install ANR** and choose a version.
4. Turn on the features you want and select **Play**.

If the page does not know yet whether ANR works in a game, play it for a minute with the app open.

**ANR 2.0** is the latest official release. **ANR 1.0** is the last beta (FG V.B20): it only generates frames and gets no updates. These names come from this app, not from Apex. To switch, uninstall ANR from the game first.

### On Linux

> [!NOTE]
> The Linux files and the error reports come with the next release, 0.1.4. Until then, you can [build the app yourself](#build-and-test).

For games that run through Proton or Wine, from Steam, Lutris, Heroic, Bottles or a folder. Download one of these from the [latest release](https://github.com/pendiego/anr-companion/releases/latest):

| File | How to run it |
| --- | --- |
| `anr-companion-linux-x86_64.AppImage` | Make it executable and run it. |
| `anr-companion-linux-x86_64` | The same without the package. It needs `libxkbcommon` and `libxkbcommon-x11`. |
| `anr-companion-linux-x86_64.flatpak` | `flatpak install --user anr-companion-linux-x86_64.flatpak`. It runs outside the sandbox, to see your games. |

It needs X11 or Xwayland, and works on a Steam Deck in Desktop Mode only.

- **Proton must load ANR.** The app sets this up in the game's Wine prefix. A Steam game you never started has none yet: start it once, or copy the launch option the game's page shows. Start a game from Lutris, Heroic or Bottles once with the app open.
- **Play** on a game that is not from Steam uses `umu-run`, or else `wine`.
- **No overlay** in games on Wine's Wayland driver or inside gamescope. Installing and settings still work.
- **GNOME** shows the tray icon only with the AppIndicator extension. Without it, start the app again to open the window.

## Overlay

Select **Borderless Window** in the game's display settings, or the overlay cannot appear.

| Shortcut | Action |
| --- | --- |
| <kbd>F11</kbd> | Show or hide the overlay in the game. |
| <kbd>Ctrl</kbd> + <kbd>F11</kbd> | Open the menu over the game or on the desktop. |

Change the keys in **Shortcuts**, and the style, position, size, and metrics in **Overlay**.

![Overlay preview with sample FPS, frame generation multiplier, and ANR cost in the upper-right corner](docs/overlay.webp)

The numbers come from ANR's logs. The FPS with frame generation is calculated: the real FPS times the multiplier. With frame generation alone, as in ANR 1.0, ANR reports the FPS only every 10 seconds.

## Fix a problem

The game's page tells you why ANR is not running, and which driver settings get in its way. If ANR is in the wrong folder or the game refuses it, the app repairs it after you close the game. In a game with an anti-cheat, it changes nothing until you select **Fix**.

The options in bold are under **OptiScaler** on the game's page. Turn them on only when you have the problem.

| Problem | What to do |
| --- | --- |
| DLSS is off | Turn on DLSS in the game's graphics settings. |
| The game does not offer DLSS | Turn on **Use the game's FSR**, then pick FSR in the game. |
| ANR needs DirectX 12 | Change the game to DirectX 12 or Vulkan. The page tells you how when it knows. |
| The game crashes on NVIDIA | Turn on **Keep the game's DLSS files**. |
| Generated frames show glitches on AMD | Turn on **Repair generated frames**. It can cause stutter. |
| An Unreal Engine game refuses DirectX 12 on Intel | Turn on **Fix the DirectX 12 error**. |
| The anti-cheat keeps ANR out | Uninstall ANR from this game. |

Still stuck? [Tell us about it](https://github.com/pendiego/anr-companion/issues/new).

## Updates and safety

- **Official files only:** ANR comes from [its own releases](https://github.com/apex-compute/ANR/releases), is checked against `SHA256SUMS.txt`, and goes in with the official scripts.
- **ANR updates:** They wait for the game to close and keep your settings. If one fails, the previous files come back.
- **App updates:** The app updates itself from [this repository](https://github.com/pendiego/anr-companion/releases). The new version runs after a restart. With the Flatpak, download the new one.
- **Error reports are optional:** They stay off until you turn on **Send error reports**, and the app works the same without them. [See what is sent, where it goes and how to read your own reports](docs/error-reports.md).
- **Your driver:** The app only reads its settings and never changes them.

You can turn off both kinds of automatic update in **Settings**.

## Contribute

No one person can test every card and every game, so your help matters, even without code. [One report](https://github.com/pendiego/anr-companion/issues/7) led to the fixes in both 0.1.1 and 0.1.3.

- **Report a problem:** [Open an issue](https://github.com/pendiego/anr-companion/issues/new), or use **Report a bug** in **Settings**. Tell us the game, what happened, and your card and driver, which **Settings** shows. A screenshot helps.
- **Share an idea:** Open an issue and tell us what is missing when you play.
- **Improve the text:** Everything the app says is in [`locales/app.yml`](locales/app.yml), in English and Portuguese. A correction there is a good first pull request. To bring a new language, open an issue first.
- **Write code:** Fork the repository, work in a branch, and open a pull request. For a large change, open an issue first. [`AGENTS.md`](AGENTS.md) has the commands, the rules, and the traps, for people too.

If the app is useful to you, a star helps other players find it.

### Build and test

You need Docker on Linux. The first run builds the image.

```sh
# Run the tests and render the screens to target/screens/
dev/run.sh cargo test --profile dev-fast

# Build target/x86_64-pc-windows-msvc/dev-fast/anr-companion.exe
dev/run.sh cargo xwin build --profile dev-fast --target x86_64-pc-windows-msvc

# Build the Linux downloads into target/linux/dist/
IMAGE=linux dev/run.sh dev/linux.sh
```

In the pull request, say what you tested, and on which card and system if you ran it outside the container.

## License

[MIT](LICENSE). The bundled Inter typeface uses the [SIL Open Font License](assets/fonts/LICENSE.txt).
