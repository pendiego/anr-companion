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
  <a href="https://github.com/pendiego/anr-companion/releases"><b>Download</b></a> ·
  <a href="#get-started">Get started</a> ·
  <a href="#overlay">Overlay</a> ·
  <a href="#fix-a-problem">Fix a problem</a> ·
  <a href="#contribute">Contribute</a>
</p>

![Game library showing Cyberpunk 2077 running, Starfield ready to update, Forza Horizon 5 marked Unknown with a View details button, Elden Ring marked Not recommended and Disco Elysium marked Won’t work](docs/games.webp)

> [!IMPORTANT]
> Use ANR Companion only with single-player or offline games.
>
> This is an independent project. Apex Compute does not make or endorse it, and the app does not include ANR binaries.

## Features

- **One library:** Your Steam games are already there, each with the next thing to do: play, install, update or verify. On Linux, so are the ones from Heroic, Lutris and Bottles. Add any other game by its folder, and see what the app found in it first.
- **Covers:** The app uses the ones your launchers already have on your PC, and never downloads any. Choose your own with **Change cover** on the game's page.
- **One-click ANR:** Install, update, and remove ANR. The app finds the right folder and the right package.
- **Settings for each game:** Super resolution, ray reconstruction, frame generation, quality, and OptiScaler.
- **Multiplier:** With OptiScaler, the number you choose replaces the one the game asks for, after a restart of the
  game. Without it, the number is only a limit: set the game to the same value.
- **Compatibility and ban risk:** The game page shows whether ANR can work with the game’s graphics API and gives a separate recommendation about ban risk. **Likely** is an estimate based on the game files. The app checks local game files, available Steam data and a bundled anti-cheat list. These checks can miss things. For games with both single-player and online modes, use ANR offline only. If a game has anti-cheat protection or is online only, installation requires confirmation.
- **Installation warnings:** On older graphics cards, review the requirements on the game page before installing.
  If the game cannot run ANR, the installer warns you about a black screen.
