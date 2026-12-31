<p align="center">
  <img src="assets/impulso-tile.svg" width="160" height="160" alt="ANR Companion logo">
</p>

<h1 align="center">ANR Companion</h1>

<p align="center">
  Install, tune, and monitor <a href="https://apexcompute.com/neural-rendering">Apex Neural Rendering (ANR)</a> for each of your games.<br>
  For Windows. In English and Brazilian Portuguese.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-FFFFFF?labelColor=101820" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows-FFFFFF?labelColor=101820" alt="Windows">
  <img src="https://img.shields.io/badge/built_with-Rust_%2B_GPUI-FFFFFF?labelColor=101820" alt="Built with Rust and GPUI">
</p>

<p align="center">
  <a href="#start-a-game">Get started</a> ·
  <a href="#use-the-overlay">Overlay</a> ·
  <a href="#how-anr-updates-work">Updates</a> ·
  <a href="#build-from-source">Build</a>
</p>

![Games library with the Play button, feature switches, and frame generation settings for the selected game](docs/games.webp)

> [!IMPORTANT]
> Use ANR Companion only with single-player or offline games. Select **Borderless Window** in the game's display settings so the overlay can appear.
>
> This is an independent project. Apex Compute does not make or endorse it, and the app does not include ANR binaries.

## Features

- **One library:** Steam games are listed for you. Add any other game by its folder.
- **One-click ANR:** install, update, and remove ANR with its official scripts. The app finds the right folder and the right package for you.
- **Per-game settings:** super resolution, ray reconstruction, frame generation, quality, recording, and OptiScaler.
- **Compatibility check:** know whether a game runs on an API that ANR supports, and why ANR is not running when it is not.
- **In-game overlay:** measured FPS, 1% low, ANR cost, and a frame-time graph that follows the game ten times a second.
- **Made for your card:** the load, temperature, and power of an NVIDIA, AMD, or Intel card, only the options that work on it, and a warning when a driver setting gets in the way of ANR.

## Start a game

The first time the app opens, a short animated tour shows what ANR does, how to install it, and how to use the overlay. Select **Skip** or press <kbd>Esc</kbd> to leave it. To see it again, use **Introduction** in **Settings**.

The app starts in English. Pick Portuguese, or the language of your system, on the first step of the tour or in **Settings**.

