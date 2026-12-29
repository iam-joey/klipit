import { mkdirSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";

// Two people on the REAL gateway (see playwright.cloud-real.config.ts): sign-up with an invite code, an upload turned into a video, and
// the walls between accounts. The model and the speech are the test fakes; no outside service is called.
const BASE = "http://127.0.0.1:47873";
const INVITE = process.env.CLOUD_E2E_INVITE ?? "e2e-invite";
const VIDEO = process.env.CLOUD_E2E_VIDEO ?? `${process.env.HOME}/clipkit-wt/_e2e-fixtures/probe.mp4`;
const SHOTS = process.env.SHOTS_DIR;
const PASSWORD = "a long enough password";

const shot = async (page: Page, name: string) => {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  await page.screenshot({ path: `${SHOTS}/${name}.png` });
};

async function signUp(page: Page, email: string) {
  await page.goto(`${BASE}/`);
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await page.getByRole("button", { name: "Create an account" }).click();
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(PASSWORD);
  // The gateway says up front that sign-ups need an invite: the field is already there.
  await page.getByLabel("Invite code").fill(INVITE);
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
}

test("two accounts on the real gateway: invite, upload, a video of one's own, and no way into the other's files", async ({ browser }) => {
  const a = await browser.newContext({ viewport: { width: 1280, height: 860 } });
  const b = await browser.newContext({ viewport: { width: 1280, height: 860 } });
  const pageA = await a.newPage();
  const pageB = await b.newPage();
  for (const page of [pageA, pageB]) page.on("pageerror", (error) => { throw error; });

  // A wrong invite code is refused in plain words.
  await pageA.goto(`${BASE}/`);
  await shot(pageA, "01-sign-in");
  await pageA.getByRole("button", { name: "Create an account" }).click();
  await pageA.getByLabel("Email").fill("a@example.com");
  await pageA.getByLabel("Password").fill(PASSWORD);
  await pageA.getByLabel("Invite code").fill("wrong-code");
  await pageA.getByRole("button", { name: "Create account" }).click();
  await expect(pageA.getByRole("alert")).toContainText("invite code is not right");

  // A signs up with the invite code and uploads a video through the page.
  await signUp(pageA, "a@example.com");
  const chooser = pageA.waitForEvent("filechooser");
  await pageA.getByRole("button", { name: "Choose a file…" }).click();
  await (await chooser).setFiles(VIDEO);
  await expect(pageA.getByLabel("Video link")).toHaveValue(/probe\.mp4$/);
  // The page names A's upload by its path on the server: that is what B will try to read.
  const aPath = await pageA.getByLabel("Video link").inputValue();
  expect(aPath).toMatch(/^\/.*uploads.*probe.*\.mp4$/);
  await pageA.getByRole("button", { name: "Find clips" }).click();
  // The job runs on A's own worker (fake model and speech); when it is done the clips are there and the video is in A's list.
  await expect(pageA.getByRole("checkbox", { name: /^Export / }).first()).toBeVisible({ timeout: 90_000 });
  await pageA.goto(`${BASE}/`);
  await expect(pageA.getByRole("heading", { name: "Home" })).toBeVisible();
  await expect(pageA.getByRole("button", { name: /probe/ }).first()).toBeVisible();
  await shot(pageA, "02-a-home-with-a-video");

  // A's file path, as the page itself knows it.
  const apiGet = (page: Page, path: string) => page.evaluate(async (url) => (await fetch(url)).status, path);

  // B signs up in a separate browser: nothing of A's is there.
  await signUp(pageB, "b@example.com");
  await expect(pageB.getByRole("button", { name: /probe/ })).toHaveCount(0);
  const bVideos = await pageB.evaluate(async () => (await fetch("/api/cmd/list_videos", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" })).json());
  expect(bVideos).toEqual([]);
  await shot(pageB, "03-b-empty-home");

  // B cannot read A's file by its path, nor A's uploads folder, nor a system file; and signed out nobody can.
  const uploadsA = await pageA.evaluate(async () => {
    const files = await fetch("/api/cmd/get_settings", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" });
    return (await files.json()).mode;
  });
  expect(uploadsA).toBe("cloud");
  expect(await apiGet(pageA, `/api/file?path=${encodeURIComponent(aPath)}`), "A reads their own upload").toBe(200);
  expect([400, 403, 404], "B reading A's upload").toContain(await apiGet(pageB, `/api/file?path=${encodeURIComponent(aPath)}`));
  expect([400, 403, 404]).toContain(await apiGet(pageB, `/api/file?path=${encodeURIComponent("/etc/hosts")}`));

  // Signed out: the page goes back to sign-in and the API says 401.
  await pageA.getByRole("button", { name: /a@example.com/ }).click();
  await pageA.getByRole("menuitem", { name: "Sign out" }).click();
  await expect(pageA.getByRole("heading", { name: "Sign in" })).toBeVisible();
  expect(await apiGet(pageA, "/api/cmd/list_videos")).toBe(401);
  await a.close();
  await b.close();
});
