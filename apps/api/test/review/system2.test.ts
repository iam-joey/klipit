// Whole-system review, round 2 (docs/security/system-review-round2.md). Each test states what should hold and fails today.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import type { Env } from "../../src/env";
import { maintain } from "../../src/maintenance";
import { watch } from "../../src/watch";
import { account, call, dodo, fakeOutside, grant, outside, read, type Account, type Options } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  dodo.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM alerts"].map((sql) => env.DB.prepare(sql)));
});

const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 110 }],
  cuts: [],
  words: [{ text: "editing", start: 100.5, end: 100.9, confidence: 0.9 }],
  hook: { lines: ["editing by words"], highlight: [] },
  parts: [{ start: 100, layout: "auto" }],
  patches: [],
  layout_settings: {},
  captions: { style: "bold", keywords: [], swears: "show" },
  zooms: [],
  effects: [],
  sounds: { on: false, volume: 1, auto: false, cues: [] },
  recipe: { name: "bold" },
  steps: [],
};

const as = (who: Account, more: Partial<Env> = {}): Options => ({ cookie: who.cookie, env: more });
let seq = 0;
async function event(job: string, body: object): Promise<Response> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  return call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}
const balance = async (who: Account) => (await read(await call("GET", "/api/credits", undefined, as(who)))).balance as number;

describe("M1: nobody is charged more than the price they were shown", () => {
  it("an AI edit that costs what the engine may spend on one", async () => {
    const who = await account();
    await grant(who.id, 1000);
    const response = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 1 } }, as(who));
    const video = (await read(response)).jobId as string;
    const prefix = `u/${who.id}/j/${video}/`;
    await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", duration: 1800, width: 1920, height: 1080, fps: 30 } }));
    await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify(CLIP));
    await event(video, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 10 } });
    await event(video, { type: "done" });
    const made = await read(await call("POST", "/api/edits", { jobId: video, clip: 1 }, as(who)));
    expect(made.id, JSON.stringify(made)).toBeDefined();

    const before = await balance(who);
    const asked = await read(await call("POST", `/api/edits/${made.id}/ai`, { instruction: "make a better title" }, as(who)));
    expect(asked.jobId, JSON.stringify(asked)).toBeDefined();
    const quoted = asked.credits as number;
    // The most one AI edit is said to cost (docs/phase2-editing.md, "AI edit").
    await event(asked.jobId, { type: "step_done", step: "aiedit", usage: [{ kind: "ai", provider: "openrouter", units: 1000, costUsd: 0.17 }] });
    await env.FILES.put(`u/${who.id}/j/${asked.jobId}/patch.json`, JSON.stringify({ patch: {}, summary: "Nothing to change." }));
    await event(asked.jobId, { type: "done" });

    expect(before - (await balance(who))).toBeLessThanOrEqual(quoted);
  });
});

const KEY = Buffer.from("made-up-webhook-key-made-up-webhook-key");
const ON: Partial<Env> = {
  PAYMENTS_ENABLED: "true",
  DODO_API_URL: "https://dodo.test",
  DODO_API_KEY: "made-up-dodo-key",
  DODO_WEBHOOK_SECRET: `whsec_${KEY.toString("base64")}`,
  DODO_PRODUCT_SMALL: "pdt_small",
  DODO_PRODUCT_MEDIUM: "pdt_medium",
  DODO_PRODUCT_LARGE: "pdt_large",
  ALERT_EMAIL: "founder@example.com",
};

async function paymentMessage(key: Buffer): Promise<Response> {
  const id = `evt_${crypto.randomUUID()}`;
  const at = Math.floor(Date.now() / 1000);
  const body = JSON.stringify({ type: "payment.succeeded", data: { payment_id: "pay_lost" } });
  const hmac = await crypto.subtle.importKey("raw", key, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const signature = Buffer.from(await crypto.subtle.sign("HMAC", hmac, new TextEncoder().encode(`${id}.${at}.${body}`))).toString("base64");
  return call("POST", "/internal/payments/dodo", body, {
    headers: { origin: "", "webhook-id": id, "webhook-timestamp": String(at), "webhook-signature": `v1,${signature}` },
    env: ON,
  });
}

/** The minute's run, then whether the founder was emailed about payments. */
async function founderTold(): Promise<boolean> {
  const here = { ...env, ...ON };
  await maintain(here);
  await watch(here);
  return outside.mails.some((mail) => mail.to === "founder@example.com" && /payment|webhook|dodo/i.test(`${mail.subject} ${mail.text}`));
}

describe("M2: a payment that cannot be turned into credits reaches the founder", () => {
  it("Dodo does not let the payment be read back (wrong or expired API key)", async () => {
    dodo.status = 401;
    expect((await paymentMessage(KEY)).status).toBe(503);
    expect(await founderTold()).toBe(true);
  });

  it("every message is refused (the webhook secret was changed in Dodo only)", async () => {
    for (let n = 0; n < 5; n++) expect((await paymentMessage(Buffer.from("the-new-key-the-new-key-the-new-key"))).status).toBe(401);
    expect(await founderTold()).toBe(true);
  });
});
