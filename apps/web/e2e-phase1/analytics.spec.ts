import { gunzipSync } from "node:zlib";
import type { Request } from "@playwright/test";
import { API, expect, newAccount, test } from "./fixtures.ts";
import { ANALYTICS_PORT, HOST, POSTHOG } from "./ports.ts";

const SITE = `http://${HOST}:${ANALYTICS_PORT}`;

/** What a request carried, whichever way the SDK packed it. */
function payload(request: Request): string {
  const raw = request.postDataBuffer();
  if (!raw) return "";
  if (raw[0] === 0x1f && raw[1] === 0x8b) return gunzipSync(raw).toString();
  const text = raw.toString();
  return text.startsWith("data=") ? Buffer.from(decodeURIComponent(text.slice(5)), "base64").toString() : text;
}

// A real API only accepts changes from the site's own address, which this second build does not have.
test.skip(!!API, "uses the second build of the mock server");

// PostHog drops what looks like a robot, which a headless test browser does.
test.use({ userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36" });
test.beforeEach(({ page }) =>
  page.addInitScript(() => {
    for (const name of ["webdriver", "userAgentData"]) Object.defineProperty(navigator, name, { get: () => undefined });
  }),
);

test("with keys: the five events and error reports go out, with nothing personal in them", async ({ page }) => {
  const events: string[] = [];
  const errors: string[] = [];
  const headers = { "access-control-allow-origin": "*", "access-control-allow-headers": "*" };
  await page.route(`${POSTHOG}/**`, (route) => {
    events.push(payload(route.request()));
    return route.fulfill({ status: 200, headers, contentType: "application/json", body: "{}" });
  });
  await page.route("https://sentry.test/**", (route) => {
    errors.push(payload(route.request()));
    return route.fulfill({ status: 200, headers, body: "{}" });
  });

  const all = () => events.join("\n");
  // Nothing before the person says yes.
  await page.goto(`${SITE}/signup`);
  await expect(page.getByRole("region", { name: "Analytics" })).toBeVisible();
  expect(events).toEqual([]);
  await page.getByRole("button", { name: "Allow analytics" }).click();
  // Events are sent in batches; what is queued when a page is left goes out as a beacon, which a test cannot read.
  const email = await newAccount(page, SITE, () => expect.poll(all).toContain('"signed_up"'));
  await page.getByLabel("YouTube link").fill("https://youtu.be/dQw4w9WgXcQ");
  await page.getByRole("button", { name: "Make clips" }).click();
  const download = page.getByRole("link", { name: "Download" }).first();
  await expect(download).toBeVisible({ timeout: 60_000 });
  const saved = page.waitForEvent("download");
  await download.click();
  await saved;

  for (const name of ["signed_up", "verified", "job_started", "first_clip_seen", "clip_downloaded"]) {
    await expect.poll(all, { timeout: 15_000 }).toContain(`"${name}"`);
  }
  await page.evaluate(() => setTimeout(() => {
    throw new Error("e2e test error");
  }));
  await expect.poll(() => errors.join("\n")).toContain("e2e test error");
  for (const secret of [email, "dQw4w9WgXcQ", "token=", "The part nobody"]) {
    expect(all(), secret).not.toContain(secret);
    expect(errors.join("\n"), secret).not.toContain(secret);
  }
});

// The thrown test error above is the one page error expected here.
test.afterEach(({ problems }) => {
  problems.splice(0, problems.length, ...problems.filter((p) => !p.includes("e2e test error")));
});
