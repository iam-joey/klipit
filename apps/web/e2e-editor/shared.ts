import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, type Page } from "@playwright/test";

// The preview's video: the sample clip's stretch of its made-up source, as a test picture with a tone. Made here (with ffmpeg) and served by the dev
// server. H.264 in an MP4 as the engine writes it, except for Chromium's test build, which cannot play that.
export const media = (browser: string) => `test-results/editor-media/sample-${browser}.${browser === "chromium" ? "webm" : "mp4"}`;

/** Makes the video for a browser; false when there is no ffmpeg here, and the editor is tried with no picture behind the words. */
export function makeMedia(browser: string): boolean {
  const file = join(dirname(fileURLToPath(import.meta.url)), "..", media(browser));
  mkdirSync(dirname(file), { recursive: true });
  const coded = browser === "chromium" ? ["-c:v", "libvpx", "-c:a", "libopus"] : ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-movflags", "+faststart"];
  try {
    execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=854x480:rate=30:duration=32", "-f", "lavfi", "-i", "sine=duration=32", ...coded, "-b:v", "600k", "-g", "30", file]);
    return true;
  } catch {
    return false;
  }
}

/** Signs in to the stand-in, makes a video's clips and opens the first in the editor; errors of the page are collected. */
export async function openEditor(page: Page, browser: string, video: boolean): Promise<string[]> {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(`/?mock${video ? `&video=/${media(browser)}` : ""}`);
  await page.getByLabel("Email").fill("me@example.com");
  await page.getByLabel("Password").fill("correct horse battery");
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.getByLabel("YouTube link").fill("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
  await page.getByRole("button", { name: "Make clips" }).click();
  await page.getByRole("link", { name: "Edit", exact: true }).first().click({ timeout: 60_000 });
  await expect(page.getByRole("heading", { name: "Edit clip 1" })).toBeVisible({ timeout: 60_000 });
  return errors;
}

/** How many of a canvas's pixels have something drawn on them. */
export const drawn = (page: Page, selector: string) =>
  page.locator(selector).evaluate((canvas: HTMLCanvasElement) => {
    const { data } = canvas.getContext("2d")!.getImageData(0, 0, canvas.width, canvas.height);
    let count = 0;
    for (let at = 3; at < data.length; at += 4) if (data[at]! > 0) count++;
    return count;
  });

/** Where the hidden video is, in seconds of the source; -1 while it is still getting there. */
export const sourceTime = (page: Page) => page.locator("video.studio-source").evaluate((element: HTMLVideoElement) => (element.seeking || element.readyState < 2 ? -1 : element.currentTime));

/** Nothing sticks out of the window sideways. */
export const fitsAcross = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