1. Download `anr-companion.exe` from the [latest release](https://github.com/pendiego/anr-companion/releases/latest) and run it. To build it yourself, see [Build from source](#build-from-source).
2. Open **Games** and select a Steam game. If it is missing, choose **Add game** and select its folder.
3. If the game needs ANR, select **Install ANR** and pick a version.
4. Choose the features you want for this game.
5. Select **Play**. Steam games launch through Steam. For games you add manually, the app looks for an executable in the selected game directory.

To remove ANR from a game, use the uninstall control on that game's page.

### Choose an ANR version

| | ANR 2.0 | ANR 1.0 |
| --- | --- | --- |
| Official release | Latest | FG V.B20 (beta) |
| Frame generation | Yes | Yes |
| Super resolution and ray reconstruction | Yes | No |
| Installs as | With OptiScaler | With OptiScaler |
| Automatic updates | Yes | No |

"ANR 1.0" and "ANR 2.0" are the names ANR Companion uses, not Apex release names. To switch versions, uninstall ANR from the game first.

### Check that ANR works in a game

ANR needs a game that runs on DirectX 12 or Vulkan. In other games it never loads. ANR Companion checks this for you:

- **Unity games:** the app reads the supported graphics APIs from the game's files, before you install anything.
- **Other games:** play for about a minute with ANR Companion open. The app sees which graphics API the game uses and remembers it. It skips games with an anti-cheat until ANR is in them.

The result appears on the game's page. If the game only needs a different setting, the page tells you which one. The overlay shows **ANR needs DirectX 12** when you play with the wrong graphics API.

### When ANR does not run

There is no graphics card to pick. ANR goes in with OptiScaler on NVIDIA, AMD, and Intel, because most games only accept an NGX library signed by NVIDIA and ignore ANR on its own. If the game already has your OptiScaler, only ANR is added to it.

While a game runs, ANR Companion looks at the libraries it loaded and tells you what is wrong:

| What the page says | What to do |
| --- | --- |
| DLSS is off | Turn on DLSS in the game's graphics settings. If the game does not offer it, see [Fix a problem on your card](#fix-a-problem-on-your-card). |
| The game does not accept ANR the way it is installed | Close the game. The app reinstalls ANR in another way and keeps your settings. |
| There is an ANR in a folder the game does not use | Close the game. The app moves ANR to the folder the game runs from. |
| The anti-cheat keeps it out | Uninstall ANR from this game. |

These repairs happen on their own while **automatic updates** are on. In a game with an anti-cheat, the app never changes anything by itself: use **Fix** on the game's page.

### Your graphics card

ANR Companion finds the graphics card by itself; **Settings** shows its name and driver. While a game runs, the **Card** overlay and the game's page show the card's load, temperature, and power. Options that cannot work on your card are hidden.

The game's page also warns you when a driver setting can make generated frames uneven:

| Card | Setting to turn off | Where the app reads it |
| --- | --- | --- |
| NVIDIA | **Smooth Motion** | NVML and NVAPI, for the game that runs |
| AMD | **AMD Fluid Motion Frames** and **Radeon Anti-Lag** | [ADLX](https://gpuopen.com/adlx/), global settings only |
| Intel | **FPS Limiter**; use **FPS limit** in this app instead | [IGCL](https://github.com/intel/drivers.gpu.control-library), for the game that runs |

Each vendor's driver installs its own library for this. The app only reads the settings and never changes them. A sensor that the driver does not offer, like the power of many laptops, is left out.

ANR needs at least a GeForce GTX 16 or RTX 20, an Intel Arc, or a Core Ultra. On an older card the app says so, and you can still install it.

### Fix a problem on your card

Turn these on only when something is wrong. They are under **OptiScaler** on the game's page:

| Option | Card | When to turn it on |
| --- | --- | --- |
| **Use the game's FSR** | All | The game does not offer DLSS. Then pick FSR in the game, and ANR takes its place. |
| **Keep the game's DLSS files** | NVIDIA | The game crashes. NVIDIA's driver can swap the game's DLSS files for newer ones. |
| **Repair generated frames** | AMD | Generated frames show glitches. It can cause stutter. |
| **Fix the DirectX 12 error** | Intel | An Unreal Engine game says that DirectX 12 is not supported. |

Two more settings make a difference on some cards:

- **FPS limit:** on NVIDIA and Intel, a limit a little below the FPS you get makes the controls respond faster. The limit counts generated frames too, like the main FPS in the overlay.
- **Super Resolution:** on a GeForce RTX 20, DLSS is much faster than ANR's upscaler. Turn it off to let DLSS upscale, and keep ANR for frame generation.

## Use the overlay

| Default shortcut | Action |
| --- | --- |
| <kbd>F11</kbd> | Show or hide the overlay while the game has focus. |
| <kbd>Ctrl</kbd> + <kbd>F11</kbd> | Open the menu over the game or on the desktop. |

Change the key combinations under **Shortcuts**. To hide the overlay for one title, turn off **Overlay in this game** on its **Games** page.

![Overlay preview with sample FPS, frame generation multiplier, and ANR cost in the upper-right corner](docs/overlay.webp)

In **Overlay**, select **Pill** for a compact readout or **Card** for more detail. Choose the position, size, opacity, accent color, and metrics. The preview uses sample data, so you can adjust it before you launch a game.

Live metrics come from ANR logs. The main number is the **FPS with FG**, which includes the generated frames. It is calculated: ANR does not log when generated frames appear on screen, so the app multiplies the real FPS by the frame generation multiplier. **Real FPS** is measured: it counts the frames the game draws, before frame generation, every half second. It is a smaller row on the card, and the main number while frame generation is off. The card can also show the 1% low, ANR cost in milliseconds, input and output resolutions, and a frame-time graph. These count real frames only. ANR reports the 1% low only while frame generation runs. Without it, the card shows the lowest FPS in the graph.

The graph gets a new point every tenth of a second and shows the last 20 seconds. The FPS stays up for half a second so that you can read it. Both need ANR's super resolution or ray reconstruction to be running. With only frame generation, as in ANR 1.0, ANR reports the FPS every 10 seconds. After you update ANR Companion, restart a game that was already open.

### Menu and capture

The glass menu uses a neutral studio backdrop on the desktop. Over a game, it samples the game window only while the menu is open. This lets the menu appear in Sunshine, Parsec, and OBS. The performance overlay itself never captures the game.

### Windows tray

Double-click the **Impulso** icon to reopen ANR Companion. Right-click it to choose **Open ANR Companion**, **Show overlay**, or **Quit**. Enable **Start with Windows** in **Settings** to start directly in the tray.

## How ANR updates work

ANR Companion downloads the official [ANR release](https://github.com/apex-compute/ANR/releases) on demand. It checks the download against `SHA256SUMS.txt` and uses the official scripts to install or remove ANR.

The app checks for new ANR releases at startup and every six hours. It waits for the game to close before updating ANR and keeps your settings. If the update fails, it restores the previous files.

To control when each game receives an update, disable automatic updates in **Settings**. Use **Update** on the game's page instead.

### App updates

ANR Companion also updates itself from [its own releases](https://github.com/pendiego/anr-companion/releases). It checks at startup and every six hours, verifies the download against `SHA256SUMS.txt`, and replaces its `.exe`. The new version runs from the next start, or right away with **Restart to update** in **Settings**. Keep the `.exe` in a folder your user can write to. Turn off **Update ANR Companion automatically** to decide when.

## Build from source

The app uses Rust and GPUI. The commands below use Docker on Linux to build a standalone Windows x64 executable. The first run builds the development image from [`dev/Dockerfile`](dev/Dockerfile).

```sh
dev/run.sh cargo xwin build --profile dev-fast --target x86_64-pc-windows-msvc
```

Output: `target/x86_64-pc-windows-msvc/dev-fast/anr-companion.exe`. The executable includes the app icon. You do not need to copy the `assets` folder alongside it.

The repository includes compiled shaders. When you change the GPUI version, regenerate them once with `dev/shaders.sh` on Linux or `dev/shaders.ps1` on Windows.

### Release

Write what changed for the user in `docs/releases/v<version>.md`, under **Added**, **Changed**, and **Fixed**, and the same in Portuguese in `v<version>.pt-BR.md`. Raise `version` in `Cargo.toml`, commit, push, and run `dev/release.sh`. It needs the [GitHub CLI](https://cli.github.com) and publishes `anr-companion.exe` with its checksum and the English notes. After it updates, the app shows the notes in the language of the user.

### Tests and screenshots

```sh
# Run the logic tests and render the interface.
dev/run.sh cargo test --profile dev-fast

# Render only the English Games and Overlay screens at the default window size.
SCREENS=en-1200-games,en-1200-overlay dev/run.sh cargo test --profile dev-fast --test screens -- --exact screens
```

The renderer writes PNG files to `target/screens/`. The default desktop window is 1200 × 800. The screenshot tests also cover the minimum size of 880 × 600.

## Design and licensing

**Impulso** is the original mark for ANR Companion. The white symbol appears in the title bar. The [tray icon](assets/impulso-tray.png) and [Windows icon](assets/impulso.ico) use a graphite (`#101820`) background for contrast. The [SVG master](assets/impulso.svg) is available for scaling.

See the [project license](LICENSE). The bundled Inter typeface uses the [SIL Open Font License](assets/fonts/LICENSE.txt).
