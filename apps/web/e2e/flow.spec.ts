import { readFileSync } from "node:fs";
import { chooseVideoAndFind, expect, test, VIDEO, waitForClips } from "./fixtures";

test("upload by the file chooser, find clips with live progress, play a clip, export and download it", async ({ signedIn: page, streams }) => {
  const uploads: number[] = [];
  page.on("response", (response) => response.url().endsWith("/api/upload") && uploads.push(response.status()));

  await chooseVideoAndFind(page);
  expect(uploads).toEqual([200]);

  // The job's progress bars (one per step, named) move forward only, and the words appear while the job is still running
  // (they come on the event stream).
  const heading = page.getByText("Finding your clips");
  await expect(heading).toBeVisible();
  const seen = new Map<string, number[]>();
  let wordsWhileRunning = false;
  const began = Date.now();
  while (Date.now() - began < 90_000 && (await heading.isVisible())) {
    const bars = await page.evaluate(() => [...document.querySelectorAll('[role="progressbar"]')].map((bar) => [bar.getAttribute("aria-label") ?? "", Number(bar.getAttribute("aria-valuenow"))] as const));
    for (const [label, value] of bars) seen.set(label, [...(seen.get(label) ?? []), value]);
    wordsWhileRunning ||= await page.getByText(/The first guest noticed/).first().isVisible();
    await page.waitForTimeout(300);
  }
  expect(seen.size).toBeGreaterThanOrEqual(2);
  for (const [label, values] of seen) expect(values, label).toEqual([...values].sort((a, b) => a - b));
  expect(Math.max(...[...seen.values()].flat())).toBeGreaterThan(10);
  expect(wordsWhileRunning).toBe(true);
  expect(streams.length).toBe(1);

  await waitForClips(page);
  await expect(page.getByText("Test clip from sentence 2").first()).toBeVisible();

  // The clip plays: its address answers a byte range (so seeking works) and the browser reads a length from it.
  const video = page.getByLabel(/^Preview of Test clip/);
  const src = await video.getAttribute("src");
  expect(src).toContain("/api/file?path=");
  const ranged = await page.request.get(src!, { headers: { Range: "bytes=0-99" } });
  expect(ranged.status()).toBe(206);
  expect(ranged.headers()["content-range"]).toMatch(/^bytes 0-99\//);
  expect(ranged.headers()["accept-ranges"]).toBe("bytes");
  expect(ranged.headers()["content-type"]).toContain("video");
  await video.evaluate((element: HTMLVideoElement) => {
    element.preload = "auto";
    element.load();
  });
  await expect.poll(() => video.evaluate((element: HTMLVideoElement) => element.duration), { timeout: 30_000 }).toBeGreaterThan(1);
  await expect.poll(() => video.evaluate((element: HTMLVideoElement) => element.error?.code ?? 0)).toBe(0);

  // Export, then download: a link with the file's name, answered 200 with an attachment header.
  await page.getByRole("checkbox", { name: /^Export Test clip/ }).check();
  await page.getByRole("button", { name: /^Export selected/ }).click();
  await page.getByRole("button", { name: "Export", exact: true }).click();
  const link = page.getByRole("link", { name: /^Download Test clip/ }).first();
  await expect(link).toBeVisible({ timeout: 90_000 });
  const href = await link.getAttribute("href");
  expect(href).toContain("download=1");
  // Pressed in the browser it is a download with the clip's own name.
  const [download] = await Promise.all([page.waitForEvent("download"), link.click()]);
  expect(download.suggestedFilename()).toMatch(/\.mp4$/);
  const file = await page.request.get(href!);
  expect(file.status()).toBe(200);
  expect(file.headers()["content-disposition"]).toMatch(/^attachment; filename=.*\.mp4/);
  expect((await file.body()).length).toBeGreaterThan(10_000);
});

test("a video dropped on the page is uploaded with a progress bar and fills the link box", async ({ signedIn: page }) => {
  // A file big enough that its upload is seen: the test video with padding after it (players ignore what follows the last box).
  const bytes = Buffer.concat([readFileSync(VIDEO), Buffer.alloc(60 * 1024 * 1024)]);
  await page.evaluate(() => {
    (window as unknown as { __uploading: string[] }).__uploading = [];
    new MutationObserver(() => {
      const text = document.querySelector('[role="status"]')?.textContent ?? "";
      if (text.startsWith("Uploading")) (window as unknown as { __uploading: string[] }).__uploading.push(text);
    }).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
  await page.evaluate(async (base64: string) => {
    const binary = atob(base64);
    const data = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) data[i] = binary.charCodeAt(i);
    const transfer = new DataTransfer();
    transfer.items.add(new File([data], "dropped.mp4", { type: "video/mp4" }));
    for (const type of ["dragenter", "dragover", "drop"]) window.dispatchEvent(new DragEvent(type, { dataTransfer: transfer, bubbles: true, cancelable: true }));
  }, bytes.toString("base64"));
  await expect(page.getByLabel("Video link")).toHaveValue(/dropped\.mp4$/, { timeout: 60_000 });
  const lines = await page.evaluate(() => (window as unknown as { __uploading: string[] }).__uploading);
  expect(lines.length).toBeGreaterThan(0);
  expect(lines.some((line) => /Uploading dropped\.mp4/.test(line))).toBe(true);
});
