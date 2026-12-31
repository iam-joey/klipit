// One person through the real stack: sign up by the emailed link, upload a video, see the price, have it made into clips by
// the real engine steps, download them, check what was charged, do the same with a YouTube link, see that the monitoring
// notices what goes wrong, and delete the account.

import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import * as bucket from "./bucket.ts";

const PORT = Number(process.env.STACK_PORT_BASE ?? 8940);
const WEB = `http://localhost:${PORT}`;
const PASSWORD = "correct horse battery";

interface Stack {
  api: string;
  s3: string;
  state: string;
  enginePid: number;
  secrets: { ADMIN_SECRET: string };
}
const stack = () => JSON.parse(readFileSync(join(process.env.STACK_STATE!, "stack.json"), "utf8")) as Stack;
const ALERTS = "alerts@example.com";
const API_DIR = fileURLToPath(new URL("../../api/", import.meta.url));

/** Runs SQL on the stack's database, as it serves. */
function sql(command: string): void {
  execFileSync(join(API_DIR, "node_modules/.bin/wrangler"), ["d1", "execute", "clipkit", "--local", "--persist-to", join(stack().state, "d1"), "--command", command], {
    cwd: API_DIR,
    env: { ...process.env, CI: "1", WRANGLER_SEND_METRICS: "false", CLOUDFLARE_API_TOKEN: "" },
    stdio: "pipe",
  });
}

test.describe.configure({ mode: "serial" });

let page: Page;
let email = "";
let userId = "";
const problems: string[] = [];
/** Links to every finished clip, to see that they die with the account. */
const clipLinks: string[] = [];

test.beforeAll(async ({ browser }) => {
  page = await browser.newPage();
  page.on("pageerror", (error) => problems.push(`page error: ${error.message}`));
  page.on("console", (message) => {
    if (message.type() === "error" && !message.text().startsWith("Failed to load resource")) problems.push(`console: ${message.text()}`);
  });
  page.on("response", (response) => response.status() >= 500 && problems.push(`${response.status()} ${response.url()}`));
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.protocol.startsWith("http") && !["127.0.0.1", "localhost"].includes(url.hostname)) problems.push(`outside request: ${url.origin}`);
  });
});
test.afterAll(async () => {
  await page.close();
});
test.afterEach(() => {
  expect(problems.splice(0)).toEqual([]);
});

interface Credits {
  balance: number;
  held: number;
  history: { delta: number; kind: string; job_id: string | null }[];
}
const credits = async () => (await (await page.request.get(`${WEB}/api/credits`)).json()) as Credits;

interface Clip {
  n: number;
  title: string;
  seconds: number;
  previewUrl: string;
  downloadUrl: string;
  thumbnailUrl: string;
}

