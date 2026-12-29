import { mkdirSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";

const CLOUD = "http://127.0.0.1:47871";
const SELF = "http://127.0.0.1:47872";
const SHOTS = process.env.SHOTS_DIR;
const shot = async (page: Page, name: string) => {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  await page.screenshot({ path: `${SHOTS}/${name}.png` });
};

test.beforeEach(({ page }) => {
  page.on("pageerror", (error) => {
    throw error;
  });
});

async function signIn(page: Page, email = "me@example.com", password = "correct horse battery") {
  await page.goto(`${CLOUD}/`);
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
}

test("signed out: the sign-in page (not the token screen), with plain errors", async ({ page }) => {
  await page.goto(`${CLOUD}/`);
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await expect(page.getByText("Paste your Clipkit token")).toHaveCount(0);
  await shot(page, "sign-in");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toContainText("email address");
  await page.getByLabel("Email").fill("me@example.com");
  await page.getByLabel("Password").fill("not the password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toContainText("do not match");
  await shot(page, "sign-in-error");
});

test("sign-in page fits a phone", async ({ browser }) => {
  const page = await (await browser.newContext({ viewport: { width: 375, height: 667 }, isMobile: true })).newPage();
  await page.goto(`${CLOUD}/`);
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  const fits = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
  expect(fits).toBe(true);
  await expect(page.getByRole("button", { name: "Sign in" })).toBeInViewport();
  await shot(page, "sign-in-phone");
});

test("sign-up asks for the invite code once the server says so", async ({ page }) => {
  await page.goto(`${CLOUD}/`);
  await page.getByRole("button", { name: "Create an account" }).click();
  await page.getByLabel("Email").fill("new@example.com");
  await page.getByLabel("Password").fill("a long enough password");
  await expect(page.getByLabel("Invite code")).toHaveCount(0);
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page.getByRole("alert")).toContainText("invite-only");
  await shot(page, "sign-up-invite");
  await page.getByLabel("Invite code").fill("BETA-1");
  await page.getByRole("button", { name: "Create account" }).click();
  // A new account is welcomed once (no checklist: two optional questions), then goes to Home.
  await expect(page).toHaveURL(`${CLOUD}/welcome`);
  await expect(page.getByRole("heading", { name: /^Welcome to / })).toBeVisible();
  await page.getByRole("button", { name: "Start making clips" }).click();
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
  await expect(page).toHaveURL(`${CLOUD}/`);
});

test("signed in: Home, account menu, trimmed screens, queue state, sign out, expired session", async ({ page }) => {
  await signIn(page);
  await shot(page, "home");
  // Uploads and links are the ways in; the queue state names the wait.
  await expect(page.getByLabel("Video link")).toBeVisible();
  await expect(page.getByRole("button", { name: "Choose a file…" })).toBeVisible();
  await expect(page.getByText("Waiting for a free slot (2nd in line)")).toBeVisible();
  // No local speech models page.
  await expect(page.getByRole("link", { name: "Library" })).toHaveCount(0);
  for (const name of ["Home", "My clips", "Posted", "Styles"]) await expect(page.getByRole("link", { name })).toBeVisible();
  // Settings is in the account menu, and has none of the machine's things.
  await page.getByRole("button", { name: /me@example.com/ }).click();
  await page.getByRole("menuitem", { name: "Settings" }).click();
  await expect(page).toHaveURL(`${CLOUD}/settings`);
  await expect(page.getByText("Swear words")).toBeVisible();
  for (const hidden of ["Speech model", "Export folder", "Where things are kept", "Checklist", "Videos made at the same time"]) await expect(page.getByText(hidden, { exact: true })).toHaveCount(0);
  // The person picks the model that finds clips (the operator's keys are behind it).
  await expect(page.getByLabel("Thinking model")).toBeVisible();
  await shot(page, "settings");
  // The account menu.
  await page.getByRole("button", { name: /me@example.com/ }).click();
  await expect(page.getByRole("menu")).toContainText("me@example.com");
  await shot(page, "account-menu");
  await page.getByRole("menuitem", { name: "Sign out" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await expect(page).toHaveURL(`${CLOUD}/signin`);
  // Signed out for real: the cookie is gone and the page stays on the sign-in page after a reload.
  await page.reload();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
});

test("Posted opens in Cloud with nothing posted yet, with no error", async ({ page }) => {
  await signIn(page);
  await page.getByRole("link", { name: "Posted" }).click();
  await expect(page.getByRole("heading", { name: "Posted", level: 1 })).toBeVisible();
  await expect(page.getByText("Nothing has been posted yet.")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("an /api answer of 401 sends the page back to sign-in", async ({ page, context }) => {
  await signIn(page);
  await context.clearCookies();
  // The next screen asks the server, which says 401.
  await page.getByRole("link", { name: "Posted" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await expect(page).toHaveURL(`${CLOUD}/signin`);
});

test("a self-hosted server (no /auth) still shows the token screen", async ({ page }) => {
  await page.goto(`${SELF}/`);
  await expect(page.getByRole("heading", { name: "Paste your Clipkit token" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Sign in" })).toHaveCount(0);
  await page.goto(`${SELF}/`);
  await page.getByLabel("Clipkit token").fill("tok");
  // The mock accepts "tok" as a bearer token; the page keeps it for its requests.
  await page.getByRole("button", { name: "Open Clipkit" }).click();
});

test("signed out on a deep link: sign in, and land where the link went", async ({ page }) => {
  await page.goto(`${CLOUD}/settings`);
  await expect(page).toHaveURL(`${CLOUD}/signin`);
  await page.getByLabel("Email").fill("me@example.com");
  await page.getByLabel("Password").fill("correct horse battery");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Settings", level: 1 })).toBeVisible();
  await expect(page).toHaveURL(`${CLOUD}/settings`);
  // A page that is not one.
  await page.goto(`${CLOUD}/no/such/page`);
  await expect(page.getByRole("heading", { name: "Page not found" })).toBeVisible();
});
