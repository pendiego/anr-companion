# ANR Companion launch sting: the prompt

Every input below is already answered from this repository. Ask only what the `<start>` block says to ask.

<inputs>
- Product: **ANR Companion**, a Windows app. Pill next to the name: "for Windows".
- Logo: **Impulso**, `assets/impulso.svg`. Dark (#101820) on light discs, white on the graphite tile and in the taskbar. Never use the Apex logo.
- Brand colours: graphite #101820 and white. The brand has no accent colour, so the blues come from the default palette below.
- Typed line: "My favorite game on Steam", in the app's own "Search games" box. The app has no AI prompt, so the film does not show one. No invented or third-party game titles.
- Answer page: breadcrumb "Library › Compatible", title "My favorite game on Steam", body "The app checks if your game works with Apex Neural Rendering (ANR). **This game is compatible:** it uses DirectX 12 or Vulkan. Install ANR, then select Play."
- Card over the page: "See the result in the game" / "Overlay preview · sample data".
- Stacked cards: "Frames" (pill "Frame Generation") and "Upscale" (pill "Super Resolution").
- Copy rule: every word on screen either is a string from the app (`locales/app.yml`) or says what the app does.
- Art: `assets/horizon.jpg`, remapped by luminance to blues, because its orange sun and violet sky are banned colours.
- Music: Mixkit "Rising Forest" by Diego Nava, https://assets.mixkit.co/music/471/471.mp3. It is already 124.00 BPM, so do not stretch it. Its drop is at 46.468 s. Stock Music Free License: use it in the film, do not commit the file.
- Language: English, the app's default.
</inputs>

<direction>
A 12 second square product sting, 1080x1080, frame numbers at 29.97 fps (f0–f359), master rendered at 59.94 fps. Apple-keynote feel: soft, white, bright blue, glassy. The real app is dark glass; the film uses a light version of the same glass. The camera never cuts on a still frame: every shot enters already moving (exponential ease-out, 12–19% of the remaining distance per frame) and leaves on an accelerating move or a blur ramp. Blur follows speed and direction on every move.

Palette: page #FDFDFB, haze #B7CFEB, ice #E6F0FA, deep blue #294376 → #769CC2 sky gradient, graphite #101820 for the mark, icon and taskbar, accent blues #2F6BFF / #3CC8F0 / mint #4ED6A0, white. Type: Inter (400/500/600 from `assets/fonts`, 700 from `promo/Inter-Bold.ttf`). No purple, violet, magenta or orange anywhere, including inside the art.

Story: the product header rises out of a blue haze inside a light app window → a cursor glides in, turns to face where it's going, grows on hover and clicks the logo → hard cut on the music drop to the app icon with four squares orbiting into a cross → the icon collapses into the Windows system tray → the cursor clicks the tray icon, a frosted glass "Search games" box springs out and the search types → whip-tilt up, past the monitor's bottom edge and through a light-blue flash, into the game's page scrolling into place → a card with the in-game overlay rises over it → blur-dissolve to two stacked cards with giant frosted-glass titles → blur-dissolve to the lone logo disc → hard cut to a black end card with a glowing wordmark.

Banned: crossfades, frozen frames (except one hold in S7), stock UI kits, glows on UI text, Math.random, anything that looks like a template. Also banned: features the app does not have, performance figures that are not the app's own sample data, and any hint that Apex Compute makes or endorses the app.
</direction>

<structure>
Coordinates are px on the 1080 stage. Music beat k = 0.048 + 0.4838·k s (124 BPM, one beat = 14.5 frames). The three hard cuts f72, f101, f159 land 2 frames before a beat: keep these exact frames.

**S1 f0–71, header + window + click.** Haze #B7CFEB fading to #FDFDFB by f28; keep a blue floor glow #DBEEFD at the bottom. Header on one line: logo disc ⌀132 (#FBFCFE, 1px rim #E8E8EA, dark mark), "ANR Companion" (Inter 500), a dark capsule pill "for Windows" (#2F2E2F, white text). The lockup spans x474–1063. Its centre line rises y932 (f0) → 776 (f2) → 683 (f5) → 608 (f10) → 546 (f24) → 536 (f37), then drifts 1 px/frame. The name appears at f2 blurred; the pill at f4–5 heavily blurred, sliding 15 px left as it sharpens. A light window (radius 93, fill #FCFDFF, top band #F1F6FF, blue inner floor glow) fades in around it: opacity 0 to f14, 0.53 f15, 0.7 f19, 1.0 f24; top-left corner (408,405), runs off the right and bottom. Inside: a "Search games" pill in the top band, a left icon column (gamepad "Games" at (537,739), faded layers "Overlay" at (537,900)), and a game card from (764,700) off-frame with the blue landscape, "Your library" and "4 games · 3 with ANR". Cursor (black arrow, white outline, 32x39) appears f27 at (891,393), glides left decelerating to (770,383) f44, rotates to point down-left f47–51 as it dives, lands on the disc's lower right (629,564) f56 → (587,546) f59 → (555,531) f71; grows ×1.55 on hover from f56. A soft ice ring (#D5F3FF → #F7FEFF, outer ⌀174) lights around the disc from f53. Camera zooms about (540,540): 1.0 f46 → 1.2 f60 ease-in-out, holds f61, then accelerates out to 1.04 at f71 while the cursor presses (shrinks 15% f69–71).

**S2 f72–100, icon + orbit.** Graphite squircle app icon (#34465C → #101820, white mark), 276 px at f72 shrinking ease-out to 178 px by f86, radius 28% of width, on a grey halo disc #E9E9E7 growing ⌀240 (f75) → 326 (f86). Four 92 px squares (radius 26) spin in counter-clockwise, decelerating, and lock into a cross at orbit radius 216 by f86: white (1px #E3E8EF edge + faint shadow) left, #2F6BFF top, #3CC8F0 right, #4ED6A0 bottom. f88–100: the icon shrinks accelerating to 40 px, the squares slide into a row on its right (white slips behind the icon) and become the tray dots of S3, blur ramps 0.3 → 6 px.

**S3 f101–158, taskbar + search box.** Windows keeps its taskbar at the bottom of the screen, so this shot is the Mac menu-bar layout mirrored top to bottom. Wallpaper above: the blue sky gradient with thin white line art (one big circle, two horizontal lines, one vertical, a four-point sparkle at a crossing, soft teal glow top-right). Graphite taskbar y542–603. Black monitor bezel y604–655, highlight #686866 on its lower edge, soft shadow under it. White page below. Taskbar in white: three app icons at the left, tray chevron, the product mark in a hover slot at x531–584, three ⌀36 dots #2F6BFF / #3CC8F0 / #4ED6A0 at x612, 661, 709, Wi-Fi, volume, battery, a two-line clock. Enters blurred 3 px, settling by f110. Cursor drops in from above (f102), sits on the mark, presses f113–117, then slides down onto the white page. Camera pans content right +125 px f115–130 (fastest f118–120). A frosted glass box (white-blue glass over the sky, bright top rim, radius 60) springs up from behind the taskbar at f116: width peaks 744 at f126 and settles 726x228 by f138 at x196–922, y284–512. A search icon, then the typed line from f121 (first legible "My fa") to f150 (complete), about 1 char/frame with a 1-frame rest every 2–3 chars; caret always on. Three white outline icons along the bottom (folder, layers, gear); send button #2F6BFF ⌀51 with a white up arrow. From f136 the whole scene drifts up, accelerating into a whip-tilt (f158 moving 25 px/frame, vertical blur 7 px) while the frame tints #E6F4FE over f154–158. The box stays sharp until f150.

**S4 f159–186, game page.** Breadcrumb, title 64 px, body: text column x120, 47 px Inter 400 grey #BCBCBA, line pitch 58, the key phrase in black 600. It arrives smeared and 420 px low, scrolls up with offsets 420, 315, 210, 170, 140, 116, 96, 81 (f166) … 14 (f175) … 0 (f180), then creeps −6 px by f186. Vertical blur 24 px (f159) → 1.5 (f165) → 0. Flash #E2F4FE fading to #FDFDFB by f165. A cursor pointing straight up rides the scroll and stops under the key phrase ((450,591) at f180), then drifts right.

**S5 f187–214, card.** A white card (x203–878, runs off the bottom) rises over the page and over the cursor: cover image 627x536 inset 24 px, radius 64, a light grabber bar at its top centre, caption semibold 38 px black, sub-caption grey 23 px. On the cover, the app's real overlay card at the right with its real sample data (240 estimated FPS, 4X, 60 real FPS, 45 1% low, 5.5 ms, 1440p → 2160p) and a running frame-time line. The card starts below the frame at f185. Cover top y642 (f187) → 456 (f191) → 395 (f196) → 369 (f200) → 348 (f205), then keeps drifting up. Card blur 3.8 px at f189, sharp by f201; the page behind blurs to 2.5 px. Exit f207–214: card shrinks 5% and rises while the whole frame blurs 1 → 7 px; cut at the blur peak.

**S6 f215–244, two cards.** White page, two stacked cards 538x348 (radius 57, gap 36) centred on x540, top card settling at y168 by f230, bottom at y552. Each: cover art with no text in it, a frosted pill top-left, a frosted round "•••" top-right, and a huge bold title along the bottom edge made of frosted glass (a blurred, lightened copy of the image clipped to the letters, cut off by the card's bottom edge). The art explains the feature: "Frames" shows two solid moons with three ghost moons between them; "Upscale" shows a pixelated landscape wiped into a sharp one. Both enter blurred 12 px and are sharp by f224; the top card enters 8% large and rises from y264; the bottom card rises from y927, staggered behind it. They drift up 3 px/frame f230–238, then accelerate up and blur out into the cut.

**S7 f245–300, logo disc.** Page #FDFDFB, disc ⌀168 #F6F6F6 with the dark mark, rises into the centre (top y569 f245 → 491 f250 → 468 f255 → 456 f269) with a vertical smear on the cut frame, holds still f269–287 (the only frozen stretch), then shrinks accelerating to ⌀123 at f300.

**S8 f301–359, end card.** Black radial background (#020204 corners, #272729 around the word), "ANR Companion" in Inter 600, white #F3F3F5 with a tight glow plus a wide soft halo, centred (540,540). Word width: 1650 px f301 (horizontally smeared, zoom streaks) → 1350 f302 → 1110 f303 → 1049 f304 → 734 f309 → 678 f311 → 563 f320 → 516 f342 → 492 f350, then collapses ease-in: 450 f355 → 267 f359 with blur rising to 3.5 px. The film ends mid-collapse.
</structure>

<build>
1. `promo/index.html`: one page, 1080x1080, drawn by `seek(f)` as a pure function of the frame number. No CSS transitions, no timers, no Math.random. Shots register as `{f0, f1, render(localFrame)}`. `index.html#86` shows one frame.
2. Every value is continuous in the frame number (the 59.94 master renders half frames): keyframe tables `kf(frame, [[f, value], ...], ease)`, by default a monotone cubic, so sparse tables have no kinks. No Math.floor on motion.
3. Blur: CSS filter blur for round blur, SVG feGaussianBlur with separate x/y stdDeviation for directional smears. Zoom smear on the end card = 24 scaled, faded copies of the word. Frosted glass = a blurred, lightened copy of what's behind, clipped to the shape.
4. Cursor: one SVG arrow (black fill, white outline, soft shadow; the shape Windows ships as its black scheme) with rotation and scale, reused in S1, S3, S4.
5. `promo/audio.py`, no voice, exactly 12.075 s: soft intro, the drop at 2.467 s (beat 5, the f72 cut leads it by 2 frames). Synthesized SFX: soft impact 0.10 s; whooshes peaking at the cuts 2.402, 3.370, 5.305, 10.043 s; transition hits exactly on 6.240 s and 8.175 s; clicks at 2.33 and 3.83 s; very quiet key ticks every ~32 ms over 4.04–5.00 s; a soft shimmer at 10.05 s. Master to −14 LUFS, true peak at or below −1 dBTP, no fade except the last 60 ms.
6. `promo/render.mjs`: Playwright, one screenshot per frame at 2x scaled down to 1080, fonts loaded first, H.264 yuv420p at 60000/1001, audio muxed. It fails if any frame outside S7 f269–287 repeats the one before it.

```sh
bun promo/render.mjs 40 86 150 230   # stills, target/promo/stills/
python3 promo/audio.py               # target/promo/sound.wav
bun promo/render.mjs film            # target/promo/anr-companion-sting.mp4
```
</build>

<gotchas>
- Measure text only after the fonts load. "ANR Companion" is long: keep the disc at ⌀132 and scale the name and pill together to end at x1063.
- A white orbit square vanishes on the white page without a 1px edge and a faint shadow.
- Don't put images with their own text inside the S6 cards, or the glass title doubles up.
- A black cursor disappears on the black bezel: move it onto the white page after the click.
- Keep the cut frames exact even where they don't sit on a beat. Nothing freezes except S7 f269–287.
- Heavy blur tables can wipe a shape out completely: if a frame looks empty, lower the blur until the shape still reads.
- The end card scales the word from its own centre, not from the top of its box.
</gotchas>

<start>
Do not ask for inputs. Show 4 stills (f40 header in the window, f86 icon cross, f150 finished search, f230 the two cards), then ask one question: render the full film, or change something first?
</start>
