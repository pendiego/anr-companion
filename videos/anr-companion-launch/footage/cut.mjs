// node footage/cut.mjs [name …]   turns the rendered frames into the clips in assets/video and assets/frames
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const frames = process.env.FRAMES ?? `${homedir()}/.cache/anr-film/frames`;
const film = process.env.FILM ?? `${frames}/../app/target/film`;
const video = `${root}/assets/video`, stills = `${root}/assets/frames`;
[video, stills].forEach((dir) => mkdirSync(dir, { recursive: true }));
const pad = (n) => String(n).padStart(5, "0");
const ffmpeg = (...args) => execFileSync("ffmpeg", ["-y", "-v", "error", ...args], { stdio: "inherit" });

/// Encodes `files` in this order, one per frame at 60 fps.
function clip(name, files, size = "iw:ih") {
  const dir = `${frames}/cut-${name}`;
  rmSync(dir, { recursive: true, force: true }); mkdirSync(dir, { recursive: true });
  files.forEach((file, i) => copyFileSync(file, `${dir}/${pad(i)}.jpg`));
  ffmpeg("-framerate", "60", "-i", `${dir}/%05d.jpg`,
    "-vf", `scale=${size}:flags=lanczos:in_range=full:in_color_matrix=bt601:out_range=tv:out_color_matrix=bt709,format=yuv420p`,
    "-c:v", "libx264", "-crf", "11", "-preset", "medium", "-g", "30", "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", "tv", `${video}/${name}.mp4`);
  rmSync(dir, { recursive: true });
  console.log(name, files.length, "frames");
}
const range = (from, to, step = 1) => Array.from({ length: Math.ceil((to - from) / step) }, (_, i) => from + i * step);
const world = (name, list) => list.map((f) => `${frames}/${name}/${pad(f)}.jpg`);

/// Seconds of game at `t` seconds of film: real speed, then a quarter of it from 2 s on.
function played(t) {
  const a = 1.8, b = 2.3, slow = 0.25;
  if (t <= a) return t;
  const u = Math.min(1, (t - a) / (b - a)), ramp = (b - a) * (u - (1 - slow) * (u ** 3 - u ** 4 / 2));
  return a + ramp + Math.max(0, t - b) * slow;
}

const all = {
  // The game draws 60 pictures a second. Slowed down, each one stays for four frames of film.
  hook: () => clip("hook", world("hook", range(0, 244).map((i) => 4 * Math.floor(played(i / 60) * 60 + 1e-6)))),
  // The same game at 240: at a quarter of the speed there is a new picture for every frame of film.
  smooth: () => clip("smooth", world("hook", range(912, 1110))),
  sharp: () => clip("sharp", world("sharp", range(0, 100))),
  "sharp-low": () => clip("sharp-low", world("sharp-low", range(0, 100))),
  ray: () => clip("ray", world("ray", range(0, 100))),
  "ray-noisy": () => clip("ray-noisy", world("ray-noisy", range(0, 100))),
  pass: () => clip("pass", world("pass", range(0, 100))),
  "pass-low": () => clip("pass-low", world("pass", range(0, 100).map((i) => i - (i % 4)))),
  ride: () => clip("ride", world("ride", range(0, 760))),
  panels: () => range(0, 5).forEach((f) => copyFileSync(`${frames}/steps/${pad(f)}.jpg`, `${stills}/panel-${f + 1}.jpg`)),
  app: () => clip("app", readdirSync(`${film}/desktop`).filter((f) => /^\d+\.jpg$/.test(f)).sort().map((f) => `${film}/desktop/${f}`)),
  menu: () => clip("menu", readdirSync(`${film}/menu`).filter((f) => /^\d+\.jpg$/.test(f)).sort().map((f) => `${film}/menu/${f}`), "1920:1080"),
  // The same overlay on black and on white: what differs is how much of the game shows through.
  hud: () => {
    ffmpeg("-framerate", "10", "-i", `${film}/hud/black-%03d.png`, "-framerate", "10", "-i", `${film}/hud/white-%03d.png`, "-filter_complex",
      "[0]format=gbrp,split[b][c];[1]format=gbrp[w];[w][b]blend=all_mode=difference,format=gray,negate[a];[c][a]alphamerge,format=gbrap,unpremultiply=inplace=1,scale=out_color_matrix=bt709:out_range=tv,format=yuva420p[v]",
      "-map", "[v]", "-r", "60", "-c:v", "libvpx-vp9", "-crf", "14", "-b:v", "0", "-row-mt", "1", "-auto-alt-ref", "0", "-colorspace", "bt709", "-color_range", "tv", `${video}/hud.webm`);
    console.log("hud");
  },
};
const wanted = process.argv.slice(2);
for (const name of wanted.length ? wanted : Object.keys(all)) all[name]();
