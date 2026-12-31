// Re-check of the round 2 fixes (docs/security/system-review-round2.md, "Re-check"): attacks on the new caps. All hold
// today but the first of "the lifetime limit", which fails until L5 is fixed.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import { account, call, cookieOf, fakeOutside, grant, invite, mailToken, outside, PASSWORD, read, type Account } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM alerts", "DELETE FROM jobs WHERE status <> 'done'"].map((sql) => env.DB.prepare(sql)));
});

const LINK = { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } };
let seq = 0;
async function event(job: string, body: object): Promise<Response> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  return call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}
const make = (who: Account) => call("POST", "/api/jobs", LINK, { cookie: who.cookie });
const spent = (usd: number) => ({ type: "step_done", step: "pick", usage: [{ kind: "ai", provider: "openrouter", units: 1, costUsd: usd }] });
const balance = async (who: Account) => (await read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }))).balance as number;

async function cancelled(who: Account, usd: number): Promise<void> {
  const job = (await read(await make(who))).jobId as string;
  await event(job, spent(usd));
  expect((await call("DELETE", `/api/jobs/${job}`, undefined, { cookie: who.cookie })).status).toBe(200);
  await event(job, { type: "step_done", step: "pick" });
}

describe("the lifetime limit", () => {
  // L5: the refusal says "Buy credits, or write to us, to go on". One long video cancelled late, after the smallest pack,
  // and buying that pack again does not let the person go on: each pack adds only a tenth of itself to the limit.
  it("L5: buying the smallest pack, as the refusal asks, lets the person go on", async () => {
    const who = await account();
    await grant(who.id, 500);
    await cancelled(who, 2);
    const refused = await make(who);
    expect((await read(refused)).code).toBe("unpaid_limit");
    await grant(who.id, 500);
    expect((await make(who)).status).toBe(200);
  });

  it("is not got round by deleting the account and making it again, plus sign or not", async () => {
    const who = await account();
    await cancelled(who, 0.6);
    await cancelled(who, 0.5);
    expect((await call("DELETE", "/api/me", { password: PASSWORD }, { cookie: who.cookie })).status).toBe(200);
    const [name, domain] = who.email.split("@");
    for (const email of [who.email, `${name}+again@${domain}`]) {
      await invite(`again-${email}`);
      await call("POST", "/api/auth/signup", { email, password: PASSWORD, invite: `again-${email}`, turnstile: "token" });
      await call("POST", "/api/auth/verify", { token: mailToken(email, "verify"), password: PASSWORD });
      const signedIn = await call("POST", "/api/auth/signin", { email, password: PASSWORD });
      const again: Account = { id: (await read(signedIn)).id, email, cookie: cookieOf(signedIn), ip: who.ip };
      expect(await balance(again)).toBe(0);
      expect((await make(again)).status).toBe(402);
      expect((await call("POST", "/api/uploads", { name: "a.mp4", size: 1000, type: "video/mp4" }, { cookie: again.cookie })).status).toBe(402);
    }
  });

  it("goes back to a dollar when the pack that widened it is given back", async () => {
    const who = await account();
    await grant(who.id, 500);
    await cancelled(who, 0.6);
    await cancelled(who, 0.6);
    expect((await make(who)).status).toBe(200);
    // What a refund through Dodo writes: a negative grant.
    await grant(who.id, -500);
    // A week on, so that today's cost limit is not what answers.
    await env.DB.batch(
      ["UPDATE jobs SET finished_at = finished_at - 604800, admitted_at = admitted_at - 604800", "UPDATE job_events SET created_at = created_at - 604800"].map((sql) => env.DB.prepare(sql)),
    );
    expect((await make(who)).status).toBe(402);
  });
});

describe("the price shown", () => {
  it("is not passed by clips that arrive at once and cost more than any job may", async () => {
    const who = await account();
    await grant(who.id, 5000);
    const before = await balance(who);
    const quote = (await read(await call("POST", "/api/jobs/estimate", LINK, { cookie: who.cookie }))).credits as number;
    const job = (await read(await make(who))).jobId as string;
    await Promise.all(
      [1, 2, 3].map((n) => event(job, { type: "clip_ready", step: "render", clip: { n, title: "A clip", seconds: 10 }, usage: spent(9).usage })),
    );
    await Promise.all([event(job, { type: "done", usage: spent(9).usage }), call("DELETE", `/api/jobs/${job}`, undefined, { cookie: who.cookie })]);
    expect(before - (await balance(who))).toBeLessThanOrEqual(quote);
  });
});
