// "Edit my video" through the real stack: a recording is uploaded, cut tight by the real engine steps, opened in the editor,
// where what was cut is listed and can be brought back or cut harder, and exported. Once tall (9:16) and once wide (16:9).

import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";

const PORT = Number(process.env.STACK_PORT_BASE ?? 8960);
const WEB = `http://localhost:${PORT}`;
const PASSWORD = "correct horse battery";

test.describe.configure({ mode: "serial" });

let page: Page;
const problems: string[] = [];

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

interface Job {
  jobId: string;
  kind: string;
  status: string;
  error: unknown;
  steps: { name: string; state: string }[];
  clips: { n: number; seconds: number; downloadUrl: string }[];
}

/** Waits for the job on screen to finish, and gives what the API says of it. */
async function finished(): Promise<Job> {
  await expect(page).toHaveURL(/\/jobs\//);
  const jobId = new URL(page.url()).pathname.split("/").pop()!;
  const read = async () => (await (await page.request.get(`${WEB}/api/jobs/${jobId}`)).json()) as Job;
  await expect.poll(async () => (await read()).status, { timeout: 10 * 60_000, intervals: [2000] }).toMatch(/done|failed/);
  const job = await read();
  expect(job.status, JSON.stringify(job.error)).toBe("done");
  expect(job.steps.every((step) => step.state === "done")).toBe(true);
  // The page asks for itself: wait until it has stopped saying the video is being made, whose heading also holds "your video".
  await expect(page.getByRole("heading", { name: "Editing your video" })).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "Your video", exact: true, level: 2 })).toBeVisible();
  return job;
}

