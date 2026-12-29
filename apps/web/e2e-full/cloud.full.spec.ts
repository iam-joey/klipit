import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test, type BrowserContext, type Page } from "@playwright/test";

// The whole of Clipkit Cloud, in a real browser, against the REAL gateway and REAL workers with real ffmpeg (see e2e-full/start-cloud.mjs): the
// engine's real Anthropic provider answers from a local fake API, the speech is the test transcript. Nothing reaches an outside service.
// The tests tell one story in order (one gateway, one data folder): person A signs up, makes clips, edits, chats, exports and downloads;
// person B cannot see any of it; A is then left with no credits and is refused; sign out.
interface Info {
  cloudBin: string;
  data: string;
  base: string;
  fake: string;
  invite: string;
}
const info: Info = JSON.parse(readFileSync(join(tmpdir(), "cloud-full.json"), "utf8"));
const PASSWORD = "a long enough password";
const A = "ann@example.com";
const B = "ben@example.com";

/** A test video of about two minutes: a moving picture and a tone (the test transcript fills it with speech-like sentences). */
function makeVideo(): string {
  const folder = join(tmpdir(), "ckfull-fixtures");
  const file = join(folder, "talk2min.mp4");
  if (existsSync(file)) return file;
  mkdirSync(folder, { recursive: true });
  const made = spawnSync("ffmpeg", ["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=30:duration=120", "-f", "lavfi", "-i", "sine=frequency=330:duration=120", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", file], { stdio: "inherit" });
  if (made.status !== 0) throw new Error("ffmpeg could not make the test video");
  return file;
}

/** A command of the worker, through the gateway, as the page asks it. */
const command = <T = unknown>(page: Page, name: string, args: Record<string, unknown> = {}) =>
  page.evaluate(
    async ([name, args]) => {
      const response = await fetch(`/api/cmd/${name}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(args) });
      const text = await response.text();
      return { status: response.status, body: (text ? JSON.parse(text) : null) as unknown };
    },
    [name, args] as const,
  ) as Promise<{ status: number; body: T }>;

const status = (page: Page, path: string) => page.evaluate(async (url) => (await fetch(url)).status, path);
const credits = async (page: Page) => (await (await page.request.get("/api/credits")).json()) as { balance: number; held: number; history: { delta: number; kind: string }[] };
const fakeStats = async () => (await (await fetch(`${info.fake}/_stats`)).json()) as { json: number; chat: number; refused: number; keys: string[]; requests: number };

async function signUp(page: Page, email: string) {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await page.getByRole("button", { name: "Create an account" }).click();
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByLabel("Invite code").fill(info.invite);
  // The page opens its live event stream for the new session at once (it was refused before there was one), not after a back-off.
  const stream = page.waitForResponse((response) => response.url().endsWith("/api/events") && response.status() === 200, { timeout: 15_000 });
  await page.getByRole("button", { name: "Create account" }).click();
  await stream;
  // A new account starts on the welcome page.
  await page.getByRole("button", { name: "Start making clips" }).click();
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
}

/** The numbers shown by the progress bars of a running job, read until the job's heading goes away. */
async function watchProgress(page: Page): Promise<Map<string, number[]>> {
  const heading = page.getByText("Finding your clips");
  await expect(heading).toBeVisible();
  const seen = new Map<string, number[]>();
  const began = Date.now();
  while (Date.now() - began < 120_000 && (await heading.isVisible())) {
    const bars = await page.evaluate(() => [...document.querySelectorAll('[role="progressbar"]')].map((bar) => [bar.getAttribute("aria-label") ?? "", Number(bar.getAttribute("aria-valuenow"))] as const));
    for (const [label, value] of bars) seen.set(label, [...(seen.get(label) ?? []), value]);
    await page.waitForTimeout(300);
  }
  return seen;
}

test.describe.configure({ mode: "serial" });

let a: BrowserContext;
let b: BrowserContext;
let pageA: Page;
let pageB: Page;
let faultsA: string[] = [];
let videoKey = "";
let clipSrc = "";
let exported = "";
let balanceAfterJob = 0;

test.beforeAll(async ({ browser }) => {
  a = await browser.newContext({ viewport: { width: 1280, height: 860 }, acceptDownloads: true });
  b = await browser.newContext({ viewport: { width: 1280, height: 860 } });
  pageA = await a.newPage();
  pageB = await b.newPage();
  // What a page did wrong: page errors, and failed requests or 4xx/5xx answers that the story does not expect.
  const watch = (page: Page, list: string[]) => {
    page.on("pageerror", (error) => list.push(`page error: ${error.message}`));
    page.on("response", (response) => {
      if (response.status() < 400) return;
      const url = new URL(response.url());
      // Expected: asking who is signed in before signing in, the event stream before that, a refusal the test provokes on purpose.
      if (["/auth/me", "/api/events"].includes(url.pathname) && response.status() === 401) return;
      list.push(`http ${response.status()}: ${response.request().method()} ${url.pathname}`);
    });
  };
  watch(pageA, faultsA);
  watch(pageB, []);
});

test.afterAll(async () => {
  await a.close();
  await b.close();
});

test("A signs up with an invite and has 100 credits; a wrong invite code is refused", async () => {
  await pageA.goto("/");
  await pageA.getByRole("button", { name: "Create an account" }).click();
  await pageA.getByLabel("Email").fill(A);
  await pageA.getByLabel("Password").fill(PASSWORD);
  await pageA.getByLabel("Invite code").fill("wrong-code");
  await pageA.getByRole("button", { name: "Create account" }).click();
  await expect(pageA.getByRole("alert")).toContainText("invite code is not right");

  await signUp(pageA, A);
  await expect(pageA.locator(".credits-badge")).toHaveText("100 credits");
  expect((await credits(pageA)).balance).toBe(100);
});

test("A uploads a video, sees the estimate on the button, finds clips with live progress, and the clips appear", async () => {
  const chooser = pageA.waitForEvent("filechooser");
  await pageA.getByRole("button", { name: "Choose a file…" }).click();
  await (await chooser).setFiles(makeVideo());
  await expect(pageA.getByLabel("Video link")).toHaveValue(/talk2min\.mp4$/);
  const find = pageA.getByRole("button", { name: /^Find clips · ~\d+ credits$/ });
  await expect(find).toBeVisible({ timeout: 30_000 });
  const estimate = Number(/~(\d+) credits/.exec((await find.textContent()) ?? "")?.[1]);
  expect(estimate).toBeGreaterThan(0);
  expect(estimate).toBeLessThan(100);

  await find.click();
  const seen = await watchProgress(pageA);
  expect(seen.size).toBeGreaterThanOrEqual(2);
  for (const [label, values] of seen) expect(values, label).toEqual([...values].sort((x, y) => x - y));
  await expect(pageA.getByRole("checkbox", { name: /^Export / }).first()).toBeVisible({ timeout: 120_000 });
  await expect(pageA.getByText("Test clip from sentence 2").first()).toBeVisible();
  videoKey = /\/videos\/([^/?#]+)/.exec(new URL(pageA.url()).pathname)?.[0].split("/")[2] ?? "";
  expect(videoKey).not.toBe("");

  // The real Anthropic provider asked the fake API (with the operator's key, never the person's): the model's work is paid for in credits.
  const stats = await fakeStats();
  expect(stats.json).toBeGreaterThan(1);
  expect(stats.keys).toEqual(["sk-ant-fake-key-for-tests"]);
  // Credits went down by about what the page said, never by more than twice it.
  await expect.poll(async () => (await credits(pageA)).balance, { timeout: 30_000 }).toBeLessThan(100);
  const used = 100 - (await credits(pageA)).balance;
  expect(used).toBeGreaterThan(0);
  expect(used).toBeLessThanOrEqual(estimate * 2);
  expect((await credits(pageA)).held, "nothing is held after the job").toBe(0);
  balanceAfterJob = (await credits(pageA)).balance;
});

test("Settings → Credits shows the balance and the history, and the history adds up", async () => {
  await pageA.getByRole("link", { name: /credits/ }).click();
  await expect(pageA.getByRole("heading", { name: "Settings" })).toBeVisible();
  const card = pageA.locator(".card", { has: pageA.getByRole("heading", { name: "Credits" }) });
  const now = await credits(pageA);
  await expect(card.getByText(`${now.balance} credits`).first()).toBeVisible();
  const lines = card.getByRole("list", { name: "Credit history" }).getByRole("listitem");
  expect(await lines.count()).toBe(now.history.length);
  expect(now.history.length).toBeGreaterThan(2);
  // The sign-up grant, then charges for what the job used.
  expect(now.history.some((line) => line.delta === 100)).toBe(true);
  expect(now.history.filter((line) => line.delta < 0).length).toBeGreaterThan(0);
  expect(now.history.reduce((sum, line) => sum + line.delta, 0), "the ledger adds up to the balance").toBe(now.balance);
  expect(await fakeStats().then((stats) => stats.requests)).toBeGreaterThan(0);
});

test("A opens a clip, changes its style, edits with the chat, exports it, and downloads a valid vertical mp4", async () => {
  await pageA.goto(`/videos/${videoKey}`);
  await pageA.getByRole("button", { name: /^Open Test clip/ }).first().click();
  await expect(pageA.getByRole("heading", { name: /^Test clip from sentence/, level: 1 })).toBeVisible();
  clipSrc = (await pageA.getByLabel(/^Preview of Test clip/).first().getAttribute("src")) ?? "";
  expect(clipSrc).toContain("/api/file?path=");
  const preview = await pageA.request.get(clipSrc, { headers: { Range: "bytes=0-99" } });
  expect(preview.status()).toBe(206);

  // The chat editor (the real API loop, on the fake API): one message, one reply.
  const chat = pageA.getByRole("complementary", { name: "Chat editor" });
  await expect(chat).toBeVisible();
  await expect(chat.getByRole("button", { name: "Cut pauses" })).toBeEnabled({ timeout: 30_000 });
  const before = await fakeStats();
  const say = chat.getByRole("textbox", { name: "Say what to change" });
  await say.fill("Make the captions bigger");
  await say.press("Enter");
  await expect(chat.getByText(/nothing needed changing/)).toBeVisible({ timeout: 60_000 });
  expect((await fakeStats()).chat).toBeGreaterThan(before.chat);

  // A new look from the Style Studio: pick a template and apply it to this clip; the clip is made again and its style is the template's.
  const lookOf = async () => {
    const clip = (await command<{ clips: { recipe: string | null; preview_version: number }[] }>(pageA, "open_video", { key: videoKey })).body.clips[0];
    return `${clip.recipe}/${clip.preview_version}`;
  };
  const lookBefore = await lookOf();
  await pageA.getByRole("button", { name: /^Change the style of/ }).click();
  await expect(pageA.getByRole("heading", { name: "Style Studio" })).toBeVisible();
  await pageA.getByRole("button", { name: "Dark, one word" }).click();
  await pageA.getByRole("button", { name: "Apply to this clip" }).click();
  // The job runs on the clip's page; the download button is off while it does and back when it is done.
  await expect(pageA.getByRole("heading", { name: /^Test clip from sentence/, level: 1 })).toBeVisible();
  await expect(pageA.getByRole("button", { name: "Download this clip" })).toBeEnabled({ timeout: 120_000 });
  // The clip was made again in the template's look (a new recipe, a new preview).
  expect(await lookOf()).not.toBe(lookBefore);

  // Export (a download in Cloud), then the file itself.
  await pageA.getByRole("button", { name: "Download this clip" }).click();
  await pageA.getByRole("button", { name: "Export", exact: true }).click();
  const link = pageA.getByRole("link", { name: /^Download Test clip/ }).first();
  await expect(link).toBeVisible({ timeout: 120_000 });
  const [download] = await Promise.all([pageA.waitForEvent("download"), link.click()]);
  expect(download.suggestedFilename()).toMatch(/\.mp4$/);
  const folder = join(tmpdir(), "ckfull-downloads");
  mkdirSync(folder, { recursive: true });
  exported = join(folder, "exported.mp4");
  await download.saveAs(exported);

  const probe = spawnSync("ffprobe", ["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name,width,height:format=duration", "-of", "json", exported], { encoding: "utf8" });
  expect(probe.status, probe.stderr).toBe(0);
  const parsed = JSON.parse(probe.stdout) as { streams: { codec_name: string; width: number; height: number }[]; format: { duration: string } };
  expect(parsed.streams[0].codec_name).toBe("h264");
  expect(parsed.streams[0].height, "a vertical video").toBeGreaterThan(parsed.streams[0].width);
  expect(parsed.streams[0].height / parsed.streams[0].width).toBeCloseTo(16 / 9, 1);
  expect(Number(parsed.format.duration)).toBeGreaterThan(5);
  // It decodes from start to end without an error.
  const decode = spawnSync("ffmpeg", ["-v", "error", "-i", exported, "-f", "null", "-"], { encoding: "utf8" });
  expect(decode.stderr.trim()).toBe("");
  // The export used credits too.
  expect((await credits(pageA)).balance).toBeLessThan(balanceAfterJob);
});

test("B signs up in another browser and cannot see or reach any of A's videos, clips or files", async () => {
  await signUp(pageB, B);
  await expect(pageB.locator(".credits-badge")).toHaveText("100 credits");
  expect((await command(pageB, "list_videos")).body).toEqual([]);
  await pageB.getByRole("link", { name: "My clips" }).click();
  await expect(pageB.getByRole("link", { name: /Test clip/ })).toHaveCount(0);
  // A's video and its files, by name and by path: nothing.
  const opened = await command(pageB, "open_video", { key: videoKey });
  expect(opened.status).toBeGreaterThanOrEqual(400);
  expect(await status(pageB, clipSrc)).toBeGreaterThanOrEqual(400);
  expect(await status(pageA, clipSrc)).toBe(200);
  const viaUrl = await pageB.goto(`/videos/${videoKey}`);
  expect(viaUrl?.status()).toBe(200);
  await expect(pageB.getByText("Test clip from sentence")).toHaveCount(0);
  // And B's own credits are B's own.
  expect((await credits(pageB)).balance).toBe(100);
  expect((await credits(pageA)).balance).toBeLessThan(100);
});

test("with no credits left starting a job is refused in plain words, and the clips already made stay", async () => {
  const balance = (await credits(pageA)).balance;
  const taken = spawnSync(info.cloudBin, ["--data", info.data, "credits", "grant", A, String(-balance), "--note", "e2e: take everything"], { encoding: "utf8" });
  expect(taken.status, taken.stderr).toBe(0);
  expect((await credits(pageA)).balance).toBe(0);

  await pageA.goto("/");
  await expect(pageA.locator(".credits-badge")).toHaveText("Out of credits");
  const chooser = pageA.waitForEvent("filechooser");
  await pageA.getByRole("button", { name: "Choose a file…" }).click();
  await (await chooser).setFiles(makeVideo());
  await expect(pageA.getByLabel("Video link")).toHaveValue(/talk2min\.mp4$/);
  await expect(pageA.getByText("You are out of credits. Your finished clips are still here.")).toBeVisible();
  await expect(pageA.getByRole("button", { name: /^Find clips/ })).toBeDisabled();
  // The server says no as well (the button is only a courtesy).
  const refused = await command<{ code: string; message: string }>(pageA, "find_clips", { options: { input: await pageA.getByLabel("Video link").inputValue(), content_type: "podcast" } });
  expect(refused.status).toBeGreaterThanOrEqual(400);
  expect(JSON.stringify(refused.body)).toMatch(/[Oo]ut of credits/);
  // What was made is still there.
  await pageA.getByRole("link", { name: "My clips" }).click();
  await expect(pageA.getByText("Test clip from sentence 2").first()).toBeVisible();
});

test("signing out ends the session; signing in again brings the account back; nothing was an error", async () => {
  await pageA.getByRole("button", { name: new RegExp(A) }).click();
  await pageA.getByRole("menuitem", { name: "Sign out" }).click();
  await expect(pageA.getByRole("heading", { name: "Sign in" })).toBeVisible();
  expect((await command(pageA, "list_videos")).status).toBe(401);
  expect(await status(pageA, clipSrc)).toBe(401);

  await pageA.getByLabel("Email").fill(A);
  await pageA.getByLabel("Password").fill(PASSWORD);
  await pageA.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(pageA.getByRole("heading", { name: "Home" })).toBeVisible();
  await expect(pageA.locator(".credits-badge")).toHaveText("Out of credits");
  // The page has a live event stream again for this session.
  await expect.poll(async () => (await command(pageA, "list_videos")).status).toBe(200);
  // Only the failures this test provoked on purpose: the wrong invite, the refused job with no credits,
  // and the two calls made while signed out. Anything else is a real fault.
  expect(faultsA).toEqual([
    "http 403: POST /auth/signup",
    "http 500: POST /api/cmd/find_clips",
    "http 401: POST /api/cmd/list_videos",
    "http 401: GET /api/file",
  ]);

  writeFileSync(join(tmpdir(), "ckfull-done"), "ok");
  copyFileSync(exported, join(tmpdir(), "ckfull-last-export.mp4"));
});
