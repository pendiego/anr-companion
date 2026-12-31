// bun promo/render.mjs 40 86 150 230   stills at 1080x1080
// bun promo/render.mjs film            720 frames at 59.94 fps, checked, encoded, with target/promo/sound.wav
import { chromium } from "playwright-core@1.49.1";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";

const OUT = "target/promo";
const film = process.argv[2] === "film";
const frames = film ? Array.from({ length: 720 }, (_, i) => i / 2) : process.argv.slice(2).map(Number);
const dir = film ? `${OUT}/frames` : `${OUT}/stills`;
if (film) rmSync(dir, { recursive: true, force: true });
mkdirSync(dir, { recursive: true });

// The canvas that recolours the landscape needs an http origin.
const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: r => new Response(Bun.file("." + new URL(r.url).pathname)) });
const file = f => film ? `${dir}/${String(f * 2).padStart(4, "0")}.jpg` : `${dir}/f${f}.png`;

// Frames are drawn at 2x and scaled down, so slow moves land on half pixels.
const queue = [...frames];
await Promise.all(Array.from({ length: Math.min(5, frames.length) }, async () => {
  const browser = await chromium.launch({ args: ["--font-render-hinting=none", "--force-color-profile=srgb"] });
  const page = await browser.newPage({ viewport: { width: 1080, height: 1080 }, deviceScaleFactor: film ? 2 : 1 });
  page.on("pageerror", e => { console.error(e); process.exit(1); });
  await page.goto(`${server.url}promo/index.html`);
  await page.waitForFunction(() => window.ready);
  for (let f; (f = queue.shift()) !== undefined;) {
    await page.evaluate(f => new Promise(done => { seek(f); requestAnimationFrame(() => requestAnimationFrame(done)); }), f);
    writeFileSync(file(f), await page.screenshot(film ? { type: "jpeg", quality: 97 } : {}));
  }
  await browser.close();
}));
server.stop(true);

if (film) {
  // Only S7 f269-287 may hold still, and it must.
  const hash = frames.map(f => Bun.hash(readFileSync(file(f))));
  const bad = frames.slice(1).filter((f, i) => (hash[i + 1] === hash[i]) !== (f > 269 && f <= 287));
  if (bad.length) throw new Error(`frozen or moving where it should not be: ${bad}`);
  execFileSync("ffmpeg", ["-y", "-v", "error", "-framerate", "60000/1001", "-i", `${dir}/%04d.jpg`, "-i", `${OUT}/sound.wav`,
    "-vf", "scale=1080:1080:flags=area:out_color_matrix=bt709:out_range=tv,format=yuv420p",
    "-c:v", "libx264", "-preset", "slow", "-crf", "14", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv",
    "-c:a", "aac", "-b:a", "320k", "-movflags", "+faststart", `${OUT}/anr-companion-sting.mp4`], { stdio: "inherit" });
}
console.log("done:", film ? `${OUT}/anr-companion-sting.mp4` : frames.map(file).join(" "));
process.exit(0);
