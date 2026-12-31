// Review of the edit API (SECURITY-REVIEW-editapi.md). Each test states what must hold; they fail until fixed.
// The budgets below (150 MB an account, 120 refused renders an hour) are the review's; a fix may choose its own.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import restore from "../../../../deploy/cloudflare/RESTORE.md?raw";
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

describe("edit API, what a person's edits may take of the database", () => {
  it("counts the history's cap in bytes, not characters", async () => {
    const { who, id } = await editing();
    // 600 words said over a minute of the source, each 100 characters of 3 bytes.
    const words = (letter: string) => ({
      captions: { words: Object.fromEntries(Array.from({ length: 600 }, (_, i) => [`x${i}`, { s: 200 + i / 10, e: 200 + i / 10 + 0.05, text: letter.repeat(100) }])) },
    });
    for (let rev = 0; rev < 20; rev++) expect((await patch(who, id, rev, words(rev % 2 ? "क" : "म"))).status).toBe(200);
    const held = await env.DB.prepare("SELECT SUM(length(CAST(patch_json AS BLOB)) + length(CAST(inverse_json AS BLOB))) AS n FROM edit_steps WHERE edit_id = ?1")
      .bind(id)
      .first<{ n: number }>();
    expect(held!.n).toBeLessThanOrEqual(4_000_000);
  });

  it("has a limit for all of one account's edits together", async () => {
    const { who, job, id } = await editing();
    // 150 more documents of 1 MB (the API allows 200 of them, each with 4 MB of history besides).
    for (let n = 2; n < 152; n += 10) {
      await env.DB.batch(
        Array.from({ length: 10 }, (_, i) =>
          env.DB.prepare(
            `INSERT INTO edits (id, user_id, job_id, clip, rev, doc_json, mark, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, replace(hex(zeroblob(500000)), '0', 'a'), '', 0, 0)`,
          ).bind(`big-${who.id}-${n + i}`, who.id, job, n + i),
        ),
      );
    }
    // (The first fixture used printf, which D1 cuts off at 100,000 characters: 15 MB where 150 were meant.)
    const held = await env.DB.prepare("SELECT SUM(length(doc_json)) AS n FROM edits WHERE user_id = ?1").bind(who.id).first<{ n: number }>();
    expect(held!.n).toBeGreaterThan(150_000_000);
    const response = await patch(who, id, 0, { title: { lines: ["One more"], highlight: [] } });
    expect([413, 429]).toContain(response.status);
  });
});

// The engine fetches one window of the source, from the earliest kept moment to the latest (`crates/step` render.rs
// `span`), so what a render costs goes with that window, not with how long the finished video is.
describe("edit API, what a render holds", () => {
  it("does not start a short render that needs hours of the source for the price of a few seconds", async () => {
    const { who, id } = await editing(14_400);
    const changed = await patch(who, id, 0, {
      video: { order: ["s1", "far"], segments: { s1: { in: 100, out: 102 }, far: { asset: "main", in: 14_000, out: 14_002 } } },
    });
    expect(changed.status).toBe(200);
    // Refused (this test), or fetched stretch by stretch by the engine (then say so in docs/phase2-editing.md).
    expect([400, 422]).toContain((await call("POST", `/api/edits/${id}/render`, { rev: 1 }, as(who))).status);
  });

  it("holds for the proxy, as the quote of a video's clips does, when a link goes through one", async () => {
    const { who, id } = await editing();
    const proxy = { cookie: who.cookie, env: { ...ON, YOUTUBE_PROXY: "true", PROXY_USD_PER_GB: "4" } as Partial<Env> };
    const response = await call("POST", `/api/edits/${id}/render`, { rev: 0 }, proxy);
    expect(response.status).toBe(200);
    // A 30 s clip with 10 s either side at 450 kB/s is about 0.03 GB: 0.13 USD, 39 credits at a margin of 3.
    expect((await read(response)).credits).toBeGreaterThanOrEqual(30);
  });
});

describe("edit API, limits and operations", () => {
  it("limits renders that are refused, which read and check the whole clip each time", async () => {
    const { who, id } = await editing();
    await patch(who, id, 0, { texts: { t1: { kind: "text", text: "hello", from: { t: 0 }, to: { t: 2 }, x: 0.5, y: 0.5 } } });
    const seen = new Set<number>();
    for (let i = 0; i < 121 && !seen.has(429); i++) seen.add((await call("POST", `/api/edits/${id}/render`, { rev: 1 }, as(who))).status);
    expect([...seen]).toContain(429);
  });

  it("RESTORE.md deletes a deleted account's edits again, before its jobs", () => {
    const tables = /for table in ([^;]+); do/.exec(restore)![1]!.split(/\s+/);
    expect(tables).toContain("edit_steps");
    expect(tables).toContain("edits");
    expect(tables.indexOf("edit_steps")).toBeLessThan(tables.indexOf("edits"));
    expect(tables.indexOf("edits")).toBeLessThan(tables.indexOf("jobs"));
  });
});
