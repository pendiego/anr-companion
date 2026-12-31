# Spec: ANR Companion launch film

```text
GOAL:    a PC player sees what frame generation is, sees that this app puts it in a game they own, and opens the GitHub page
OUTPUT:  HyperFrames, 1920x1080, 60 fps (frame rate is the subject: 15 against 60 pictures a second is the real 4X)
TIME:    45 s, 2700 frames; 120 BPM, a beat is 30 frames, a bar is 2 s; music offset 24.0 s, drop at 8.0 s, breakdown at 40.0 s
LOOK:    two worlds. Dusk: the app's horizon.jpg in 3D (sun #FFC79C → #FFA295, sky #14203F → #A86A78, hills #24496A).
         White stage: flat #FFFFFF, ink #101820, the two brand colours. White type only over the dusk world.
         Inter SemiBold, the app's own font file: titles 104-168 px, tracking -4%; support lines Medium 40-48 px
OBJECTS: the glider, a white delta with two fins; the app window, filmed from the real app; the Impulso mark, from assets/impulso.svg
SHAPE:   the slash of the mark, slope 1:2. Frames, wipes and dividers all use it
MOTION:  arrive expo.out 30-48 frames; camera power3.inOut 36 frames; leave power3.in 12-24 frames; hits land on the beat
SOUND:   "Winter Breeze" (Mixkit). Click on real clicks, key on real keys, low hit on landings, one riser into 28.0 s
```

## Shots

| Seconds | Picture | Words | Sound | Out |
| --- | --- | --- | --- | --- |
| 0-2 | Glider at full speed | This is 60 FPS | music, quiet | time slows |
| 2-4 | Same shot at ¼ speed, one picture held for four frames | Slow it down, and it skips | | the frame shrinks into a slash |
| 4-6 | White stage: frame one, frame five, three empty slots | Nothing between two frames | whoosh | |
| 6-8 | Three frames land in the slots, one a beat | Apex Neural Rendering fills it in | three hits | zoom through the middle frame |
| 8-10 | The first shot again, four times the pictures | This is 240 FPS | drop | slash wipe |
| 10-12 | The app window rises | ANR Companion puts it in your games | whoosh | push in |
| 12-15.5 | Pick a game; the app answers "Compatible" | Pick a game / See if it works | click | |
| 15.5-19 | Install dialog, download, "ANR installed." | Install ANR, with the official scripts | clicks | the pane becomes the frame |
| 20-26 | Three switches; each opens on what it changes, split by the slash | Sharper image / Cleaner ray tracing / Smoother motion | click, whoosh | |
| 26-28 | Play is pressed and fills the frame | (the button) | riser | white |
| 28-34 | The ride. F11: the real overlay | See it in the game | low hit, key | |
| 34-38.4 | Ctrl + F11: the real menu, refracting the ride | Open it over the game | key | |
| 38.4-40 | Climb to the sun | Install, tune, monitor | | the sun burns white and fills the frame |
| 40-45 | White stage: the two pieces of the mark lock | ANR Companion, Free and open source, for Windows, the address | low hit, breakdown | |

## Facts

- Strings on screen come from `locales/app.yml` or say what the app does. Overlay numbers are the app's sample data, and the film says so.
- Play at ¼ speed: 60 FPS shows 15 pictures a second, 240 FPS shows 60. The film runs at 60, so both are literal.
- The game is ours and says "Simulated". The switches' before/after are illustrations and say so.
- The app is filmed by `footage/app.rs`. Only the download is replaced by a short wait.

BANNED: the generic list (dark void, glow, particles, glass cards of our own, everything centred, fade and slide up on everything, three cards in a row, docked logo), real game titles, a performance claim of our own, any hint that Apex Compute makes the app, the game's artwork behind the desktop window (being removed from the app).

QA: 0.0 title readable on a phone · 3.9/4.0 same picture · 5.5 three empty slots · 7.4 five frames · 9.0 · 11.5 · 14.6 "Compatible" · 18.8 toast · 21.3, 23.3, 25.3 split · 27.9 white · 31.5 overlay · 36.5 menu · 39.9 sun · 43 end card.
