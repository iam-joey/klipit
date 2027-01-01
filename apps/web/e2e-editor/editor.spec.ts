import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";

// The preview's video: the sample clip's stretch of its made-up source, as a test picture with a tone. Made here (with ffmpeg) and served by the dev
// server. H.264 in an MP4 as the engine writes it, except for Chromium's test build, which cannot play that.
const media = (browser: string) => `test-results/editor-media/sample-${browser}.${browser === "chromium" ? "webm" : "mp4"}`;
let video = false;

test.beforeAll(({ browserName }) => {
  const file = join(dirname(fileURLToPath(import.meta.url)), "..", media(browserName));
  mkdirSync(dirname(file), { recursive: true });
  const coded = browserName === "chromium" ? ["-c:v", "libvpx", "-c:a", "libopus"] : ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart"];
  try {
    execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=854x480:rate=30:duration=32", "-f", "lavfi", "-i", "sine=duration=32", ...coded, "-b:v", "600k", "-g", "30", file]);
    video = true;
  } catch {
    // No ffmpeg here: the editor is tried with no picture behind the words.
  }
});

/** Signs in to the stand-in, makes a video's clips and opens the first in the editor; errors of the page are collected. */
async function openEditor(page: Page, browser: string): Promise<string[]> {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(`/?mock${video ? `&video=/${media(browser)}` : ""}`);
  await page.getByLabel("Email").fill("me@example.com");
  await page.getByLabel("Password").fill("correct horse battery");
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByLabel("YouTube link").fill("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
  await page.getByRole("button", { name: "Make clips" }).click();
  await page.getByRole("link", { name: "Edit", exact: true }).first().click({ timeout: 60_000 });
  await expect(page.getByRole("heading", { name: "Edit clip 1" })).toBeVisible();
  return errors;
}

/** How many of a canvas's pixels have something drawn on them. */
const drawn = (page: Page, selector: string) =>
  page.locator(selector).evaluate((canvas: HTMLCanvasElement) => {
    const { data } = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height);
    let count = 0;
    for (let at = 3; at < data.length; at += 4) if (data[at]! > 0) count++;
    return count;
  });

/** Where the hidden video is, in seconds of the source; -1 while it is still getting there. */
const sourceTime = (page: Page) => page.locator("video.studio-source").evaluate((element: HTMLVideoElement) => (element.seeking || element.readyState < 2 ? -1 : element.currentTime));

/** Nothing sticks out of the window sideways. */
const fitsAcross = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

test("open a finished clip, cut it, fix a word, undo, and export", async ({ page, browserName }) => {
  const errors = await openEditor(page, browserName);
  const parts = page.getByRole("button", { name: /^Part \d/ });
  await expect(parts).toHaveCount(2);
  const picture = page.getByRole("img", { name: /^The clip/ });
  await expect(picture).toBeVisible();
  if (video) {
    // The video is really drawn: the middle of the picture is no longer black.
    await expect
      .poll(() => picture.evaluate((canvas: HTMLCanvasElement) => canvas.getContext("2d")!.getImageData(canvas.width / 2, canvas.height / 3, 1, 1).data.slice(0, 3).reduce((sum, value) => sum + value, 0)))
      .toBeGreaterThan(30);
  }
  // The captions' own fonts are loaded.
  await expect.poll(() => page.evaluate(() => [...document.fonts].filter((font) => font.status === "loaded").length)).toBeGreaterThan(3);

  // It waits for Play, then moves.
  const time = page.getByText(/of 0:19\.0$/);
  await expect(time).toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press(" ");
  await expect(time).not.toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press(" ");

  // The keys: steps, the sound, the list of keys.
  await page.getByRole("button", { name: "Part 1," }).press("Enter");
  await expect(time).toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press("ArrowRight");
  await expect(time).toHaveText(/^0:02\.0 /);
  // The title and the words are drawn over the picture.
  await expect.poll(() => drawn(page, "canvas.studio-captions")).toBeGreaterThan(1000);
  await page.keyboard.press("Shift+ArrowRight");
  await expect(time).toHaveText(/^0:12\.0 /);
  // (Across the pause that was taken out: 12 seconds of the clip are 22.8 of the source.)
  if (video) await expect.poll(async () => Math.abs((await sourceTime(page)) - 22.8)).toBeLessThan(0.15);
  await page.keyboard.press("Shift+ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await expect(time).toHaveText(/^0:00\.0 /);
  if (video) {
    await page.keyboard.press("m");
    await expect(page.getByRole("button", { name: "Sound on" })).toBeVisible();
    await page.keyboard.press("m");
  }
  await page.keyboard.press("?");
  await expect(page.getByRole("dialog")).toContainText("Cut in two here");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // A click on the bar goes there, and the video with it; cut in two, delete the second half of the first part.
  const bar = page.locator(".timeline");
  const box = (await bar.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.25, box.y + 6);
  await expect(time).toHaveText(/^0:0[45]\./);
  if (video) await expect.poll(async () => Math.abs((await sourceTime(page)) - 14.75)).toBeLessThan(0.3);
  await page.keyboard.press("s");
  await expect(parts).toHaveCount(3);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-cut.png` });
  await page.keyboard.press("Delete");
  await expect(parts).toHaveCount(2);

  // Drag the end of the part the player is in.
  await page.mouse.click(box.x + box.width * 0.05, box.y + 6);
  const end = page.getByRole("slider", { name: "End of part 1" });
  const before = Number(await end.getAttribute("aria-valuenow"));
  const handle = (await end.boundingBox())!;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x - box.width * 0.1, handle.y + handle.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => Number(await end.getAttribute("aria-valuenow"))).toBeLessThan(before);

  await page.getByRole("button", { name: "Most", exact: true }).dblclick();
  await page.getByLabel('Caption for "Most"').fill("Many");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("button", { name: "Many", exact: true })).toBeVisible();
  await page.keyboard.press("ControlOrMeta+z");
  await expect(page.getByRole("button", { name: "Most", exact: true })).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+z");
  await expect(page.getByRole("button", { name: "Many", exact: true })).toBeVisible();

  // By the words: drag over two of them, cut them with the key, bring them back, and cut harder.
  const word = (name: string) => page.getByRole("button", { name, exact: true });
  await word("two").scrollIntoViewIfNeeded();
  const from = (await word("Do").boundingBox())!;
  const to = (await word("two").boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(page.locator(".word[aria-pressed=true]")).toHaveText(["Do", "two"]);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-words-chosen.png` });
  await page.keyboard.press("Delete");
  await expect(word("Do")).toHaveCount(0);
  const cuts = page.getByRole("list", { name: "Cuts" });
  await cuts.getByRole("listitem").filter({ hasText: "Cut by you" }).getByRole("button", { name: "Bring back" }).click();
  await expect(word("Do")).toBeVisible();
  await page.getByRole("radio", { name: "Strong" }).check();
  await expect(word("Only")).toHaveCount(0);
  await expect(cuts).toContainText("Repeated take");
  await page.screenshot({ path: `test-results/editor-media/${browserName}-what-was-cut.png`, fullPage: true });
  await page.getByRole("radio", { name: "Normal" }).check();
  await expect(word("Only")).toBeVisible();

  // The AI box (the stand-in's): working, a suggestion shown and discarded, then asked again, applied and undone.
  await page.getByLabel("What should the AI change?").fill("remove the last part");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Working…")).toBeVisible();
  await expect(page.getByText("Suggestion: Removed the last part.")).toBeVisible();
  await expect(parts).toHaveCount(1);
  await expect(page.getByRole("button", { name: "Export video" })).toBeDisabled();
  await page.screenshot({ path: `test-results/editor-media/${browserName}-suggestion.png` });
  await page.getByRole("button", { name: "Discard" }).click();
  await expect(parts).toHaveCount(2);
  await page.getByRole("button", { name: "Ask", exact: true }).click();
  await page.getByRole("button", { name: "Apply" }).click();
  await expect(page.getByText("Applied: Removed the last part.")).toBeVisible();
  await expect(parts).toHaveCount(1);
  await page.getByRole("button", { name: "Undo this" }).click();
  await expect(parts).toHaveCount(2);
  await page.screenshot({ path: `test-results/editor-media/${browserName}-editor.png`, fullPage: true });

  await page.getByRole("button", { name: "Export video" }).click();
  await page.getByRole("button", { name: "Export", exact: true }).click();
  await expect(page).toHaveURL(/\/jobs\//);
  expect(errors).toEqual([]);
});

