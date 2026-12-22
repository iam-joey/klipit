import { test as base, expect, type Page } from "@playwright/test";
import { api, TOKEN, VIDEO } from "./global-setup";

export { expect, api, VIDEO };

/** What a page did wrong while a test ran: console errors, page errors and requests that failed or answered 4xx/5xx. */
export interface Faults {
  list: string[];
  /** Faults a test expects on purpose (a refused token) are taken out by their text. */
  allow(...patterns: RegExp[]): void;
}

export const test = base.extend<{ faults: Faults; streams: string[]; signedIn: Page }>({
  // The addresses of the event stream the page asked for (it should ask once and keep it).
  streams: async ({ page }, use) => {
    const list: string[] = [];
    page.on("request", (request) => request.url().includes("/api/events") && list.push(request.url()));
    await use(list);
  },
  faults: async ({ page }, use) => {
    const list: string[] = [];
    const allowed: RegExp[] = [];
    page.on("console", (message) => message.type() === "error" && list.push(`console: ${message.text()}`));
    page.on("pageerror", (error) => list.push(`page error: ${error.message}`));
    page.on("requestfailed", (request) => {
      const error = request.failure()?.errorText ?? "";
      // A request the page itself gave up on (the event stream or a video left behind by a reload) is not a fault.
      if (!/ABORTED|cancel/i.test(error)) list.push(`request failed: ${request.method()} ${request.url()} ${error}`);
    });
    page.on("response", (response) => response.status() >= 400 && list.push(`http ${response.status()}: ${response.request().method()} ${response.url()}`));
    await use({ list, allow: (...patterns) => void allowed.push(...patterns) });
    const unexpected = list.filter((line) => !allowed.some((pattern) => pattern.test(line)));
    expect(unexpected, "console errors and failed requests").toEqual([]);
  },
  // A page that has opened the app with the token, as the person does once.
  signedIn: async ({ page, faults, streams }, use) => {
    void faults;
    void streams;
    await page.goto(`/?token=${TOKEN}`);
    await expect(page.getByRole("heading", { name: "Home" })).toBeVisible();
    await use(page);
  },
});

/** Chooses the test video in the browser's file chooser, as a person does, and starts finding clips. */
export async function chooseVideoAndFind(page: Page): Promise<void> {
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Choose a file…" }).click();
  await (await chooser).setFiles(VIDEO);
  await expect(page.getByLabel("Video link")).toHaveValue(/talk\.mp4$/);
  await page.getByRole("button", { name: "Find clips" }).click();
}

/** The clip's card has appeared on the Results screen (the job is done). */
export async function waitForClips(page: Page): Promise<void> {
  await expect(page.getByRole("checkbox", { name: /^Export / }).first()).toBeVisible({ timeout: 90_000 });
}

/** Opens the Results of a video that has clips, making them first (through the page) when the server has none. */
export async function openResults(page: Page): Promise<void> {
  const videos = await api<{ key: string }[]>("list_videos");
  if (videos.length === 0) {
    await chooseVideoAndFind(page);
  } else {
    await page.getByRole("button", { name: /talk/ }).first().click();
  }
  await waitForClips(page);
}
