<p align="center">
  <img src="assets/impulso-tile.svg" width="160" height="160" alt="ANR Companion logo">
</p>

<h1 align="center">ANR Companion</h1>

<p align="center">
  Install, tune, and monitor <a href="https://apexcompute.com/neural-rendering">Apex Neural Rendering (ANR)</a> for each of your games.<br>
  For Windows and <a href="#linux-experimental">Linux (experimental)</a>. In English and Brazilian Portuguese.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-FFFFFF?labelColor=101820" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows_%7C_Linux_(experimental)-FFFFFF?labelColor=101820" alt="Windows and Linux (experimental)">
  <img src="https://img.shields.io/badge/built_with-Rust_%2B_GPUI-FFFFFF?labelColor=101820" alt="Built with Rust and GPUI">
</p>

<p align="center">
  <a href="https://github.com/pendiego/anr-companion/releases"><b>Download</b></a> ·
  <a href="docs/guide.md">Guide</a> ·
  <a href="https://github.com/pendiego/anr-companion/issues/new">Report a problem</a>
</p>

![Game library with covers: The Witcher 3 ready to play with ANR, others marked Use caution, Not recommended or No DLSS](docs/games.webp)

> [!IMPORTANT]
> Use ANR Companion only with single-player or offline games.<br>
> Independent project, not made or endorsed by Apex Compute.

## Features

- **One library:** Your Steam games are already there. Add any other.
- **One-click ANR:** Install, update and remove it.
- **Compatibility and ban risk:** See what to expect before you install.
- **Settings for each game:** Super resolution, ray reconstruction, frame generation and quality.
- **Overlay:** FPS, 1% low, ANR cost and a frame-time graph over the game.
- **Menu in the game:** Change settings, record and capture frames while you play.
- **Your graphics card:** Load, temperature and power on NVIDIA, AMD and Intel.

## Get started

You need a game with DirectX 12 or Vulkan, and one of these cards or newer: GeForce GTX 16 or RTX 20, Radeon RX 5000, Intel Arc or Core Ultra.

1. Download `anr-companion.exe` from the [releases page](https://github.com/pendiego/anr-companion/releases) and run it from a folder you can write to.
2. In **Games**, select a game or [add yours](docs/guide.md#add-a-game).
3. Select **Install ANR** and choose a version.
4. Turn on the features you want and select **Play**.

## In the game

The overlay shows your FPS and what ANR costs while you play. Set the game to **Borderless Window** or **Windowed** to see it.

![The Witcher 3 with the overlay showing 150 FPS, 2X frame generation and 1.9 ms ANR cost](docs/overlay.webp)

| Shortcut | Action |
| --- | --- |
| <kbd>F11</kbd> | Show or hide the overlay |
| <kbd>Ctrl</kbd> + <kbd>F11</kbd> | Open the menu |
| <kbd>F6</kbd> | Start or stop a recording |
| <kbd>F7</kbd> | Capture frames |

On Windows, an [Xbox or PlayStation controller](docs/guide.md#use-a-controller) also opens and navigates the menu.

## Linux (experimental)

For Proton and Wine games. So far it ran only on a virtual X11 screen, without a graphics card. See [how to install it and its limits](docs/guide.md#linux-experimental).

## Privacy and safety

ANR comes from its official releases, and the app checks each download. The app never changes your graphics driver's settings. Error reports are off until you turn them on: [see what they contain](docs/error-reports.md).

## Contribute

[Open an issue](https://github.com/pendiego/anr-companion/issues/new) with the game, what happened, and your card and driver. Ideas are welcome too.

The app's text is in [`locales/app.yml`](locales/app.yml). For code, you need Docker on Linux: [`AGENTS.md`](AGENTS.md) has the commands and rules. Open an issue before a large change or a new language, and say what you tested in the pull request.

Follow [@pendieg0 on X](https://x.com/pendieg0) for news.

## License

[MIT](LICENSE). The bundled Inter typeface uses the [SIL Open Font License](assets/fonts/LICENSE.txt).
