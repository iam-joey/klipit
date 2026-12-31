import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";

// The preview's video: the sample clip's stretch of its made-up source, as a test picture. Made here (with ffmpeg) and served by the dev server.
const VIDEO = "test-results/editor-media/sample.webm";
let video = false;

test.beforeAll(() => {
  const file = join(dirname(fileURLToPath(import.meta.url)), "..", VIDEO);
  mkdirSync(dirname(file), { recursive: true });
  try {
    execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30:duration=32", "-c:v", "libvpx", "-b:v", "300k", "-g", "30", file]);
    video = true;
  } catch {
    // No ffmpeg here: the editor is tried with no picture behind the words.
  }
});

test("open a finished clip, cut it, fix a word, undo, and export", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(`/?mock${video ? `&video=/${VIDEO}` : ""}`);
  await page.getByLabel("Email").fill("me@example.com");
  await page.getByLabel("Password").fill("correct horse battery");
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByLabel("YouTube link").fill("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
  await page.getByRole("button", { name: "Make clips" }).click();
  await page.getByRole("link", { name: "Edit", exact: true }).first().click({ timeout: 60_000 });

  await expect(page.getByRole("heading", { name: "Edit clip 1" })).toBeVisible();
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

  // It waits for Play, then moves.
  const time = page.getByText(/of 0:19\.0$/);
  await expect(time).toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press(" ");
  await expect(time).not.toHaveText("0:00.0 of 0:19.0");
  await page.keyboard.press(" ");

  // A click on the bar goes there; cut in two, delete the second half of the first part.
  const bar = page.locator(".timeline");
  const box = (await bar.boundingBox())!;
  await page.mouse.click(box.x + box.width * 0.25, box.y + 6);
  await expect(time).toHaveText(/^0:0[45]\./);
  await page.getByRole("button", { name: "Cut in two here" }).click();
  await expect(parts).toHaveCount(3);
  await page.screenshot({ path: "test-results/editor-media/cut.png" });
  await page.getByRole("button", { name: "Delete part" }).click();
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

  await page.getByRole("button", { name: "Most", exact: true }).click();
  await page.getByLabel('Caption for "Most"').fill("Many");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("button", { name: "Many", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("button", { name: "Most", exact: true })).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+z");
  await expect(page.getByRole("button", { name: "Many", exact: true })).toBeVisible();
  await page.screenshot({ path: "test-results/editor-media/editor.png", fullPage: true });

  await page.getByRole("button", { name: "Export video" }).click();
  await page.getByRole("button", { name: "Export", exact: true }).click();
  await expect(page).toHaveURL(/\/jobs\//);
  expect(errors).toEqual([]);
});