/** Downloads the one video of a job and looks at it: H.264 with sound, of the size and length said, with words drawn on it. */
async function checkVideo(job: Job, [width, height]: [number, number]): Promise<void> {
  expect(job.clips).toHaveLength(1);
  const answer = await page.request.get(job.clips[0]!.downloadUrl);
  expect(answer.status()).toBe(200);
  const folder = mkdtempSync(join(tmpdir(), "clipkit-editfull-"));
  try {
    const file = join(folder, "video.mp4");
    writeFileSync(file, await answer.body());
    const probe = JSON.parse(execFileSync("ffprobe", ["-v", "error", "-of", "json", "-show_format", "-show_streams", file]).toString());
    const picture = probe.streams.find((stream: { codec_type: string }) => stream.codec_type === "video");
    expect([picture.codec_name, picture.width, picture.height]).toEqual(["h264", width, height]);
    expect(probe.streams.some((stream: { codec_type: string }) => stream.codec_type === "audio")).toBe(true);
    expect(Math.abs(Number(probe.format.duration) - job.clips[0]!.seconds)).toBeLessThan(1);
    // The source is one flat dark colour, so a bright pixel in the lower half is a caption's. A frame every 2 s, small and grey.
    const [w, h] = [270, 480];
    const frames = execFileSync("ffmpeg", ["-nostdin", "-v", "error", "-i", file, "-vf", `fps=1/2,scale=${w}:${h},format=gray`, "-f", "rawvideo", "-"], { maxBuffer: 64 * 1024 * 1024 });
    const count = Math.floor(frames.length / (w * h));
    let captioned = 0;
    for (let at = 0; at < count; at++) {
      if (frames.subarray(at * w * h + (w * h) / 2, (at + 1) * w * h).filter((value) => value > 200).length > 100) captioned++;
    }
    expect(captioned, `frames with words in the lower half, of ${count}`).toBeGreaterThan(count / 2);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** The colour of a corner of the one video of a job, `at` seconds into it. */
async function colour(job: Job, at: number): Promise<"blue" | "red"> {
  const folder = mkdtempSync(join(tmpdir(), "clipkit-editfull-"));
  try {
    const file = join(folder, "video.mp4");
    writeFileSync(file, await (await page.request.get(job.clips[0]!.downloadUrl)).body());
    const [red, , blue] = execFileSync("ffmpeg", ["-nostdin", "-v", "error", "-ss", String(at), "-i", file, "-frames:v", "1", "-vf", "crop=16:16:4:4,scale=1:1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"]);
    return red! > blue! ? "red" : "blue";
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Uploads the recording and has it edited, as the person would. */
async function edit(strength: "Light" | "Normal" | "Strong", shape: "Tall (9:16)" | "Wide (16:9)"): Promise<Job> {
  const before = (await credits()).balance;
  await page.goto(`${WEB}/`);
  await page.getByLabel("Video file").setInputFiles(process.env.STACK_VIDEO!);
  await expect(page.getByText("Uploaded")).toBeVisible({ timeout: 120_000 });
  await page.getByText("More choices").click();
  await page.getByRole("group", { name: "How tight" }).getByRole("button", { name: strength }).click();
  await page.getByRole("group", { name: "Shape" }).getByRole("button", { name: shape }).click();
  await expect(page.locator(".price strong")).toBeVisible();
  await page.getByRole("button", { name: "Edit video" }).click();
  await expect(page).toHaveURL(/\/jobs\//);
  const job = await finished();
  expect(job.kind).toBe("edit_full");
  expect(job.steps.map((step) => step.name)).toEqual(["fetch", "transcript", "clean", "render", "finish"]);
  // Something was cut from the 70 seconds.
  expect(job.clips[0]!.seconds).toBeLessThan(68);
  const after = await credits();
  expect(after.held).toBe(0);
  expect(after.balance).toBeLessThan(before);
  return job;
}

const word = (name: string) => page.getByRole("button", { name, exact: true });
const cuts = () => page.getByRole("group", { name: "Cuts" }).getByRole("listitem");
const kinds = () => page.getByRole("group", { name: "Cuts" }).getByRole("heading", { level: 3 });
/** How many cuts there are, by the numbers on their kinds (with many cuts a kind is closed until it is pressed). */
const howMany = async () => (await kinds().allTextContents()).reduce((sum, heading) => sum + Number(/\d+$/.exec(heading.trim())![0]), 0);
const saved = () => expect(page.getByRole("status").filter({ hasText: "Saved" })).toBeVisible();
/** The length the editor says the video is. */
async function length(): Promise<number> {
  const said = /of (\d+):(\d\d\.\d)/.exec((await page.getByText(/^\d+:\d\d\.\d of \d+:\d\d\.\d$/).textContent())!)!;
  return Number(said[1]) * 60 + Number(said[2]);
}

async function openEditor(): Promise<void> {
  const media = page.waitForResponse((response) => /\/api\/edits\/[^/]+\/media$/.test(response.url()));
  await page.getByRole("link", { name: "Open in editor" }).click();
  await expect(page.getByRole("heading", { name: "Edit clip 1" })).toBeVisible();
  // The engine made a picture for the preview to show.
  expect((await (await media).json()).videoUrl).toBeTruthy();
  await expect(page.getByRole("heading", { name: "What was cut" })).toBeVisible();
}

async function exportVideo(): Promise<Job> {
  await page.getByRole("button", { name: "Export video" }).click();
  await page.getByRole("button", { name: "Export", exact: true }).click();
  await expect(page).toHaveURL(/\/jobs\//);
  const job = await finished();
  // An export of the whole video is told of as that video, and is not edited again.
  expect(job.kind).toBe("edit_full");
  await expect(page.getByRole("link", { name: "Open in editor" })).toHaveCount(0);
  return job;
}

test("sign up, confirm by the emailed link, sign in", async () => {
  const email = `editfull-${Date.now()}@example.com`;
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
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible();
});

test("a recording is cut tight, changed in the editor by what was cut, and exported", async () => {
  const made = await edit("Normal", "Tall (9:16)");
  await checkVideo(made, [720, 1280]);
  await openEditor();
  await expect(page.getByRole("radio", { name: "Normal" })).toBeChecked();
  const list = page.getByRole("group", { name: "Cuts" });
  for (const reason of ["Filler word", "Pause", "Repeated take"]) await expect(list).toContainText(reason);
  // The edit is what the engine made.
  const atNormal = await length();
  expect(Math.abs(atNormal - made.clips[0]!.seconds)).toBeLessThan(1);
  const normal = await howMany();
  await expect(word("like,").first()).toBeVisible();

  await page.getByRole("radio", { name: "Cut more" }).check();
  await expect(word("like,")).toHaveCount(0);
  await saved();
  expect(await howMany()).toBeGreaterThan(normal);
  expect(await length()).toBeLessThan(atNormal);
  await page.getByRole("radio", { name: "Cut less" }).check();
  await expect(word("like,").first()).toBeVisible();
  await saved();
  expect(await howMany()).toBeLessThan(normal);
  await page.getByRole("radio", { name: "Normal" }).check();
  await expect.poll(length).toBeCloseTo(atNormal, 1);
  await saved();

  // One pause brought back, and the video is that much longer.
  const pause = cuts().filter({ hasText: "Pause" }).first();
  await pause.getByRole("button", { name: "Bring back" }).click();
  await expect(pause.getByRole("button", { name: "Cut again" })).toBeVisible();
  await saved();
  const changed = await length();
  expect(changed).toBeGreaterThan(atNormal + 0.3);
  expect(await colour(made, 0.5)).toBe("blue");

  // The last part, from the recording's second half, is dragged to the front: the export plays the parts in that order.
  // (The cuts are far down the page, and a mouse does not scroll to what it drags. In the middle of the window, clear of what stays at its edges.)
  await page.locator(".timeline").evaluate((bar) => bar.scrollIntoView({ block: "center" }));
  const bar = (await page.locator(".timeline").boundingBox())!;
  const last = page.locator(".timeline-part").last();
  const was = (await last.locator(".timeline-label").getAttribute("aria-label"))!.split(", ")[1];
  const from = (await last.boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(bar.x + 2, from.y + from.height / 2, { steps: 10 });
  await page.mouse.up();
  await expect(page.getByRole("button", { name: /^Part 1,/ })).toHaveAccessibleName(`Part 1, ${was}`);
  await saved();
  expect(await length()).toBeCloseTo(changed, 1);

  const exported = await exportVideo();
  expect(Math.abs(exported.clips[0]!.seconds - changed)).toBeLessThan(1);
  await checkVideo(exported, [720, 1280]);
  expect(await colour(exported, 0.5)).toBe("red");
  // Then what was the start of the video, which is from the recording's first half.
  expect(await colour(exported, Number.parseFloat(was!) + 1)).toBe("blue");
});

test("a wide video, cut hard, is edited and exported at 1920 x 1080", async () => {
  const made = await edit("Strong", "Wide (16:9)");
  await checkVideo(made, [1920, 1080]);
  await openEditor();
  await expect(page.getByRole("radio", { name: "Cut more" })).toBeChecked();
  if (!(await cuts().first().isVisible())) await kinds().first().getByRole("button").click();
  const first = cuts().first();
  await first.getByRole("button", { name: "Bring back" }).click();
  await expect(first.getByRole("button", { name: "Cut again" })).toBeVisible();
  await saved();
  const changed = await length();
  const exported = await exportVideo();
  expect(Math.abs(exported.clips[0]!.seconds - changed)).toBeLessThan(1);
  await checkVideo(exported, [1920, 1080]);
});
