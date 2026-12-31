// What a link costs when the engine fetches YouTube through a proxy paid by the GB: in the quote and the hold, so that a
// job that downloads what was expected is charged no more than was held.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { paidSeconds, price, proxyGb } from "../src/pricing";
import { account, call, fakeOutside, outside, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["clips", "job_events", "jobs", "probes"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

const LINK = { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 5 } };
const ON = { YOUTUBE_PROXY: "true" };
const OFF_US = { YOUTUBE_PROXY: "true", PROXY_COST_TO_USER: "off" };

/** An account with room for a link's hold. */
async function funded(): Promise<Account> {
  const who = await account();
  await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, 2000, 'grant', 'more:' || ?1, 1)").bind(who.id).run();
  outside.probeAnswer = { durationSeconds: 1800 };
  return who;
}

const quote = async (who: Account, over: Partial<Env>) => (await read(await call("POST", "/api/jobs/estimate", LINK, { cookie: who.cookie, env: over }))).credits as number;
const credits = async (who: Account) => read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }));

async function create(who: Account, over: Partial<Env>): Promise<string> {
  const response = await call("POST", "/api/jobs", LINK, { cookie: who.cookie, env: over });
  expect(response.status).toBe(200);
  return (await read(response)).jobId;
}

async function send(jobId: string, event: object, over: Partial<Env>): Promise<void> {
  const body = JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), ...event });
  const headers = { "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, body) };
  expect((await call("POST", `/internal/jobs/${jobId}/events`, body, { headers, env: over })).status).toBe(200);
}

/** A whole job of half an hour and 5 clips: its speech, AI and machines at their usual, and `bytes` through the proxy. */
async function run(who: Account, over: Partial<Env>, bytes: number): Promise<number> {
  const id = await create(who, over);
  const proxy = { kind: "proxy", provider: "proxy", units: bytes / 1e9, costUsd: (bytes / 1e9) * 4 };
  await send(id, { seq: 1, type: "step_done", step: "pick", usage: [{ kind: "ai", provider: "openrouter", units: 1, costUsd: 0.25 }, proxy] }, over);
  await send(id, { seq: 2, type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 60 } }, over);
  await send(id, { seq: 3, type: "done" }, over);
  return 2100 - (await credits(who)).balance;
}

/** What that job downloads at the highest rate measured: the sound, five parts of 70 s, six pages. */
const DOWNLOADED = 28e6 / 2 + 5 * 70 * 668_000 + 6 * 1_200_000;

describe("a link fetched through the proxy", () => {
  it("is quoted as before when no proxy is configured", async () => {
    const who = await funded();
    // (0.5 x 0.50 + 0.04) x 300.
    expect(await quote(who, {})).toBe(87);
    expect(await quote(who, { PROXY_USD_PER_GB: "4", PROXY_COST_TO_USER: "on" })).toBe(87);
  });

  it("is quoted with what it is expected to download, and an upload never is", async () => {
    const who = await funded();
    // 1.3 x (1800 x 8000 + 5 x 80 x 450000 + 6 x 1.5e6) bytes is 0.26442 GB, so 1.05768 USD on top of 0.29.
    expect(proxyGb(1800, 5)).toBeCloseTo(0.26442, 5);
    expect(await quote(who, ON)).toBe(405);
    expect(await quote(who, { ...ON, PROXY_USD_PER_GB: "2" })).toBe(246);
    expect(price(env, 30).credits).toBe(87);
    expect(price({ ...env, ...ON }, 30).credits).toBe(87);
    // A short video cannot make ten clips, and no job is quoted over what the engine bills at the most.
    expect(proxyGb(90, 10)).toBe(proxyGb(90, 2));
    expect(proxyGb(4 * 3600, 60)).toBeLessThanOrEqual(4);
  });

  it("is told to the engine as long as was paid for, no longer for the proxy's share", async () => {
    const who = await funded();
    await create(who, ON);
    const { maxSeconds } = outside.started[0]!.body as unknown as { maxSeconds: number };
    expect(maxSeconds).toBeGreaterThanOrEqual(1800);
    expect(maxSeconds).toBeLessThanOrEqual(1800 * 1.12);
    for (const seconds of [90, 600, 3600, 4 * 3600]) {
      for (const over of [env, { ...env, ...ON }]) expect(paidSeconds(over, price(over, seconds / 60, 10).credits, 10)).toBeGreaterThanOrEqual(seconds);
    }
  });

  it("is charged no more than was held when it downloads what was expected, at the highest rate measured", async () => {
    const who = await funded();
    const charged = await run(who, ON, DOWNLOADED);
    // (0.25 + 0.2551 GB x 4) x 300.
    expect(charged).toBe(Math.ceil((0.25 + (DOWNLOADED / 1e9) * 4) * 300));
    expect(charged).toBeLessThanOrEqual(405);
  });

  it("is ours to pay with PROXY_COST_TO_USER=off: in no quote and no charge, and still counted as cost", async () => {
    const who = await funded();
    expect(await quote(who, OFF_US)).toBe(87);
    expect(await run(who, OFF_US, DOWNLOADED)).toBe(75);
    const row = await env.DB.prepare("SELECT SUM(cost_microusd) AS micro FROM job_events").first<{ micro: number }>();
    expect(row!.micro).toBe(250_000 + Math.round((DOWNLOADED / 1e9) * 4 * 1_000_000));
  });
});
