<p align="center">
  <img src="assets/impulso-tray.png" width="32" height="32" alt="">
</p>

# ANR Companion

Manage [Apex Neural Rendering (ANR)](https://apexcompute.com/neural-rendering) settings for each game, launch it, and check performance without leaving the game. ANR Companion runs alongside your game on Windows. The interface is available in English and Brazilian Portuguese.

**Independent project.** Apex Compute does not make or endorse ANR Companion. The app does not include ANR binaries.

> [!IMPORTANT]
> Use ANR Companion only with single-player or offline games. Select **Borderless Window** in the game's display settings so the overlay can appear.

![Games library with the Play button, feature switches, and frame generation settings for the selected game](docs/games.webp)

## Start a game

1. Run `anr-companion.exe`. To build it yourself, see [Build from source](#build-from-source).
2. Open **Games** and select a Steam game. If it is missing, choose **Add game** and select its folder.
3. If the game needs ANR, select **Install ANR**. Review the installation options before you continue.

   You can install **ANR 2.0** (the latest release: super resolution, ray reconstruction and frame generation) or **ANR 1.0** (the FG V.B20 beta: frame generation only, through OptiScaler, never updated automatically). To switch versions, uninstall ANR from the game first.
4. Choose the features you want for this game. Options include super resolution, ray reconstruction, frame generation, quality, recording, and OptiScaler settings.
5. Select **Play**. Steam games launch through Steam. For games you add manually, the app looks for an executable in the selected game directory.

To remove ANR from a game, use the uninstall control on that game's page.

### Check that ANR works in a game

ANR needs a game that runs on DirectX 12 or Vulkan. In other games it never loads. ANR Companion checks this for you:

- **Unity games:** the app reads the supported graphics APIs from the game's files, before you install anything.
- **Other games:** play for about a minute with ANR Companion open. The app sees which graphics API the game uses and remembers it. It skips games with an anti-cheat until ANR is in them.

The result appears on the game's page. If the game only needs a different setting, the page tells you which one. The overlay shows **ANR needs DirectX 12** when you play with the wrong graphics API.

## Use the overlay

| Default shortcut | Action |
| --- | --- |
| <kbd>F11</kbd> | Show or hide the overlay while the game has focus. |
| <kbd>Ctrl</kbd> + <kbd>F11</kbd> | Open the menu over the game or on the desktop. |

Change the key combinations under **Shortcuts**. To hide the overlay for one title, turn off **Overlay in this game** on its **Games** page.

![Overlay preview with sample FPS, frame generation multiplier, and ANR cost in the upper-right corner](docs/overlay.webp)

In **Overlay**, select **Pill** for a compact readout or **Card** for more detail. Choose the position, size, opacity, accent color, and metrics. The preview uses sample data, so you can adjust it before you launch a game.

Live metrics come from ANR logs. **Real FPS** measures the game's frame rate before frame generation. **Estimated FPS** includes generated frames. The card can also show the 1% low, ANR cost in milliseconds, input and output resolutions, and a frame-time graph.

### Menu and capture

The glass menu uses Steam artwork on the desktop. Over a game, it samples the game window only while the menu is open. This lets the menu appear in Sunshine, Parsec, and OBS. The performance overlay itself never captures the game.

### Windows tray

Double-click the **Impulso** icon to reopen ANR Companion. Right-click it to choose **Open ANR Companion**, **Show overlay**, or **Quit**. Enable **Start with Windows** in **Settings** to start directly in the tray.

## How ANR updates work

ANR Companion downloads the official [ANR release](https://github.com/apex-compute/ANR/releases) on demand. It checks the download against `SHA256SUMS.txt` and uses the official scripts to install or remove ANR.

The app checks for new ANR releases at startup and every six hours. It waits for the game to close before updating ANR and keeps your settings. If the update fails, it restores the previous files.

To control when each game receives an update, disable automatic updates in **Settings**. Use **Update** on the game's page instead.

## Build from source

The app uses Rust and GPUI. The commands below use Docker on Linux to build a standalone Windows x64 executable. The first run builds the development image from [`dev/Dockerfile`](dev/Dockerfile).

```sh
dev/run.sh cargo xwin build --profile dev-fast --target x86_64-pc-windows-msvc
```

Output: `target/x86_64-pc-windows-msvc/dev-fast/anr-companion.exe`. The executable includes the app icon. You do not need to copy the `assets` folder alongside it.

The repository includes compiled shaders. When you change the GPUI version, regenerate them once with `dev/shaders.sh` on Linux or `dev/shaders.ps1` on Windows.

### Tests and screenshots

```sh
# Run the logic tests and render the interface.
dev/run.sh cargo test --profile dev-fast

# Render only the English Games and Overlay screens at the default window size.
SCREENS=en-1200-games,en-1200-overlay dev/run.sh cargo test --profile dev-fast --test screens -- --exact screens
```

The renderer writes PNG files to `target/screens/`. The default desktop window is 1200 × 800. The screenshot tests also cover the minimum size of 880 × 600.

## Design and licensing

**Impulso** is the original mark for ANR Companion. The mint (`#62F5CD`) symbol appears in the title bar. The [tray icon](assets/impulso-tray.png) and [Windows icon](assets/impulso.ico) use a graphite (`#101820`) background for contrast. The [SVG master](assets/impulso.svg) is available for scaling.

See the [project license](LICENSE). The bundled Inter typeface uses the [SIL Open Font License](assets/fonts/LICENSE.txt).
