// Second look at the money, after the fixes (SECURITY-REVIEW-lane3.md, "Re-check"): the per-clip charges under races, repeats
// and a short balance. `it.fails` marks an open
// finding (N1, N2): it states what should hold and passes only while it does not.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import type { Env } from "../../src/env";
import { account, call, fakeOutside, grant, outside, read, type Account } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["clips", "job_events", "jobs", "probes"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

const link = (durationSeconds?: number) => ({
  source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ", durationSeconds },
  options: {},
});

async function create(who: Account, body: unknown = link(1800), over: Partial<Env> = {}): Promise<string> {
  const response = await call("POST", "/api/jobs", body, { cookie: who.cookie, env: over });
  expect(response.status).toBe(200);
  return (await read(response)).jobId;
}

const cancel = (who: Account, id: string) => call("DELETE", `/api/jobs/${id}`, undefined, { cookie: who.cookie });

async function send(jobId: string, event: object, over: Partial<Env> = {}): Promise<Response> {
  const body = JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), ...event });
  const headers = { "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, body) };
  return call("POST", `/internal/jobs/${jobId}/events`, body, { headers, env: over });
}

const cost = (costUsd: number) => [{ kind: "llm", provider: "openrouter", units: 1, costUsd }];
const clipReady = (seq: number, n: number, costUsd: number) => ({ seq, type: "clip_ready", step: "render", clip: { n, title: `Clip ${n}`, seconds: 40 }, usage: cost(costUsd) });
const credits = async (who: Account) => read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }));
const clips = async (who: Account, id: string) => (await read(await call("GET", `/api/jobs/${id}`, undefined, { cookie: who.cookie }))).clips as unknown[];

const sum = async (id: string, kinds: string) =>
  (await env.DB.prepare(`SELECT COALESCE(-SUM(delta), 0) AS n FROM credit_ledger WHERE job_id = ?1 AND kind IN (${kinds})`).bind(id).first<{ n: number }>())!.n;
const charged = (id: string) => sum(id, "'charge'");
const held = (id: string) => sum(id, "'hold', 'release'");

describe("per-clip charges", () => {
  it("clips that arrive at the same moment are charged once between them, rounded once", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "step_done", step: "transcript", usage: cost(0.100001) });
    await Promise.all(Array.from({ length: 8 }, (_, at) => send(id, clipReady(10 + at, at + 1, 0.010001))));
    // 180,009 millionths x 3 = 54.0027 credits, rounded up.
    expect(await charged(id)).toBe(55);
    await send(id, { seq: 100, type: "done" });
    expect(await charged(id)).toBe(55);
    expect(await held(id)).toBe(0);
    expect((await credits(who)).balance).toBe(45);
  });

  it("the same clip again under another number is not charged twice, and `done` picks up the rest once", async () => {
    const who = await account();
    await grant(who.id, 100);
    const id = await create(who);
    await send(id, clipReady(1, 1, 0.1));
    expect((await send(id, clipReady(2, 1, 0.1))).status).toBe(200);
    expect(await charged(id)).toBe(30);
    await Promise.all([send(id, { seq: 3, type: "done" }), send(id, { seq: 3, type: "done" })]);
    expect(await charged(id)).toBe(60);
    expect(await held(id)).toBe(0);
  });

  it("a clip that races a cancel is either delivered and paid, or neither", async () => {
    for (let turn = 0; turn < 6; turn++) {
      const who = await account();
      const id = await create(who);
      const arrive = () => send(id, clipReady(1, 1, 0.1));
      await Promise.all(turn % 2 ? [arrive(), cancel(who, id)] : [cancel(who, id), arrive()]);
      const delivered = (await clips(who, id)).length;
      expect(await charged(id)).toBe(delivered ? 30 : 0);
      expect(await held(id)).toBe(0);
    }
  });

  it("a clip that races the job failing is either delivered and paid, or neither", async () => {
    const who = await account();
    const id = await create(who);
    await Promise.all([send(id, clipReady(1, 1, 0.1)), send(id, { seq: 2, type: "failed", error: { code: "no_picks" }, usage: cost(0.05) })]);
    const delivered = (await clips(who, id)).length;
    expect(await charged(id)).toBe(delivered ? 30 : 0);
    expect(await held(id)).toBe(0);
  });

  // Changed after the whole-system review, round 2 (M1): the price shown is the most a person pays.
  it("a job that costs more than it held takes its hold and nothing else", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 600 };
    const first = await create(who, link(600));
    const second = await create(who, link(600));
    const kept = await held(second);
    await send(first, clipReady(1, 1, 5));
    expect(await charged(first)).toBe(kept);
    expect(await held(second)).toBe(kept);
    const after = await credits(who);
    expect(after.balance).toBe(100 - kept);
    expect(after.held).toBe(kept);
  });
});

describe("open", () => {
  // The same repeat as above on a short balance. The ledger's never-negative trigger runs before `ON CONFLICT DO NOTHING`.
  it("N2: a repeat of a charged clip is taken also when little is left", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, clipReady(1, 1, 0.1));
    expect((await send(id, clipReady(2, 1, 0.1))).status).toBe(200);
  });

  const capped = { DAILY_COST_CAP_USD: "3" };

  it("N1: one account's cancelled jobs cannot use up the day's cost cap for everybody", async () => {
    const one = await account();
    for (let n = 0; n < 15; n++) {
      const response = await call("POST", "/api/jobs", link(1800), { cookie: one.cookie, env: capped });
      if (response.status !== 200) break;
      const { jobId } = await read(response);
      // The speech and the picking are done and paid by us; no clip yet, so the whole hold comes back.
      await send(jobId, { seq: 1, type: "step_done", step: "pick", usage: cost(0.25) }, capped);
      await cancel(one, jobId);
    }
    expect((await credits(one)).balance).toBe(100);
    const other = await account();
    expect((await call("POST", "/api/jobs", link(1800), { cookie: other.cookie, env: capped })).status).toBe(200);
  });
});