test.describe("on a tablet held upright", () => {
  test.use({ viewport: { width: 820, height: 1180 }, hasTouch: true });

  test("has everything in one column, with the picture kept in sight", async ({ page, browserName }) => {
    const errors = await openEditor(page, browserName);
    await expect(page.getByRole("button", { name: "Cut in two here" })).toBeVisible();
    await expect(page.getByLabel("What should the AI change?")).toBeAttached();
    expect(await fitsAcross(page)).toBe(true);
    await page.screenshot({ path: `test-results/editor-media/${browserName}-tablet.png` });
    // Scrolled down to the words, the picture is still on the screen.
    await page.getByRole("button", { name: "started." }).scrollIntoViewIfNeeded();
    await expect(page.getByRole("img", { name: /^The clip/ })).toBeInViewport({ ratio: 0.9 });
    await page.getByRole("button", { name: "Most", exact: true }).tap();
    await page.getByRole("button", { name: "Fix word" }).tap();
    await expect(page.getByLabel('Caption for "Most"')).toBeVisible();
    await page.screenshot({ path: `test-results/editor-media/${browserName}-tablet-words.png` });
    expect(errors).toEqual([]);
  });
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 780 }, hasTouch: true });

  test("trims and fixes caption words", async ({ page, browserName }) => {
    const errors = await openEditor(page, browserName);
    await expect(page.getByRole("button", { name: "Cut in two here" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Delete part" })).toHaveCount(0);
    await expect(page.getByLabel("Caption style")).toHaveCount(0);
    expect(await fitsAcross(page)).toBe(true);

    const bar = page.locator(".timeline");
    await bar.scrollIntoViewIfNeeded();
    const end = page.getByRole("slider", { name: "End of part 1" });
    const before = Number(await end.getAttribute("aria-valuenow"));
    const [box, handle] = [(await bar.boundingBox())!, (await end.boundingBox())!];
    // Wide enough for a finger.
    expect(handle.width).toBeGreaterThanOrEqual(24);
    await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
    await page.mouse.down();
    await page.mouse.move(handle.x - box.width * 0.1, handle.y + handle.height / 2, { steps: 5 });
    await page.mouse.up();
    await expect.poll(async () => Number(await end.getAttribute("aria-valuenow"))).toBeLessThan(before);
    await page.screenshot({ path: `test-results/editor-media/${browserName}-phone.png` });

    await page.getByRole("button", { name: "Most", exact: true }).tap();
    await page.getByRole("button", { name: "Fix word" }).tap();
    await page.getByLabel('Caption for "Most"').fill("Many");
    await page.getByRole("button", { name: "Save" }).tap();
    await expect(page.getByRole("button", { name: "Many", exact: true })).toBeVisible();
    await page.screenshot({ path: `test-results/editor-media/${browserName}-phone-full.png`, fullPage: true });
    expect(await fitsAcross(page)).toBe(true);
    expect(errors).toEqual([]);
  });
});