- **NVIDIA Frame Generation:** On Windows with an RTX 40 or 50 series GPU, the app suggests trying the game’s own NVIDIA Frame Generation first when available. You can still install ANR.
- **Overlay:** A number, a pill or a card over the game, with FPS, 1% low, ANR cost and a live frame-time graph.
- **Menu in the game:** One key opens a panel at the side, to change the features, the multiplier and the overlay, or to record and capture frames, without leaving the game.
- **Controllers (Windows only):** [Use an Xbox or PlayStation controller](#use-a-controller) to open and navigate the in-game menu.
- **Made for your card:** Load, temperature, and power of NVIDIA, AMD, and Intel cards. Options that cannot work on your card are hidden.

## Get started

ANR needs a game with DirectX 12 or Vulkan, and one of these cards or a newer one: GeForce GTX 16 or RTX 20, Radeon RX 5000, Intel Arc or Core Ultra.

1. Download `anr-companion.exe` from the [releases page](https://github.com/pendiego/anr-companion/releases). Keep it in a folder you can write to, and run it.
2. In **Games**, select a game. The filters at the top show only the ones with ANR, or the ones without. If yours is missing, [add it](#add-a-game).
3. Select **Install ANR** and choose a version.
4. Turn on the features you want and select **Play**.

If the page does not know yet whether ANR works in a game, play it for a minute with the app open.

**ANR 2.0** is the latest official release. **ANR 1.0** is the last beta (FG V.B20): it only generates frames and gets no updates. These names come from this app, not from Apex. To switch, uninstall ANR from the game first.

On the game’s **Advanced** tab, you’ll find recording settings and, with OptiScaler, the FPS limit.
To launch the app in the background when you sign in, turn on **Start with the system** in **Settings**.

Closing the window leaves the app in the tray, where you can see the running game and open **Settings**.
On Windows, the tray menu follows your theme and shows your shortcuts.

To exit, select **Quit** in the tray or in **Settings**.

### Add a game

Select **Add game** and choose the folder where the game is installed. The app searches it, up to 9 levels down, and shows you what it found before adding anything:

| It looks for | Why |
| --- | --- |
| The game's `.exe` | ANR goes into its folder. Launchers and installers do not count. |
| `nvngx_dlss*.dll` and `sl.interposer.dll` | These are the DLSS files. ANR takes the place of DLSS, so without them it may not work. |

Choose the game's main folder, not just the one with the `.exe`. Unreal Engine games keep DLSS far from it, in `Engine/Plugins`.

When you play with the app open, it also sees which `.dll` files the game loads, and corrects the folder if the game runs from another one. It leaves games with an anti-cheat alone.

### On Linux

> [!NOTE]
> Linux support is new and **experimental**: so far it ran only on a virtual X11 screen, without a graphics card. It comes
> with 0.2.0. While that version is in testing, its files are a pre-release on the [releases page](https://github.com/pendiego/anr-companion/releases).
> Tell us [how it went](https://github.com/pendiego/anr-companion/issues).

For games that run through Proton or Wine. The library has your games from Steam, Heroic, Lutris and Bottles, also when the launcher is a Flatpak, and the Windows games you added to Steam yourself. **Play** starts each one in its own launcher. Download one of these from the [releases page](https://github.com/pendiego/anr-companion/releases):

| File | How to run it |
| --- | --- |
| `anr-companion-linux-x86_64.AppImage` | Make it executable and run it. |
| `anr-companion-linux-x86_64` | The same without the package. It needs `libxkbcommon` and `libxkbcommon-x11`. |
| `anr-companion-linux-x86_64.flatpak` | `flatpak install --user anr-companion-linux-x86_64.flatpak`. It runs outside the sandbox, to see your games. |

It needs X11 or Xwayland, and works on a Steam Deck in Desktop Mode only.

- **Proton must load ANR.** The app sets this up in the game's Wine prefix. A game you never started has none yet: start it once and close it, with the app open. For a Steam game, you can also copy the launch option its page shows, and ANR loads the first time already.
- **Play** on a game you added by its folder uses `umu-run`, or else `wine`.
- **No overlay** in games on Wine's Wayland driver or inside gamescope. The game's page tells you when that is the case, shows the live numbers, and has the setting that brings the overlay back on Wayland. Installing and settings work as usual.
- **GNOME** shows the tray icon only with the AppIndicator extension. Without it, start the app again to open the window, and use **Quit** in **Settings** to leave.
- **Add game** and **Change cover** need a file picker, which comes with your desktop. Without one, install `xdg-desktop-portal-gtk`.

## Overlay

Choose **Borderless Window** or **Windowed** in the game’s display settings to see the overlay.
In exclusive fullscreen, opening the menu may minimize the game. Choose **Borderless Window** to avoid this.

The overlay follows the game window as you move or resize it. The menu opens over the game window and closes
when you switch to another app. If the window is smaller than 880 × 600, the menu opens over the whole screen.

| Shortcut | Action |
| --- | --- |
| <kbd>F11</kbd> | Show or hide the overlay in the game. The app remembers when you hide it. |
| <kbd>Ctrl</kbd> + <kbd>F11</kbd> | Open the menu over the game or on the desktop. |
| <kbd>F6</kbd> | Start or stop a recording. |
| <kbd>F7</kbd> | Capture frames. |

The in-game menu opens as a side panel. Select **All settings** for the full menu.

Change the keys in **Shortcuts**. In **Overlay**, choose the position, size, metrics and style.
**Minimal** shows FPS or, if unavailable, ANR cost in milliseconds. **Pill** adds the multiplier, 1% low and ANR cost.
**Card** shows every metric you selected. If your selection leaves the pill or card empty, it shows the same number as Minimal.
**Hidden** hides the overlay until you change the style or press the overlay key.

![The Witcher 3 at sunset with the overlay in the upper right showing 150 FPS, 75 real FPS, 2X frame generation and 1.9 ms ANR cost](docs/overlay.webp)

The numbers come from ANR's logs. The FPS with frame generation is calculated: the real FPS times the multiplier. With frame generation alone, as in ANR 1.0, ANR reports the FPS only every 10 seconds.

### Adjust live

With ANR active, select **Adjust live** in the in-game panel to open the OptiScaler menu. Look for **Override DLSSG Ratio**.
Depending on the game, you can change the multiplier immediately, up to the limit in effect when the game started.
Feature and multiplier changes made in ANR Companion take effect after you restart the game.
The button requires OptiScaler and a menu shortcut. You can change the default key, **Insert**, in **Shortcuts**.

### Use a controller

On Windows, keep a game from your library in front. Hold the opening shortcut for half a second.

| Action | Xbox | PlayStation |
| --- | --- | --- |
| Open or close the panel | View + Menu | Create + Options (DualSense or DualSense Edge) or Share + Options (DualShock 4) |
| Move | D-pad or left stick | D-pad or left stick |
| Select | A | ✕ |
| Close | B | ○ |
| Move between controls | LB / RB | L1 / R1 |

Use the keyboard for text and shortcut entry.
Some games still respond to the controller while the menu is open.
Turn controller support on or off in **Shortcuts**. If you turn it off using the controller, it stays active until you close the menu.
Controller navigation is not available on Linux yet.

## Fix a problem

The game's page tells you why ANR is not running, and which driver settings get in its way. If ANR is in the wrong folder or the game refuses it, the app repairs it after you close the game. In a game with an anti-cheat, or one only played online, it changes nothing until you select **Fix**.

The options in bold are in the **OptiScaler** tab of the game's page. Turn them on only when you have the problem.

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
- **ANR updates:** They wait for the game to close and keep your settings. In a game with an anti-cheat, or one only played online, nothing is updated until you select **Update**. If one fails, the previous files come back.
- **App updates:** The app updates itself from [this repository](https://github.com/pendiego/anr-companion/releases). The new version runs after a restart. With the Flatpak, download the new one.
- **Error reports are optional:** They stay off until you turn on **Send error reports**, and the app works the same without them. [See what is sent, where it goes and how to read your own reports](docs/error-reports.md).
- **Your driver:** The app only reads its settings and never changes them.

You can turn off both kinds of automatic update in **Settings**.

Follow [@pendieg0 on X](https://x.com/pendieg0) for ANR Companion news.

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
