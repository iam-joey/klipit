// Takes a picture of each screen and each state of it, from the front end running on its mock engine, with the same
// code and styles as the app. Usage: node scripts/screens.mjs [folder]   (default: ../../work/screens)
// Needs Chrome: set CHROME_PATH, or have one in ~/.cache/puppeteer (npx puppeteer browsers install chrome-headless-shell).
import { existsSync, mkdirSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const here = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.argv[2] ?? join(here, "../../../work/screens"));
mkdirSync(out, { recursive: true });
// The drawing tools are the captions package's.
const puppeteer = createRequire(join(here, "../../../packages/captions/package.json"))("puppeteer-core");

function findChrome() {
  if (process.env.CHROME_PATH) return process.env.CHROME_PATH;
  const root = join(homedir(), ".cache/puppeteer/chrome-headless-shell");
  if (existsSync(root)) {
    for (const version of readdirSync(root).sort().reverse()) {
      const file = join(root, version, readdirSync(join(root, version))[0], "chrome-headless-shell");
      if (existsSync(file)) return file;
    }
  }
  throw new Error("No Chrome found: set CHROME_PATH or run `npx puppeteer browsers install chrome-headless-shell`.");
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const click = (page, text) =>
  page.evaluate((label) => [...document.querySelectorAll("button")].find((b) => b.textContent.trim().includes(label))?.click(), text);
const type = async (page, label, text) => {
  await page.click(`input[aria-label="${label}"]`);
  await page.keyboard.type(text);
};

const shots = [
  ["01-setup-first-launch", "scenario=fresh&screen=setup", 900, async () => {}],
  ["02-setup-deepgram-key-refused", "scenario=fresh&screen=setup", 1000, async (p) => {
    await type(p, "Deepgram key", "badkey-123");
    await click(p, "Save and check");
    await pause(900);
    await click(p, "Details");
  }],
  ["03-setup-whisper-downloading", "scenario=downloading&freeze=1&screen=setup", 900, async () => {}],
  ["04-setup-whisper-paused-resume", "scenario=paused&screen=setup", 900, async () => {}],
  ["05-setup-connection-dropped", "scenario=failed&screen=setup", 1000, async (p) => {
    await click(p, "Resume");
    await pause(4500);
  }],
  ["06-setup-ready", "scenario=key_saved&screen=setup", 900, async () => {}],
  ["07-setup-claude-signed-out", "scenario=signed_out&screen=setup", 1000, async () => {}],
  ["08-setup-claude-at-limit", "scenario=at_limit&screen=setup", 1250, async () => {}],
  ["09-setup-no-thinking-model", "scenario=none&screen=setup", 1100, async () => {}],
  ["10-setup-no-thinking-model-api-key", "scenario=none&screen=setup", 1100, async (p) => {
    await click(p, "API key");
  }],
  ["11-library", "scenario=downloading&freeze=1&screen=library", 600, async () => {}],
  ["12-settings", "scenario=ready&screen=settings", 900, async () => {}],
  ["14-setup-first-launch-dark", "scenario=fresh&screen=setup", 900, async () => {}, "dark"],
  ["15-setup-claude-signed-out-dark", "scenario=signed_out&screen=setup", 1000, async () => {}, "dark"],
  ["16-settings-dark", "scenario=ready&screen=settings", 900, async () => {}, "dark"],
  ["17-home", "scenario=home&screen=home", 1000, async () => {}],
  ["18-results-waiting", "scenario=waiting&freeze=1&screen=home", 760, async () => {}],
  ["19-results-cards", "scenario=cards&freeze=1&video=youtube-startup", 1500, async () => {}],
  ["20-facecam-confirm", "scenario=waiting_gaming&freeze=1&screen=home", 1050, async () => {}],
  ["21-export-size-picker", "scenario=cards&freeze=1&video=youtube-startup", 900, async (p) => {
    await click(p, "Export selected");
  }],
  ["22-results-cards-dark", "scenario=cards&freeze=1&video=youtube-startup", 1500, async () => {}, "dark"],
];

const server = await createServer({ root: join(here, ".."), server: { port: 1431, strictPort: false }, logLevel: "error" });
await server.listen();
const base = server.resolvedUrls.local[0];
const browser = await puppeteer.launch({ executablePath: findChrome(), headless: true });
for (const [name, query, height, act, scheme = "light"] of shots) {
  const page = await browser.newPage();
  await page.setViewport({ width: 1000, height, deviceScaleFactor: 2 });
  await page.emulateMediaFeatures([{ name: "prefers-color-scheme", value: scheme }]);
  page.on("pageerror", (error) => console.error(name, "PAGE ERROR", error.message));
  await page.goto(`${base}?${query}`);
  await pause(1700);
  await act(page);
  await pause(300);
  await page.screenshot({ path: join(out, `${name}.png`) });
  await page.close();
  console.log(name);
}
await browser.close();
await server.close();
