// SECURITY-REVIEW-aiapi.md. The test states what must hold; it fails until fixed.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../../src/crypto";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "../helpers";

beforeAll(fakeOutside);
beforeEach(() => outside.reset());

const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 130 }],
  cuts: [],
  words: [{ text: "Most", start: 100.1, end: 100.4, confidence: 0.9 }],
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

const as = (who: Account): Options => ({ cookie: who.cookie });
let seq = 0;
async function event(job: string, body: object): Promise<Response> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  return call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}

const video = { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } };

/** A person with a finished video of one clip, opened in the editor. */
async function opened() {
  const who = await account();
  await grant(who.id, 1000);
  const job = (await read(await call("POST", "/api/jobs", video, as(who)))).jobId as string;
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", duration: 1800, width: 1920, height: 1080, fps: 30 } }));
  await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify(CLIP));
  await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 30 } });
  await event(job, { type: "done" });
  const edit = (await read(await call("POST", "/api/edits", { jobId: job, clip: 1 }, as(who)))).id as string;
  return { ...who, edit };
}

describe("AI edit API", () => {
  it("L1: AI edits that fail do not stop a person making clips", async () => {
    const who = await opened();
    for (let n = 0; n < 5; n++) {
      const job = (await read(await call("POST", `/api/edits/${who.edit}/ai`, { instruction: `zoom in slowly ${n}` }, as(who)))).jobId as string;
      await event(job, { type: "step_done", step: "aiedit", usage: [{ kind: "ai", provider: "openrouter", units: 1000, costUsd: 0.02 }] });
      // The model's change is one the editor does not take: the job fails and nothing is charged.
      await env.FILES.put(`u/${who.id}/j/${job}/patch.json`, JSON.stringify({ patch: { video: { order: [] } }, summary: "x" }));
      await event(job, { type: "done" });
    }
    expect((await call("POST", "/api/jobs", video, as(who))).status).toBe(200);
  });
});
