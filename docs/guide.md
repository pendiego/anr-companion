# ANR Companion guide

How to use each part of the app. To install it, start with [Get started](../README.md#get-started).

- [Your library](#your-library) · [Add a game](#add-a-game)
- [Compatibility and ban risk](#compatibility-and-ban-risk)
- [Install and set up ANR](#install-and-set-up-anr)
- [Overlay](#overlay) · [Menu in the game](#menu-in-the-game) · [Adjust live](#adjust-live) · [Use a controller](#use-a-controller)
- [Tray and startup](#tray-and-startup)
- [Linux (experimental)](#linux-experimental)
- [Fix a problem](#fix-a-problem)
- [Updates and safety](#updates-and-safety)

## Your library

**Games** lists your Steam games and, on Linux, also the ones from Heroic, Lutris and Bottles. Each one shows the next thing to do: play, install, update or verify. The filters at the top show only the games with ANR, or the ones without.

The covers are the ones your launchers already have on your PC. The app never downloads any. To use your own, select **Change cover** on the game's page.

### Add a game

Select **Add game** and choose the game's main folder, not just the one with the `.exe`: Unreal Engine games keep DLSS far from it, in `Engine/Plugins`. The app searches up to 9 levels down and shows what it found before adding anything:

| It looks for | Why |
| --- | --- |
| The game's `.exe` | ANR goes into its folder. Launchers and installers do not count. |
| `nvngx_dlss*.dll` and `sl.interposer.dll` | These are the DLSS files. ANR takes the place of DLSS, so without them it may not work. |

When you play with the app open, it also sees which `.dll` files the game loads, and corrects the folder if the game runs from another one. It leaves games with an anti-cheat alone.

## Compatibility and ban risk

Use ANR only in single-player or offline games. If a game has both single-player and online modes, use ANR offline only.

The game's page shows whether ANR can work with the game's graphics API and, separately, a recommendation about the risk of a ban. **Likely** is an estimate based on the game files.

The app checks the game's files, available Steam data and a bundled anti-cheat list. **These checks can miss things.** If a game has anti-cheat protection or is online only, the app asks you to confirm before it installs ANR.

If the page does not know yet whether ANR works in a game, play it for a minute with the app open.

## Install and set up ANR

Select **Install ANR** on the game's page and choose a version. The app finds the right folder and the right package.

- **ANR 2.0** is the latest official release.
- **ANR 1.0** is the last beta (FG V.B20). It only generates frames and gets no updates.

These names come from this app, not from Apex. To switch, uninstall ANR from the game first.

Before you install:

- **Older graphics cards:** Review the requirements on the game's page.
- **Black screen:** If the game cannot run ANR, the installer warns you about this.
- **RTX 40 or 50 series on Windows:** The app suggests trying the game's own NVIDIA Frame Generation first, when available. You can still install ANR.

On the game's page you can then change super resolution, ray reconstruction, frame generation, quality and OptiScaler. Options that cannot work on your card are hidden.

- **Multiplier:** With OptiScaler, the number you choose replaces the one the game asks for, after you restart the game. Without it, the number is only a limit: set the game to the same value.
- **Advanced:** This tab has the recording settings and, with OptiScaler, the FPS limit.

## Overlay

Choose **Borderless Window** or **Windowed** in the game's display settings to see the overlay. It follows the game window as you move or resize it.

In **Overlay**, choose the position, size, metrics and style:

| Style | What it shows |
| --- | --- |
| **Minimal** | FPS or, if unavailable, ANR cost in milliseconds. |
| **Pill** | FPS, the multiplier, 1% low and ANR cost. |
| **Card** | Every metric you selected. Only this style has the frame-time graph and your card's load, temperature and power. |
| **Hidden** | Nothing, until you change the style or press the overlay key. |

If your selection leaves the pill or card empty, it shows the same number as Minimal.

The numbers come from ANR's logs. The FPS with frame generation is calculated: the real FPS times the multiplier. With frame generation alone, as in ANR 1.0, ANR reports the FPS only every 10 seconds.

## Menu in the game

| Shortcut | Action |
| --- | --- |
| <kbd>F11</kbd> | Show or hide the overlay in the game. The app remembers when you hide it. |
| <kbd>Ctrl</kbd> + <kbd>F11</kbd> | Open the menu over the game or on the desktop. |
| <kbd>F6</kbd> | Start or stop a recording. |
| <kbd>F7</kbd> | Capture frames. |

Change the keys in **Shortcuts**.

The menu opens as a side panel, where you can change the features, the multiplier and the overlay, or record and capture frames. Select **All settings** for the full menu. It closes when you switch to another app. If the game window is smaller than 880 × 600, it opens over the whole screen.

In exclusive fullscreen, opening the menu may minimize the game. Choose **Borderless Window** to avoid this.

### Adjust live

Feature and multiplier changes made in ANR Companion take effect after you restart the game. Depending on the game, the OptiScaler menu can change the multiplier immediately, up to the limit in effect when the game started.

With ANR active, select **Adjust live** in the panel to open that menu, and look for **Override DLSSG Ratio**. The button requires OptiScaler and a menu shortcut. You can change the default key, **Insert**, in **Shortcuts**.

### Use a controller

On Windows, keep a game from your library in front and hold the opening shortcut for half a second.

| Action | Xbox | PlayStation |
| --- | --- | --- |
| Open or close the panel | View + Menu | Create + Options (DualSense or DualSense Edge) or Share + Options (DualShock 4) |
| Move | D-pad or left stick | D-pad or left stick |
| Select | A | ✕ |
| Close | B | ○ |
| Move between controls | LB / RB | L1 / R1 |

- Use the keyboard for text and shortcut entry.
- Some games still respond to the controller while the menu is open.
- Turn controller support on or off in **Shortcuts**. If you turn it off using the controller, it stays active until you close the menu.
- Controller navigation is not available on Linux yet.

## Tray and startup

Closing the window leaves the app in the tray, where you can see the running game and open **Settings**. On Windows, the tray menu follows your theme and shows your shortcuts. To exit, select **Quit** in the tray or in **Settings**.

To launch the app in the background when you sign in, turn on **Start with the system** in **Settings**.

## Linux (experimental)

> [!NOTE]
> Linux support is new and **experimental**: so far it ran only on a virtual X11 screen, without a graphics card.
> Tell us [how it went](https://github.com/pendiego/anr-companion/issues).

It needs X11 or Xwayland, and works on a Steam Deck in Desktop Mode only. Download one of these from the [releases page](https://github.com/pendiego/anr-companion/releases):

| File | How to run it |
| --- | --- |
| `anr-companion-linux-x86_64.AppImage` | Make it executable and run it. |
| `anr-companion-linux-x86_64` | The same without the package. It needs `libxkbcommon` and `libxkbcommon-x11`. |
| `anr-companion-linux-x86_64.flatpak` | `flatpak install --user anr-companion-linux-x86_64.flatpak`. It runs outside the sandbox, to see your games. |

It works with games that run through Proton or Wine. The library also finds them when the launcher is a Flatpak, and has the Windows games you added to Steam yourself.

- **Proton must load ANR.** The app sets this up in the game's Wine prefix. A game you never started has none yet: start it once and close it, with the app open. For a Steam game, you can instead copy the launch option its page shows, and ANR loads the first time already.
- **Play** starts each game in its own launcher. A game you added by its folder uses `umu-run`, or else `wine`.
- **No overlay** in games on Wine's Wayland driver or inside gamescope. The game's page tells you when that is the case, shows the live numbers, and has the setting that brings the overlay back on Wayland. Installing and settings work as usual.
- **GNOME** shows the tray icon only with the AppIndicator extension. Without it, start the app again to open the window, and use **Quit** in **Settings** to leave.
- **Add game** and **Change cover** need a file picker, which comes with your desktop. Without one, install `xdg-desktop-portal-gtk`.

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

Still stuck? [Open an issue](https://github.com/pendiego/anr-companion/issues/new), or use **Report a bug** in **Settings**. Tell us the game, what happened, and your card and driver, which **Settings** shows. A screenshot helps.

## Updates and safety

- **Official files only:** ANR comes from [its own releases](https://github.com/apex-compute/ANR/releases), is checked against `SHA256SUMS.txt`, and goes in with the official scripts. ANR Companion does not include ANR's files.
- **ANR updates:** They wait for the game to close and keep your settings. In a game with an anti-cheat, or one only played online, nothing is updated until you select **Update**. If an update fails, the previous files come back.
- **App updates:** The app updates itself from [this repository](https://github.com/pendiego/anr-companion/releases). The new version runs after a restart. With the Flatpak, download the new one.
- **Error reports are optional:** They stay off until you turn on **Send error reports**, and the app works the same without them. [See what is sent, where it goes and how to read your own reports](error-reports.md).
- **Your driver:** The app only reads its settings and never changes them.

You can turn off both kinds of automatic update in **Settings**.
