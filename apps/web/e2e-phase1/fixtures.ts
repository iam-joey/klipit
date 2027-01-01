import { expect, test as base, type Page } from "@playwright/test";
import { API, FILES_PORT, HOST, WEB_PORT } from "./ports.ts";

export const WEB = `http://${HOST}:${WEB_PORT}`;
export const FILES = `http://127.0.0.1:${FILES_PORT}`;
export const INVITE = process.env.PHASE1_INVITE ?? "BETA-1";
export const PASSWORD = "correct horse battery";
export { API, expect };

/**
 * Every test fails on a page error, a console error (a Content-Security-Policy violation is one), a server error, or a request to any
 * host but the site's and its storage. Refused requests (4xx) and ones a test cuts are part of what is tested.
 */
export const test = base.extend<{ problems: string[] }>({
  problems: [
    async ({ page }, use) => {
      const problems: string[] = [];
      page.on("pageerror", (error) => problems.push(`page error: ${error.message}`));
      page.on("console", (message) => {
        if (message.type() === "error" && !message.text().startsWith("Failed to load resource")) problems.push(`console: ${message.text()}`);
      });
      page.on("response", (response) => response.status() >= 500 && problems.push(`${response.status()} ${response.url()}`));
      page.on("request", (request) => {
        const url = new URL(request.url());
        if (url.protocol.startsWith("http") && !["127.0.0.1", "localhost"].includes(url.hostname) && !url.hostname.endsWith(".test")) problems.push(`outside request: ${url.origin}`);
      });
      await use(problems);
      expect(problems).toEqual([]);
    },
    { auto: true },
  ],
});

export const shot = async (page: Page, name: string) => {
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/${name}.png`, fullPage: true });
};

export const newEmail = () => `e2e-${Date.now()}-${Math.floor(Math.random() * 1e6)}@example.com`;

/** The path of the newest emailed link to this address. */
export async function emailLink(page: Page, email: string, kind: "verify" | "reset"): Promise<string> {
  let token = "";
  await expect
    .poll(async () => {
      const answer = await page.request.get(`${WEB}/__test/outbox?to=${encodeURIComponent(email)}`);
      const { messages } = (await answer.json()) as { messages: { kind: string; token: string }[] };
      token = messages.filter((message) => message.kind === kind).at(-1)?.token ?? "";
      return token;
    })
    .not.toBe("");
  return `/${kind}#token=${token}`;
}

/** On the page of the emailed link. */
export async function confirm(page: Page, password = PASSWORD): Promise<void> {
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Confirm" }).click();
}

export async function signIn(page: Page, email: string, password = PASSWORD): Promise<void> {
  await page.getByLabel("Email", { exact: true }).fill(email);
  await page.getByLabel("Password").fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();
}

/** Sign up, confirm the email, sign in, and arrive on Home. */
export async function newAccount(page: Page, web = WEB, signedUp: () => Promise<void> = async () => {}): Promise<string> {
  const email = newEmail();
  await page.goto(`${web}/signup`);
  await page.getByLabel("Invite code").fill(INVITE);
  await page.getByLabel("Email", { exact: true }).fill(email);
  await page.getByLabel("Password").fill(PASSWORD);
  await page.getByRole("button", { name: "Create account" }).click();
  await expect(page.getByRole("heading", { name: "Check your email" })).toBeVisible();
  await signedUp();
  await page.goto(`${web}${await emailLink(page, email, "verify")}`);
  await confirm(page);
  await expect(page.getByRole("heading", { name: "Email verified" })).toBeVisible();
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await signIn(page, email);
  await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible();
  return email;
}

/** An uploaded file is edited as a whole where editing is offered (the mock): this asks for clips from it, as these tests do. */
export async function chooseClips(page: Page): Promise<void> {
  const clips = page.getByRole("button", { name: "Clips", exact: true });
  if (await clips.isVisible()) await clips.click();
}
