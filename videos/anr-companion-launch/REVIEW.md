# Review

**Storyline built:** A, Between two frames. Not built: B, Backlog night; C, Four to one (`STORYLINES.md`).

## Calls

- No voice, English text: it is the app's default language, and the film works muted.
- The game is ours, made from the app's own `horizon.jpg`. No real game titles.
- The app on screen is the real one at commit `6f65da8`, driven by `footage/app.rs`. Only the ANR download is replaced by a short wait.
- White stages instead of the sun colour, by request.

## Measured

- 45.0 s, 1920x1080, 60 fps, H.264 and AAC, 75 MB.
- The slow shot shows 15 new pictures a second and the "240 FPS" one shows 60: the 4X on screen is literal.
- Audio: -13.9 LUFS, true peak -1.0 dBTP, no clipping. Measured, not heard.
- `hyperframes check`: no errors, 32 of 32 contrast checks. Kept on purpose: the Ctrl key waits outside the frame, and "puts it in your games" is on screen 0.07 s under its reading floor.

## Weakest shot

The menu over the game (35 to 38 s): its text is small on a phone. With more time, push in on the four numbers.

## Sources

- Music: "Winter Breeze" by Arulo, https://assets.mixkit.co/music/207/207.mp3, saved as `assets/audio/winter-breeze.mp3`. Mixkit Stock Music Free License: web, social media and online ads are allowed; TV, radio, discs and video games are not. The file itself is not committed.
- Sound effects: Pixabay Content License, from the HyperFrames library.
- Inter: SIL Open Font License, `assets/fonts/LICENSE.txt`.

## Make it again

`footage/pc.sh world`, then `app`, `cut` and `film`. All of it renders on the Windows PC over SSH. To film a newer app, change `commit` in that file.