/** Waits for the job on screen to finish, and gives what the API says of it. */
async function finished(): Promise<{ jobId: string; clips: Clip[] }> {
  await expect(page).toHaveURL(/\/jobs\//);
  const jobId = new URL(page.url()).pathname.split("/").pop()!;
  await expect
    .poll(async () => (await (await page.request.get(`${WEB}/api/jobs/${jobId}`)).json()).status, { timeout: 15 * 60_000, intervals: [2000] })
    .toMatch(/done|failed/);
  const job = await (await page.request.get(`${WEB}/api/jobs/${jobId}`)).json();
  expect(job.status, JSON.stringify(job.error)).toBe("done");
  expect(job.steps.every((step: { state: string }) => step.state === "done")).toBe(true);
  await expect(page.getByRole("heading", { name: /^\d+ clips?$/ })).toBeVisible();
  return { jobId, clips: job.clips };
}

/** Downloads a clip and looks at it: an upright H.264 video with sound, of the length said, with words drawn on it. */
async function checkClip(clip: Clip): Promise<void> {
  const answer = await page.request.get(clip.downloadUrl);
  expect(answer.status()).toBe(200);
  const folder = mkdtempSync(join(tmpdir(), "clipkit-stack-clip-"));
  try {
    const file = join(folder, "clip.mp4");
    writeFileSync(file, await answer.body());
    const probe = JSON.parse(execFileSync("ffprobe", ["-v", "error", "-of", "json", "-show_format", "-show_streams", file]).toString());
    const picture = probe.streams.find((stream: { codec_type: string }) => stream.codec_type === "video");
    // The source is 720 rows, so the engine exports at 720 wide rather than blowing it up.
    expect([picture.codec_name, picture.width, picture.height]).toEqual(["h264", 720, 1280]);
    expect(probe.streams.some((stream: { codec_type: string }) => stream.codec_type === "audio")).toBe(true);
    expect(Math.abs(Number(probe.format.duration) - clip.seconds)).toBeLessThan(1);
    // The source is one flat dark colour, so a bright pixel in the lower half is a caption's. A frame every 2 s, small and grey.
    const [width, height] = [270, 480];
    const frames = execFileSync("ffmpeg", ["-nostdin", "-v", "error", "-i", file, "-vf", `fps=1/2,scale=${width}:${height},format=gray`, "-f", "rawvideo", "-"], {
      maxBuffer: 64 * 1024 * 1024,
    });
    let captioned = 0;
    const count = Math.floor(frames.length / (width * height));
    for (let at = 0; at < count; at++) {
      const lower = frames.subarray(at * width * height + (width * height) / 2, (at + 1) * width * height);
      if (lower.filter((value) => value > 200).length > 150) captioned++;
    }
    expect(captioned, `frames with words in the lower half, of ${count}`).toBeGreaterThan(count / 2);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
  expect((await page.request.get(clip.thumbnailUrl)).status()).toBe(200);
}

/** Each delivered clip was paid for as it came, the whole charge is what the balance lost, and nothing stays held. */
async function checkCharges(jobId: string, before: number, price: number): Promise<void> {
  const after = await credits();
  const charges = after.history.filter((line) => line.kind === "charge" && line.job_id === jobId);
  expect(charges.length).toBeGreaterThanOrEqual(1);
  const paid = -charges.reduce((sum, line) => sum + line.delta, 0);
  expect(paid).toBeGreaterThanOrEqual(1);
  expect(paid).toBeLessThanOrEqual(price);
  expect(after.held).toBe(0);
  expect(after.balance).toBe(before - paid);
}

async function priceShown(): Promise<number> {
  const price = page.locator(".price strong");
  await expect(price).toBeVisible({ timeout: 60_000 });
  await expect(page.getByText(/ready in/)).toBeVisible();
  return Number(/(\d+)/.exec((await price.textContent())!)![1]);
}

test("sign up, confirm by the emailed link, sign in", async () => {
  email = `stack-${Date.now()}@example.com`;
  await page.goto(`${WEB}/signup`);
  await page.getByLabel("Invite code").fill("local-invite");
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page.getByRole("heading", { name: "Check your email" })).toBeVisible();
  let link = "";
  await expect
    .poll(async () => {
      const { messages } = await (await page.request.get(`${WEB}/__mail?to=${encodeURIComponent(email)}`)).json();
      link = /http\S+\/verify#token=[0-9a-f]+/.exec(messages.at(-1)?.text ?? "")?.[0] ?? "";
      return link;
    })
    .not.toBe("");
  await page.goto(link);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Confirm" }).click();
  await expect(page.getByRole("heading", { name: "Email verified" })).toBeVisible();
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible();
  userId = (await (await page.request.get(`${WEB}/api/me`)).json()).id;
  expect((await credits()).balance).toBe(100);
});

test("an upload is priced, made into clips with captions, downloaded and paid for", async () => {
  await page.getByLabel("Video file").setInputFiles(process.env.STACK_VIDEO!);
  await expect(page.getByText("Uploaded")).toBeVisible({ timeout: 120_000 });
  const price = await priceShown();
  // 25 minutes, speech, AI and machines (apps/api/src/pricing.ts): (25 / 60 x 0.50 + 0.04) x 3 = 74.5 cents.
  expect(price).toBe(75);
  await page.getByRole("button", { name: "Make clips" }).click();
  const { jobId, clips } = await finished();
  expect(clips.length).toBeGreaterThanOrEqual(2);
  for (const clip of clips) await checkClip(clip);
  clipLinks.push(...clips.map((clip) => clip.previewUrl));
  await checkCharges(jobId, 100, price);
  // The browser plays it from the store, under the site's security headers.
  await page.reload();
  await expect.poll(() => page.locator("video").first().evaluate((video: HTMLVideoElement) => video.readyState), { timeout: 30_000 }).toBeGreaterThan(0);
});

test("a YouTube link becomes clips, through the stand-in yt-dlp", async () => {
  const before = (await credits()).balance;
  await page.goto(`${WEB}/`);
  await page.getByLabel("YouTube link").fill("https://youtu.be/dQw4w9WgXcQ");
  const price = await priceShown();
  await page.getByRole("button", { name: "Make clips" }).click();
  const { jobId, clips } = await finished();
  await expect(page.getByRole("heading", { name: /Fake video dQw4w9WgXcQ|youtube\.com/ }).first()).toBeVisible();
  expect(clips.length).toBeGreaterThanOrEqual(2);
  await checkClip(clips[0]!);
  clipLinks.push(clips[0]!.previewUrl);
  await checkCharges(jobId, before, price);
});

test("a video that cannot be had is refused before anything is held", async () => {
  const before = await credits();
  await page.goto(`${WEB}/`);
  await page.getByLabel("YouTube link").fill("https://youtu.be/private0001");
  await expect(page.getByRole("alert")).toContainText(/private/i, { timeout: 60_000 });
  await expect(page.getByRole("button", { name: "Make clips" })).toBeDisabled();
  const after = await credits();
  expect([after.balance, after.held]).toEqual([before.balance, 0]);
});

test("the monitoring: health, request ids, the daily summary, error reports and the engine going silent", async () => {
  const { api, enginePid, secrets, state } = stack();
  const cron = async () => expect((await page.request.get(`${api}/__scheduled?cron=*+*+*+*+*`, { timeout: 60_000 })).status()).toBe(200);
  const detail = async () => (await page.request.get(`${WEB}/api/health`, { headers: { authorization: `Bearer ${secrets.ADMIN_SECRET}` } })).json();
  const health = async () => (await page.request.get(`${WEB}/api/health`)).json();
  const alerts = async () => ((await (await page.request.get(`${WEB}/__mail?to=${ALERTS}`)).json()).messages as { text: string }[]).map((mail) => mail.text).join("\n---\n");

  await test.step("all is well", async () => {
    await cron();
    const answer = await page.request.get(`${WEB}/api/health`);
    expect(await answer.json()).toEqual({ ok: true, status: "ok" });
    expect(answer.headers()["x-request-id"]).toMatch(/^[0-9a-f]{16}$/);
    const found = await detail();
    expect(found.status, JSON.stringify(found.checks)).toBe("ok");
    expect(found.checks.engine).toEqual({ ok: true, fails: 0, probeFails: 0 });
  });

  await test.step("the daily summary counts the jobs that ran", async () => {
    sql("DELETE FROM alerts WHERE name = 'daily_summary'");
    await cron();
    await expect.poll(alerts).toMatch(/Jobs: [2-9]\d* new, [2-9]\d* done, 0 failed[\s\S]*Clips delivered: [1-9]/);
  });

  await test.step("an error of ours shows a reference, and is reported without personal data", async () => {
    let reference = "";
    sql("ALTER TABLE probes RENAME TO probes_away");
    try {
      await page.goto(`${WEB}/`);
      await page.getByLabel("YouTube link").fill("https://youtu.be/brokentable");
      const shown = page.getByText(/Reference: [0-9a-f]{16}/);
      await expect(shown).toBeVisible({ timeout: 60_000 });
      reference = /[0-9a-f]{16}/.exec((await shown.textContent())!)![0];
    } finally {
      sql("ALTER TABLE probes_away RENAME TO probes");
    }
    let report = "";
    await expect
      .poll(async () => {
        const { reports } = await (await page.request.get(`${WEB}/__sentry`)).json();
        report = (reports as string[]).find((sent) => sent.includes(reference)) ?? "";
        return report;
      })
      .toContain("/api/jobs/estimate");
    expect(report).not.toContain(email);
    expect(report).not.toContain(secrets.ADMIN_SECRET);
    expect(readFileSync(join(state, "api.log"), "utf8")).toContain(reference);
    // The failed request is the point here.
    problems.splice(0, problems.length, ...problems.filter((problem) => !problem.startsWith("500 ")));
  });

  await test.step("a silent engine is noticed, told to users and mailed, and so is its return", async () => {
    // The stack's own cron runs beside these, and a failed look is only repeated after 50 seconds: so the cron is run until
    // it has seen enough, not a set number of times.
    const engineOk = async () => {
      await cron();
      return (await detail()).checks.engine.ok as boolean;
    };
    const slowly = { timeout: 200_000, intervals: [15_000] };
    process.kill(-enginePid, "SIGSTOP");
    try {
      // It takes two failed looks to call it an outage.
      await expect.poll(engineOk, slowly).toBe(false);
      expect((await detail()).status).toBe("degraded");
      await expect.poll(alerts).toContain("Modal did not answer at the address that starts jobs");
      await expect.poll(async () => (await health()).status, { timeout: 45_000 }).toBe("degraded");
      await page.goto(`${WEB}/`);
      await expect(page.locator(".status-banner")).toContainText("not at its best");
    } finally {
      process.kill(-enginePid, "SIGCONT");
    }
    await expect.poll(engineOk, slowly).toBe(true);
    await expect.poll(async () => (await health()).status, { timeout: 45_000 }).toBe("ok");
    await page.reload();
    await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible();
    await expect(page.locator(".status-banner")).toHaveCount(0);
  });
});

test("deleting the account removes its files", async () => {
  expect((await bucket.list(stack().s3, `u/${userId}/`)).length).toBeGreaterThan(0);
  await page.goto(`${WEB}/account`);
  await page.getByRole("button", { name: "Delete account…" }).click();
  await page.getByLabel("Your password").fill(PASSWORD);
  await page.getByRole("button", { name: "Delete my account" }).click();
  await expect(page.getByText("Your account and your videos were deleted.")).toBeVisible();
  expect((await page.request.get(`${WEB}/api/me`)).status()).toBe(401);
  for (const link of clipLinks) expect((await page.request.get(link)).status()).toBe(404);
  await expect.poll(async () => bucket.list(stack().s3, `u/${userId}/`)).toEqual([]);
});
