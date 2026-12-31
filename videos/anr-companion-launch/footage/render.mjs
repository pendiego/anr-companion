// node footage/render.mjs still hook:40 ride:300 ray:20:noisy     → <cache>/stills/*.jpg
// node footage/render.mjs clip ride 0 750 1 | sharp 0 100 1 low    → <cache>/<name>[-mode]/00000.jpg …
// node footage/render.mjs where ride 100 125                       → the glider's place on screen
// Frames go to $FRAMES (default ~/.cache/anr-film/frames); footage/cut.mjs turns them into the clips in assets/.
import { createServer } from "node:http";
import { execSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const windows = process.platform === "win32";
const here = fileURLToPath(new URL(".", import.meta.url));
const out = process.env.FRAMES ?? `${homedir()}/.cache/anr-film/frames`;
const chrome = execSync("npx --yes hyperframes@0.10.84 browser path", { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim().split("\n").at(-1).trim();
const types = { html: "text/html", js: "text/javascript" };
const server = createServer((request, response) => {
  const path = here + decodeURIComponent(request.url.split("?")[0].slice(1));
  if (!existsSync(path)) return response.writeHead(404).end();
  response.writeHead(200, { "content-type": types[path.split(".").at(-1)] ?? "application/octet-stream" }).end(readFileSync(path));
}).listen(0);

const browser = await puppeteer.launch({ executablePath: chrome, headless: true, protocolTimeout: 600_000, args: [`--use-angle=${windows ? "d3d11" : "gl-egl"}`, "--ignore-gpu-blocklist", "--enable-gpu", ...(windows ? [] : ["--no-sandbox"])] });
const page = await browser.newPage();
page.on("console", (m) => console.log(m.text()));
page.on("pageerror", (e) => console.log("page:", e.message));
await page.goto(`http://localhost:${server.address().port}/world.html`);
await page.waitForFunction("window.ready", { timeout: 120_000 });
console.log(await page.evaluate("window.gpu"));

const save = async (name, frame, mode, file) => {
  const url = await page.evaluate((n, f, m) => { draw(n, f, m); return still(); }, name, frame, mode);
  writeFileSync(file, Buffer.from(url.slice(url.indexOf(",") + 1), "base64"));
};
const [what, ...rest] = process.argv.slice(2);
if (what === "still") {
  mkdirSync(`${out}/stills`, { recursive: true });
  for (const item of rest) {
    const [name, frame, mode = ""] = item.split(":"), began = Date.now();
    await save(name, Number(frame), mode, `${out}/stills/${name}-${frame}${mode && "-" + mode}.jpg`);
    console.log(item, `${Date.now() - began} ms`);
  }
} else if (what === "where") {
  for (const frame of rest.slice(1)) console.log(rest[0], frame, await page.evaluate((n, f) => where(n, f), rest[0], Number(frame)));
} else {
  const [name, from, to, step, mode = ""] = rest, dir = `${out}/${name}${mode && "-" + mode}`, began = Date.now();
  mkdirSync(dir, { recursive: true });
  for (let f = Number(from); f < Number(to); f += Number(step)) {
    const file = `${dir}/${String(f).padStart(5, "0")}.jpg`;
    if (!existsSync(file)) await save(name, f, mode, file);
    if (f % 60 === 0) console.log(name, mode, f, `${((Date.now() - began) / 1000).toFixed(0)} s`);
  }
}
await browser.close();
server.close();
