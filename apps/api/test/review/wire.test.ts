// SECURITY-REVIEW-wire.md. The test states what must hold; it fails until fixed.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import type { Env } from "../../src/env";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "../helpers";

beforeAll(fakeOutside);
beforeEach(() => outside.reset());

const ON: Partial<Env> = { EDIT_RENDERS: "true" };
const rect = { x: 0, y: 0, width: 1080, height: 1920 };
const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 130 }],
  cuts: [],
  words: [{ text: "Most", start: 100.1, end: 100.4, confidence: 0.9 }],
  parts: [{ start: 100, layout: "auto" }],
  patches: [],
  layout_settings: { speaker_focus: { placement: { picture: rect }, safe_zones: {} } },
  captions: { style: "bold", keywords: [], swears: "show" },
  zooms: [],
  effects: [],
  sounds: { on: false, volume: 1, auto: false, cues: [] },
  recipe: { name: "bold" },
  steps: [],
};

const as = (who: Account): Options => ({ cookie: who.cookie, env: ON });

let seq = 0;
async function event(job: string, body: object): Promise<void> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  await call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}

/** A person with a finished video of one clip, and its document. */
async function editing(duration = 1800): Promise<{ who: Account; job: string; id: string }> {
  const who = await account();
  await grant(who.id, 1000);
  const made = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, as(who));
  const job = (await read(made)).jobId as string;
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", duration, width: 1920, height: 1080, fps: 30 }, audio: "audio.m4a" }));
  await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify(CLIP));
  await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 30 } });
  await event(job, { type: "done" });
  const response = await call("POST", "/api/edits", { jobId: job, clip: 1 }, as(who));
  expect(response.status).toBe(200);
  return { who, job, id: (await read(response)).id };
}

const patch = (who: Account, id: string, rev: number, change: object) => call("PATCH", `/api/edits/${id}`, { rev, patch: change }, as(who));

describe("edit API, starting over", () => {
  it("L2: a page that holds an older version cannot throw a newer one away unasked", async () => {
    const { who, id } = await editing();
    // Changed in another tab, to rev 1.
    expect((await patch(who, id, 0, { title: { lines: ["From the other tab"], highlight: [] } })).status).toBe(200);
    // "Start over" in the tab that still shows rev 0.
    const stale = await call("DELETE", `/api/edits/${id}`, undefined, { ...as(who), headers: { "if-match": '"0"' } });
    expect(stale.status).toBe(409);
  });
});
