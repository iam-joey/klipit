// Whole-system review (docs/security/system-review-2027-01-01.md): what only shows when the parts are put together.
// Each test states what must hold; a failure is the finding of the same number.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import type { Env } from "../../src/env";
import { account, call, cookieOf, fakeOutside, grant, invite, mailToken, outside, PASSWORD, read, type Account } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["clips", "job_events", "jobs", "probes", "rate_events"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

const link = { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: {} };
const create = (who: Account, over: Partial<Env> = {}) => call("POST", "/api/jobs", link, { cookie: who.cookie, env: over });

async function send(jobId: string, event: object, over: Partial<Env> = {}): Promise<Response> {
  const body = JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), ...event });
  const headers = { "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, body) };
  return call("POST", `/internal/jobs/${jobId}/events`, body, { headers, env: over });
}

const cost = (costUsd: number) => [{ kind: "ai", provider: "openrouter", units: 1, costUsd }];
const status = async (id: string) => (await env.DB.prepare("SELECT status FROM jobs WHERE id = ?1").bind(id).first<{ status: string }>())!.status;

describe("what an account can cost without paying", () => {
  // A video with no speech or nothing worth clipping: speech and AI are paid for by us, nothing is charged, the hold
  // comes back. Cancelled jobs like that are limited to 5 a day; failed ones are not.
  it("S1: jobs that keep failing after costing money are stopped", async () => {
    const who = await account();
    const answers: number[] = [];
    for (let n = 0; n < 12; n++) {
      const response = await create(who);
      answers.push(response.status);
      if (response.status !== 200) break;
      const { jobId } = await read(response);
      await send(jobId, { seq: 31, type: "step_done", step: "pick", usage: cost(0.4) });
      await send(jobId, { seq: 9999, type: "failed", step: "pick", error: { code: "no_picks" } });
    }
    expect(answers.at(-1)).toBe(429);
  });

  it("S2: a waiting job is not started once the day's cost cap is reached", async () => {
    const who = await account();
    await grant(who.id, 1000);
    const settings = { DAILY_COST_CAP_USD: "1", MAX_RUNNING_PER_USER: "1" };
    const first = (await read(await create(who, settings))).jobId;
    const second = (await read(await create(who, settings))).jobId;
    expect(outside.started).toHaveLength(1);
    await send(first, { seq: 31, type: "step_done", step: "pick", usage: cost(5) }, settings);
    await send(first, { seq: 9999, type: "failed", step: "pick", error: { code: "no_picks" } }, settings);
    expect(outside.started).toHaveLength(1);
    expect(await status(second)).toBe("queued");
  });
});

describe("parts that are deployed one after another", () => {
  // While MODAL_START_TOKEN is being changed, or a deploy is half done, start_job answers 401 for a moment.
  it("S3: a job is not thrown away because start_job did not know the token just now", async () => {
    const who = await account();
    outside.modalStatus = 401;
    const { jobId } = await read(await create(who));
    expect(await status(jobId)).toBe("queued");
  });
});

describe("the browser's side", () => {
  // Without the prefix any other host of the zone can plant a session cookie, and the person then works in the
  // planter's account: their uploads land there.
  it("S4: no other host of the site's zone can set the session cookie", async () => {
    const who = await account();
    const signedIn = await call("POST", "/api/auth/signin", { email: who.email, password: PASSWORD }, { ip: who.ip });
    expect(cookieOf(signedIn).startsWith("__Host-")).toBe(true);
  });
});

describe("free credits (A12)", () => {
  it("S5: a throwaway mail address gets no welcome credits", async () => {
    const email = `someone-${crypto.randomUUID().slice(0, 8)}@mailinator.com`;
    const ip = "198.51.100.77";
    await invite("system-review-throwaway");
    await call("POST", "/api/auth/signup", { email, password: PASSWORD, invite: "system-review-throwaway", turnstile: "token" }, { ip });
    if (outside.mails.some((mail) => mail.to === email)) {
      await call("POST", "/api/auth/verify", { token: mailToken(email, "verify"), password: PASSWORD }, { ip });
    }
    const granted = await env.DB.prepare(
      "SELECT COALESCE(SUM(l.delta), 0) AS n FROM users u JOIN credit_ledger l ON l.user_id = u.id WHERE u.email = ?1",
    )
      .bind(email)
      .first<{ n: number }>();
    expect(granted!.n).toBe(0);
  });
});
