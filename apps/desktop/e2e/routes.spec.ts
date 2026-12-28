import { api, chooseVideoAndFind, expect, test, waitForClips } from "./fixtures";

test("every page has its own address: a video, a clip, reload keeps the page, Back retraces", async ({ signedIn: page }) => {
  // Home -> a video: the address names it as soon as it is known.
  await expect(page).toHaveURL(/\/$/);
  await chooseVideoAndFind(page);
  await expect(page).toHaveURL(/\/videos\/[\w.-]+$/);
  await waitForClips(page);
  const videoAddress = new URL(page.url()).pathname;
  // Once the engine has said the video's key, the address is the key's (not `job.<n>`).
  await expect(page).toHaveURL(/\/videos\/(?!job\.)[\w-]+$/);
  const videoUrl = page.url();

  // The video page survives a reload (a deep link loads its data).
  await page.reload();
  await waitForClips(page);
  expect(page.url()).toBe(videoUrl);
  void videoAddress;

  // A clip opens on a page of its own: /clips/<video key>.<clip id>.
  await page.getByRole("button", { name: /^Open Test clip/ }).first().click();
  await expect(page).toHaveURL(/\/clips\/[\w-]+\.[\w.-]+$/);
  await expect(page.getByRole("heading", { level: 1, name: /^Test clip/ })).toBeVisible();
  await expect(page.getByRole("article")).toHaveCount(1);
  const clipUrl = page.url();

  // Reload keeps it.
  await page.reload();
  await expect(page.getByRole("heading", { level: 1, name: /^Test clip/ })).toBeVisible();
  expect(page.url()).toBe(clipUrl);

  // Back goes to the video page, then Home; Forward comes again.
  await page.goBack();
  await expect(page).toHaveURL(videoUrl);
  await waitForClips(page);
  await page.goBack();
  await expect(page).toHaveURL(/\/$/);
  await page.goForward();
  await expect(page).toHaveURL(videoUrl);

  // My clips lists the clip, and its row is a link to the clip's page.
  await page.getByRole("link", { name: "My clips" }).click();
  await expect(page).toHaveURL(/\/clips$/);
  await expect(page.getByRole("link", { name: /^Test clip/ }).first()).toHaveAttribute("href", /^\/clips\/[\w-]+\.[\w.-]+$/);
  await expect(page.getByRole("link", { name: "My clips" })).toHaveAttribute("aria-current", "page");
  expect((await api<unknown[]>("list_clips")).length).toBeGreaterThan(0);

  // The other pages, by address; and an address that is not a page.
  for (const [path, heading] of [["/posted", "Posted"], ["/styles", "Styles"], ["/settings", "Settings"], ["/library", "Library"]] as const) {
    await page.goto(path);
    await expect(page.getByRole("heading", { name: heading, level: 1 })).toBeVisible();
  }
  await page.goto("/no/such/page");
  await expect(page.getByRole("heading", { name: "Page not found" })).toBeVisible();
  await page.getByRole("link", { name: "Go to Home" }).click();
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
});
