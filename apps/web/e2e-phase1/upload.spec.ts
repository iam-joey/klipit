import { writeFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import { API, chooseClips, expect, FILES, newAccount, shot, test } from "./fixtures.ts";

// The faults are put between the page and the mock's storage; a real API's storage and part size are its own.
test.skip(!!API, "cuts the mock storage's parts");

/** A 3.5 MB "video" in 1 MB parts: the storage only counts its bytes. */
function videoFile(path: string): string {
  writeFileSync(path, Buffer.alloc(3.5 * 1024 * 1024, 7));
  return path;
}

/** Cuts the PUTs of one part until `mend` is called; notes every part that gets through. */
async function faulty(page: Page, broken: number) {
  let cut = true;
  const sent: number[] = [];
  await page.route(`${FILES}/parts/**`, (route) => {
    const n = Number(new URL(route.request().url()).pathname.split("/").pop());
    if (route.request().method() === "PUT" && n === broken && cut) return route.abort("internetdisconnected");
    if (route.request().method() === "PUT") sent.push(n);
    return route.continue();
  });
  return { sent, mend: () => (cut = false) };
}

test("upload a video through a dropped connection, then make clips from it", async ({ page }, info) => {
  await newAccount(page);
  const network = await faulty(page, 2);
  await page.getByLabel("Video file").setInputFiles(videoFile(info.outputPath("talk.mp4")));
  await expect(page.getByText("Connection lost. The upload goes on by itself.")).toBeVisible();
  await expect(page.getByRole("progressbar", { name: "Uploading talk.mp4" })).toBeVisible();
  await shot(page, "upload-waiting");
  network.mend();
  await expect(page.getByText("Uploaded")).toBeVisible({ timeout: 30_000 });
  expect([...network.sent].sort()).toEqual([1, 2, 3, 4]);
  await chooseClips(page);
  await expect(page.getByText("Up to 8 credits", { exact: true })).toBeVisible();
  await shot(page, "upload-done");
  await page.getByRole("button", { name: "Make clips" }).click();
  await expect(page.getByRole("heading", { name: "talk.mp4" })).toBeVisible();
});

test("a reload in the middle: the same file goes on where it stopped", async ({ page }, info) => {
  await newAccount(page);
  const network = await faulty(page, 3);
  const file = videoFile(info.outputPath("long.mp4"));
  await page.getByLabel("Video file").setInputFiles(file);
  await expect.poll(() => [...network.sent].sort()).toEqual([1, 2, 4]);
  // Leaving in the middle of an upload asks first.
  page.once("dialog", (dialog) => void dialog.accept());
  await page.reload();
  network.sent.length = 0;
  network.mend();
  await page.getByLabel("Video file").setInputFiles(file);
  await expect(page.getByText("Uploaded")).toBeVisible({ timeout: 30_000 });
  expect(network.sent).toEqual([3]);
});

test("a file that is not a video is refused before anything is sent", async ({ page }, info) => {
  await newAccount(page);
  const path = info.outputPath("notes.txt");
  writeFileSync(path, "hello");
  await page.getByLabel("Video file").setInputFiles(path);
  await expect(page.getByRole("alert")).toContainText("not a video");
  await shot(page, "bad-file");
});
