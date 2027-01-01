# Error reports

**They are optional.** They stay off until you turn them on, and every part of the app works the same without them.

They exist because most problems never reach the developer: the app fails on one card or one system, and nobody knows.

## What is in a report

| What | Example |
| --- | --- |
| The error | `install: folder not found: <path>` |
| For a crash, the line of the app's code | `src/state.rs:120` |
| The app's version | `0.2.0` |
| Your system, by name only | `windows` or `linux` |
| Your graphics card and its driver | `GeForce RTX 4070 (32.0.15.6094)` |
| The time, and a random number for the report | |

## What is not in it

Your name, your computer's name, your folders, your games, your files, or what you do in the app.

An error can mention a folder or a game, so the app cuts those out before the report leaves your PC. That is why the example says `<path>`.

Any service you connect to sees your internet address. The app puts a blank one in the report, and that is the one that is stored.

## When one is sent

Only when the app itself crashes, or fails to install, update or remove ANR, to update itself, to open a window or to look for running games. The same error goes once each time you run the app, and never more than 20 in all. Errors from before you turned this on are not sent, and neither are crashes of a game.

## Where it goes

To [Sentry](https://sentry.io), a service that collects errors, on servers in the United States, over an encrypted connection. The developer of this app reads them there to fix the app. Sentry deletes each one after 90 days at most.

## See what was sent

The app first writes each report, word for word, to `error-reports.log` on your PC, and only then sends it. Open it with the button below this text in the app, or here:

- **Windows:** `%LOCALAPPDATA%\ANR Companion\error-reports.log`
- **Linux:** `~/.local/share/ANR Companion/error-reports.log`

You can delete the file whenever you want. If you never did and it is not there, nothing was sent.

## Turn it on or off

In **Settings**, use **Send error reports**. When you turn it off, nothing more is sent from that moment.

**Report a bug**, also in Settings, is another thing: it opens a public page on GitHub, where you write the report yourself.
