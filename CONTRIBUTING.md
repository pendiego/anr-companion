# Contribute

Bug reports, ideas, translations and code are all welcome. Small and unfinished pull requests too.

## Report a bug or share an idea

[Open an issue](https://github.com/pendiego/anr-companion/issues/new). For a bug, tell us the game, what happened, and your card and driver. A screenshot helps.

## Send a pull request

You don't need to open an issue first. For a large change, one can save you time: we may already be working on it, or have a reason not to do it.

Say two things in the pull request:

- What changed, and why.
- What you tested. "I didn't test it" is fine: we will.

AI tools are welcome. Just review the result yourself before you send it.

**We can do the rest before merging:** the Portuguese text, the release notes, the screenshots, the full tests and the style.

## Translate

The app's text is in [`locales/app.yml`](locales/app.yml). Correct anything that sounds wrong, or add a language: the texts alone are enough, and we can connect them to the app.

If you add a text and don't speak Portuguese, repeat the English in `pt-BR`.

## Build

You need Docker on Linux. This runs the logic tests, and the first run takes several minutes to set up:

```sh
dev/run.sh cargo test --profile dev-fast --test logic
```

[`AGENTS.md`](AGENTS.md) has the other commands and explains the code. Can't build it? Send the change anyway and say so.

## What we can't accept

These protect the people who use the app:

- Sending anything about the user without asking.
- Changing the graphics driver's settings.
- Changing a game with an anti-cheat unless the user asks.
- Adding ANR's files to the repository.
- Keys or personal data in the code.
