import { expect, test } from "./fixtures";
import { TOKEN } from "./global-setup";

test("with no token the page asks for it, and a wrong one is refused", async ({ page, faults }) => {
  // The page itself is open to anyone; its first question to the server is refused, which is how it knows to ask.
  faults.allow(/http 401/, /status of 401/);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Paste your Clipkit token" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Home" })).toHaveCount(0);
  // Nothing of the app is reachable without it.
  const refused = await page.request.get("/api/health");
  expect(refused.status()).toBe(401);
  expect((await refused.json()).code).toBe("not_signed_in");

  await page.getByLabel("Clipkit token").fill("not-the-token");
  await page.getByRole("button", { name: "Open Clipkit" }).click();
  // A wrong token brings the same screen back, saying so (not a bare error page, and not an app that loads and then fails).
  await expect(page.getByRole("alert")).toContainText("That token is not the right one");
  await expect(page.getByRole("heading", { name: "Paste your Clipkit token" })).toBeVisible();
  expect(await page.evaluate(() => document.cookie)).toBe("");
});

test("with the token in the address the app loads and the token leaves the address bar", async ({ page, context, faults }) => {
  void faults;
  await page.goto(`/?token=${TOKEN}`);
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
  expect(new URL(page.url()).search).toBe("");
  expect(page.url()).not.toContain(TOKEN);
  // The cookie it left is HttpOnly (the page's own scripts cannot read it) and the next visit needs nothing.
  const cookie = (await context.cookies()).find((one) => one.name === "clipkit_token");
  expect(cookie?.httpOnly).toBe(true);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
  expect(await page.evaluate(() => document.cookie)).not.toContain("clipkit_token");
});

test("a person who pastes the right token on the token screen gets in", async ({ browser, faults }) => {
  faults.allow(/http 401/, /status of 401/);
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (error) => faults.list.push(`page error: ${error.message}`));
  await page.goto("/");
  await page.getByLabel("Clipkit token").fill(TOKEN);
  await page.getByRole("button", { name: "Open Clipkit" }).click();
  await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
  expect(new URL(page.url()).search).toBe("");
});
