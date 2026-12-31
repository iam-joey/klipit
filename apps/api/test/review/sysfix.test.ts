// Re-check of the whole-system fixes (docs/security/SECURITY-RECHECK-sysfix.md). Each test states what must hold; a
// failure is the finding of the same number.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import { mailbox } from "../../src/disposable";
import type { Env } from "../../src/env";
import { account, call, fakeOutside, outside, read, type Account } from "../helpers";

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

describe("the account's daily cost cap", () => {
  // A refund is written as a `grant` row, and any positive `grant` row lifts the account from 1 to 10 USD a day.
  it("R1: giving back a charge does not turn a welcome-only account into a paying one", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 120 };
    const { jobId } = await read(await create(who));
    await send(jobId, { seq: 1, type: "clip_ready", clip: { n: 1, title: "One", seconds: 20 }, usage: [{ costUsd: 1.5 }] });
    await send(jobId, { seq: 9999, type: "failed", error: { code: "unexpected" } });
    expect((await create(who)).status).toBe(429);
    const secret = "made-up-admin-secret-for-this-test-0000";
    const refund = await call(
      "POST",
      "/internal/admin/refund",
      { jobId, reason: "the clip was broken", ref: "recheck-1" },
      { headers: { authorization: `Bearer ${secret}` }, env: { ADMIN_SECRET: secret } },
    );
    expect(refund.status).toBe(200);
    // 1.50 USD was spent on this account today, which is over the 1 USD of a welcome-only one.
    expect((await create(who)).status).toBe(429);
  });

  // The engine hears of a cancel only with its next event, and one step may be silent for an hour. After 15 minutes the
  // job no longer counts, while it may still be spending.
  it("R2: a cancelled job the engine has not heard about still counts after a quarter of an hour", async () => {
    const who = await account();
    // Half an hour of video: about 0.245 USD still to come, over this cap.
    const over = { NEW_USER_DAILY_COST_CAP_USD: "0.2" };
    const { jobId } = await read(await create(who, over));
    expect((await create(who, over)).status).toBe(429);
    expect((await call("DELETE", `/api/jobs/${jobId}`, undefined, { cookie: who.cookie, env: over })).status).toBe(200);
    await env.DB.prepare("UPDATE jobs SET finished_at = finished_at - 960, stopping_until = stopping_until - 960 WHERE id = ?1").bind(jobId).run();
    expect((await create(who, over)).status).toBe(429);
  });
});

describe("one welcome per mailbox", () => {
  // Gmail delivers every dotted spelling, and googlemail.com, to the same mailbox.
  it("R3: the spellings of one Gmail mailbox count as one", () => {
    expect(mailbox("some.one@gmail.com")).toBe(mailbox("someone@gmail.com"));
    expect(mailbox("someone@googlemail.com")).toBe(mailbox("someone@gmail.com"));
    // Elsewhere a dot is part of the name.
    expect(mailbox("some.one@example.com")).not.toBe(mailbox("someone@example.com"));
  });
});
