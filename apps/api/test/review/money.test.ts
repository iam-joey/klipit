// Review attacks on jobs and credits. Each test states what must hold; a failure is a finding in SECURITY-REVIEW-lane3.md.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import type { Env } from "../../src/env";
import { account, call, fakeOutside, outside, PASSWORD, read, type Account } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["clips", "job_events", "jobs", "probes"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

const link = (durationSeconds?: number) => ({
  source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ", durationSeconds },
  options: {},
});

const post = (who: Account, body: unknown, over: Partial<Env> = {}) => call("POST", "/api/jobs", body, { cookie: who.cookie, env: over });

async function create(who: Account, body: unknown = link(), over: Partial<Env> = {}): Promise<string> {
  const response = await post(who, body, over);
  expect(response.status).toBe(200);
  return (await read(response)).jobId;
}

const cancel = (who: Account, id: string, over: Partial<Env> = {}) => call("DELETE", `/api/jobs/${id}`, undefined, { cookie: who.cookie, env: over });

async function send(jobId: string, event: object, over: Partial<Env> = {}): Promise<Response> {
  const body = JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), ...event });
  const headers = { "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, body) };
  return call("POST", `/internal/jobs/${jobId}/events`, body, { headers, env: over });
}

const cost = (costUsd: number) => [{ kind: "llm", provider: "openrouter", units: 1, costUsd }];
const balance = async (who: Account) => (await read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }))).balance as number;
const clip = { n: 1, title: "A clip", seconds: 40 };

/** What processing `maxSeconds` of video costs the person, by pricing.ts (the tenth of slack taken off). */
const creditsFor = (maxSeconds: number) => ((maxSeconds / 1.1 / 3600) * 0.45 + 0.02) * 300;

describe("clips cannot be had for free (X3, M5)", () => {
  it("C1: cancelling after a clip was delivered is paid for, with the settings that ship", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "step_done", step: "pick", usage: cost(0.1) });
    await send(id, { seq: 2, type: "clip_ready", step: "render", clip });
    const before = await read(await call("GET", `/api/jobs/${id}`, undefined, { cookie: who.cookie }));
    expect(before.clips).toHaveLength(1); // the download link is already in the person's hands
    expect((await cancel(who, id)).status).toBe(200);
    expect(await balance(who)).toBeLessThan(100);
  });
});

describe("the length that was paid for is the length that is processed (X6, M8)", () => {
  it("H1: maxSeconds is covered by what is held for this job, whatever length the browser declares", async () => {
    const who = await account();
    const id = await create(who, link(1));
    const row = await env.DB.prepare("SELECT -SUM(delta) AS held FROM credit_ledger WHERE job_id = ?1 AND kind = 'hold'").bind(id).first<{ held: number }>();
    const maxSeconds = (outside.started[0]!.body as unknown as { maxSeconds: number }).maxSeconds;
    // 60 s is the floor in paidSeconds; allow it.
    if (maxSeconds > 60) expect(creditsFor(maxSeconds)).toBeLessThanOrEqual(row!.held + 1);
  });

  it("H1: two jobs running at once are not both allowed to spend the same credits", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 60 };
    await create(who, link(1));
    await create(who, link(1));
    const allowed = outside.started.map((start) => creditsFor((start.body as unknown as { maxSeconds: number }).maxSeconds));
    expect(allowed).toHaveLength(2);
    expect(allowed[0]! + allowed[1]!).toBeLessThanOrEqual(100 + 2);
  });
});

describe("cancel is not a way around the limits (M6, U5)", () => {
  const capped = { DAILY_COST_CAP_USD: "1" };

  it("H2: what the engine spent on a cancelled job still counts towards the daily cost cap", async () => {
    const who = await account();
    const id = await create(who, link(), capped);
    await cancel(who, id, capped);
    // The engine only now learns of the cancel, with the answer to this event; the money is already spent.
    await send(id, { seq: 1, type: "step_done", step: "transcript", usage: cost(5) }, capped);
    expect((await post(who, link(), capped)).status).toBe(503);
  });

  it("H2: create and cancel cannot be repeated without end", async () => {
    const who = await account();
    const statuses: number[] = [];
    for (let n = 0; n < 40; n++) {
      const response = await post(who, link());
      statuses.push(response.status);
      if (response.status !== 200) break;
      await cancel(who, (await read(response)).jobId);
    }
    expect(statuses.at(-1)).toBe(429);
  });

  it("L3: deleting the account does not wipe the day's spend", async () => {
    const first = await account();
    const id = await create(first, link(), capped);
    await send(id, { seq: 1, type: "step_done", step: "transcript", usage: cost(5) }, capped);
    expect((await call("DELETE", "/api/me", { password: PASSWORD }, { cookie: first.cookie })).status).toBe(200);
    const second = await account();
    expect((await post(second, link(), capped)).status).toBe(503);
  });
});
