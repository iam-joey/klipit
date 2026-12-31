import { emailLink, expect, newAccount, shot, signIn, test, WEB } from "./fixtures.ts";

test("forgot the password, choose a new one, then delete the account", async ({ page }) => {
  const email = await newAccount(page);
  await page.getByRole("link", { name: "Account", exact: true }).click();
  await page.getByRole("button", { name: "Sign out" }).click();
  await page.getByRole("link", { name: "Forgot your password?" }).click();
  await expect(page.getByRole("heading", { name: "Forgot your password?" })).toBeVisible();
  await page.getByLabel("Email").fill(email);
  await page.getByRole("button", { name: "Send the link" }).click();
  await expect(page.getByRole("status")).toContainText("we sent it a link");

  await page.goto(`${WEB}${await emailLink(page, email, "reset")}`);
  await expect(page).toHaveURL(`${WEB}/reset`);
  await page.getByLabel("New password").fill("a different passphrase");
  await page.getByRole("button", { name: "Save the password" }).click();
  await expect(page.getByRole("status")).toContainText("password is changed");
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill("a different passphrase");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible();

  await page.getByRole("link", { name: "Account", exact: true }).click();
  await page.getByRole("button", { name: "Delete account…" }).click();
  await shot(page, "delete-account");
  await page.getByLabel("Your password").fill("a different passphrase");
  await page.getByRole("button", { name: "Delete my account" }).click();
  await expect(page.getByRole("status")).toContainText("were deleted");
  await page.getByLabel("Email").fill(email);
  await page.getByLabel("Password").fill("a different passphrase");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toBeVisible();
});

test("after three failed sign-ins the bot check joins the form", async ({ page }) => {
  const email = await newAccount(page);
  await page.getByRole("link", { name: "Account", exact: true }).click();
  await page.getByRole("button", { name: "Sign out" }).click();
  const check = page.getByText("The bot check is off in this build.");
  for (let i = 0; i < 3; i++) {
    await expect(check).toHaveCount(0);
    const answered = page.waitForResponse((r) => r.url().endsWith("/api/auth/signin"));
    await signIn(page, email, "not the password");
    await answered;
  }
  await expect(check).toBeVisible();
  const sent = page.waitForRequest((r) => r.url().endsWith("/api/auth/signin"));
  await signIn(page, email);
  expect((await sent).postDataJSON().turnstile).toBeTruthy();
  await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible();
});
