import { writeFileSync } from "node:fs";
import { API, chooseClips, confirm, emailLink, expect, newAccount, newEmail, PASSWORD, INVITE, shot, signIn, test, WEB } from "./fixtures.ts";

test("sign up, verify, paste a link, see the price, wait, preview and download", async ({ page }) => {
  const email = newEmail();
  await page.goto(`${WEB}/`);
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await shot(page, "sign-in");
  await page.getByRole("link", { name: "Create an account" }).click();
  await page.getByLabel("Invite code").fill(INVITE);
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(PASSWORD);
  await shot(page, "sign-up");
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page.getByRole("heading", { name: "Check your email" })).toBeVisible();
  await shot(page, "check-email");

  await page.goto(`${WEB}${await emailLink(page, email, "verify")}`);
  await expect(page.getByRole("heading", { name: "Confirm your email" })).toBeVisible();
  // The one-time token is gone from the address at once.
  await expect(page).toHaveURL(`${WEB}/verify`);
  await confirm(page);
  await expect(page.getByRole("heading", { name: "Email verified" })).toBeVisible();
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await signIn(page, email);

  await page.getByLabel("YouTube link").fill("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
  await expect(page.getByText(/^\d+ credits$/).first()).toBeVisible();
  await expect(page.getByText(/ready in/)).toBeVisible();
  await shot(page, "price");
  await page.getByRole("button", { name: "Make clips" }).click();
  await expect(page).toHaveURL(/\/jobs\//);

  if (!API) await expect(page.getByRole("heading", { name: /in line$/ })).toBeVisible();
  await shot(page, "in-line");
  await expect(page.getByRole("heading", { name: "Making your clips" })).toBeVisible({ timeout: 60_000 });
  await expect(page.getByText(/left$/)).toBeVisible();
  // The first clips show while the rest are still being made.
  if (!API) await expect(page.getByRole("heading", { name: /clips? so far$/ })).toBeVisible({ timeout: 30_000 });
  await shot(page, "first-clips");
  await expect(page.getByRole("heading", { name: "Making your clips" })).toHaveCount(0, { timeout: 90_000 });
  await expect(page.getByRole("heading", { name: /^\d+ clips?$/ })).toBeVisible();

  // The fake engine behind a real API writes clips that are not playable.
  const video = page.locator("video").first();
  if (!API) await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.readyState)).toBeGreaterThan(0);
  await shot(page, "clips");
  const download = page.waitForEvent("download");
  await page.getByRole("link", { name: "Download" }).first().click();
  expect((await download).suggestedFilename()).toMatch(/\.mp4$/);

  // The job is still there from Home, and after a reload.
  await page.getByRole("link", { name: "Home" }).click();
  await expect(page.getByText("Ready")).toBeVisible();
  await shot(page, "home");
  await page.reload();
  await page.locator("a.video-row").first().click();
  await expect(page.getByRole("link", { name: "Download" }).first()).toBeVisible();

  await page.getByRole("link", { name: "Account", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Account" })).toBeVisible();
  await shot(page, "account");
  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
});

test("a job can be canceled", async ({ page }) => {
  test.skip(!!API, "the API's fake engine can finish before anyone presses Cancel");
  await newAccount(page);
  await page.getByLabel("YouTube link").fill("https://youtu.be/dQw4w9WgXcQ");
  await page.getByRole("button", { name: "Make clips" }).click();
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByText("You canceled this video.")).toBeVisible();
});

test("a phone-sized screen", async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 700 });
  await newAccount(page);
  await page.getByLabel("YouTube link").fill("https://youtu.be/dQw4w9WgXcQ");
  await expect(page.getByText(/ready in/)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  await shot(page, "phone-home");
});

// Also against a real API: its part size, the browser's PUTs to its storage with CORS and ETags, and its look at what arrived.
test("a video file from the computer becomes clips", async ({ page }, info) => {
  await newAccount(page);
  // An MP4's first bytes, then nothing playable: two parts of a real API's 16 MB.
  const video = Buffer.alloc(17 * 1024 * 1024, 7);
  video.set([0, 0, 0, 24, ...Buffer.from("ftypisom")]);
  writeFileSync(info.outputPath("talk.mp4"), video);
  await page.getByLabel("Video file").setInputFiles(info.outputPath("talk.mp4"));
  await expect(page.getByText("Uploaded")).toBeVisible({ timeout: 60_000 });
  await chooseClips(page);
  await expect(page.getByText(/^\d+ credits$/).first()).toBeVisible();
  await page.getByRole("button", { name: "Make clips" }).click();
  await expect(page.getByRole("heading", { name: "talk.mp4" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Download" }).first()).toBeVisible({ timeout: 90_000 });
});
