// Takes a picture of each screen and each state of it, from the front end running on its mock engine, with the same
// code and styles as the app. Usage: node scripts/screens.mjs [folder]   (default: ../../work/screens)
// A third argument limits it to the pictures whose name has that word in it (node scripts/screens.mjs <folder> checklist).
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

/** A find that fails the way the scenario says: the link is typed, Find clips pressed, and the failed job's screen is waited for. */
const fails = async (page) => {
  await type(page, "Video link", "https://youtu.be/abc");
  await click(page, "Find clips");
  await pause(1600);
};
const report = async (page) => {
  await click(page, "Send report");
  await pause(300);
};
shots.push(
  ["23-checklist-first-launch", "scenario=all_good&screen=setup", 1250, async () => {}],
  ["24-checklist-problems", "scenario=tools_broken&screen=setup", 1250, async () => {}],
  ["25-checklist-low-disk", "scenario=low_disk&screen=setup", 1250, async () => {}],
  ["26-checklist-music-folder-missing", "scenario=music_missing&screen=setup", 1250, async () => {}],
  ["27-checklist-first-launch-dark", "scenario=all_good&screen=setup", 1250, async () => {}, "dark"],
  ["28-settings-send-report", "scenario=ready&screen=settings", 800, async (p) => {
    await click(p, "Send report…");
    await pause(200);
    await p.type('textarea[aria-label="What went wrong"]', "It stopped at writing down what is said.");
  }],
  ["29-report-saved", "scenario=ready&screen=settings", 800, async (p) => {
    await click(p, "Send report…");
    await pause(200);
    await p.type('textarea[aria-label="What went wrong"]', "It stopped at writing down what is said.");
    await click(p, "Make report");
    await pause(1400);
  }],
  ["30-error-claude-limit", "scenario=fail_limit&screen=home", 700, fails],
  ["31-error-claude-signed-out", "scenario=fail_signed_out&screen=home", 700, fails],
  ["32-error-deepgram-key-missing", "scenario=fail_no_key&screen=home", 700, fails],
  ["33-error-no-internet", "scenario=fail_offline&screen=home", 700, fails],
  ["34-error-video-not-in-your-country", "scenario=fail_geo&screen=home", 900, fails],
  ["35-error-disk-full", "scenario=fail_disk&screen=home", 700, fails],
  ["36-error-render-failed", "scenario=fail_render&screen=home", 700, fails],
);

const server = await createServer({ root: join(here, ".."), server: { port: 1431, strictPort: false }, logLevel: "error" });
await server.listen();
const base = server.resolvedUrls.local[0];
const browser = await puppeteer.launch({ executablePath: findChrome(), headless: true });
for (const [name, query, height, act, scheme = "light"] of shots) {
  if (process.argv[3] && !name.includes(process.argv[3])) continue;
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
