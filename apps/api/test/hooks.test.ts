// Hooks, titles and thumbnails (docs/phase2-editing.md, "Hooks, title and thumbnails"). The engine is a fake: its events are signed here.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hookPatch, openingPatch, toClipFile, type EditDoc } from "../../../packages/editdoc/src/index.ts";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM jobs WHERE status <> 'done' AND id NOT IN (SELECT job_id FROM edits)"].map((sql) => env.DB.prepare(sql)));
});

const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 110 }],
  cuts: [],
  words: [
    { text: "editing", start: 100.5, end: 100.9, confidence: 0.9 },
    { text: "works", start: 104, end: 104.5, confidence: 0.9 },
  ],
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

interface Made extends Account {
  job: string;
  edit: string;
  doc: EditDoc;
}

async function made(clip: object = CLIP): Promise<Made> {
  const who = await account();
  await grant(who.id, 1000);
  const response = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, as(who));
  const job = (await read(response)).jobId as string;
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", duration: 1800, width: 1920, height: 1080, fps: 30 } }));
  await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify(clip));
  await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 10 } });
  await event(job, { type: "done" });
  const edit = await read(await call("POST", "/api/edits", { jobId: job, clip: 1 }, as(who)));
  return { ...who, job, edit: edit.id as string, doc: edit.doc as EditDoc };
}

const one = <T>(sql: string, ...values: unknown[]) => env.DB.prepare(sql).bind(...values).first<T>();
const balance = async (who: Account) => read(await call("GET", "/api/credits", undefined, as(who)));
const ask = (who: Made, rev = who.doc.rev, more: Partial<Env> = {}) => call("POST", `/api/edits/${who.edit}/hooks`, { rev }, as(who, more));
const get = (who: Account, path: string, more: Partial<Env> = {}) => call("GET", path, undefined, as(who, more));
const listed = async (who: Made) => read(await get(who, `/api/edits/${who.edit}/hooks`));
const status = async (who: Made, job: string) => read(await get(who, `/api/edits/${who.edit}/hooks/${job}`));
const spent = { type: "step_done", step: "hooks", usage: [{ kind: "ai", provider: "openrouter", units: 1000, costUsd: 0.02 }] };
/** The engine's end of a hooks job: it writes `hooks.json`, then says it is done. */
async function finished(who: Account, job: string, wrote: unknown): Promise<Response> {
  await env.FILES.put(`u/${who.id}/j/${job}/hooks.json`, typeof wrote === "string" ? wrote : JSON.stringify(wrote));
  await event(job, spent);
  return event(job, { type: "done" });
}

const WROTE = {
  openings: [
    { words: "one two three four five six seven eight nine ten", line: "editing\u202e works", at: 0.5 },
    { words: "", line: "nothing to show", at: 1 },
    { words: "no time", line: "x", at: "soon" },
    { words: "a fourth is not read", line: "x", at: 1 },
  ],
  titles: ["A title", "x".repeat(200), 7],
  thumbnails: ["STOP THIS"],
  asked: 1,
};

describe("hooks, titles and thumbnail words", () => {
  it("is off unless switched on, and only the owner's", async () => {
    const who = await made();
    for (const off of [{ HOOKS_ENABLED: "false" }, { HOOKS_ENABLED: undefined }, { EDITOR_ENABLED: "false" }]) {
      expect((await ask(who, 0, off)).status).toBe(503);
      for (const path of ["hooks", "thumbs", "thumbs/1"]) expect((await get(who, `/api/edits/${who.edit}/${path}`, off)).status).toBe(503);
    }
    expect((await read(await get(who, `/api/edits/${who.edit}`))).hooks).toBe(true);
    expect((await read(await get(who, `/api/edits/${who.edit}`, { HOOKS_ENABLED: "false" }))).hooks).toBe(false);
    const other = await account();
    expect((await call("POST", `/api/edits/${who.edit}/hooks`, { rev: 0 }, {})).status).toBe(401);
    expect((await call("POST", `/api/edits/${who.edit}/hooks`, { rev: 0 }, as(other))).status).toBe(404);
    for (const path of ["hooks", "thumbs", "thumbs/1"]) expect((await get(other, `/api/edits/${who.edit}/${path}`)).status).toBe(404);
    expect((await ask(who, 3)).status).toBe(409);
    expect(outside.started).toHaveLength(1);
  });

  it("starts one small job, keeps what it brings held to its limits, and picking one loses none", async () => {
    const who = await made();
    const before = await balance(who);
    const response = await read(await ask(who));
    expect(response).toMatchObject({ credits: 9, rev: 0 });
    const job = response.jobId as string;
    const prefix = `u/${who.id}/j/${job}/`;
    expect(outside.started.at(-1)!.body).toMatchObject({ jobId: job, kind: "hooks", r2Prefix: prefix, maxSeconds: 11, options: { language: "en" } });
    expect(await (await env.FILES.get(`${prefix}edit.json`))!.json()).toEqual(who.doc);
    expect((await status(who, job)).status).toBe("working");
    expect(await read(await ask(who))).toEqual({ jobId: job, credits: 0, rev: 0 });
    expect(await listed(who)).toEqual({ openings: [], titles: [], thumbnails: [] });

    expect((await finished(who, job, WROTE)).status).toBe(200);
    const options = {
      openings: [{ words: "one two three four five six seven eight", line: "editing works", at: 0.5 }],
      titles: ["A title", "x".repeat(60)],
      thumbnails: ["STOP THIS"],
    };
    expect(await status(who, job)).toEqual({ jobId: job, status: "ready", rev: 0, ...options });
    expect(await env.FILES.head(`${prefix}edit.json`)).toBeNull();
    expect(await env.FILES.head(`${prefix}hooks.json`)).toBeNull();
    const after = await balance(who);
    expect(after.held).toBe(before.held);
    expect(after.balance).toBeLessThan(before.balance);

    const patched = await call("PATCH", `/api/edits/${who.edit}`, { rev: 0, patch: hookPatch(who.doc, options.openings[0]!.words), label: "Hook" }, as(who));
    expect(patched.status).toBe(200);
    expect((await read(patched)).doc.texts.hook.text).toBe(options.openings[0]!.words);
    expect(await listed(who)).toEqual(options);
    const exported = await read(await call("POST", "/api/me/export", { password: "correct horse battery" }, as(who)));
    expect(exported.edits[0].suggestedHooks).toMatchObject(options);
  });

  it("fails when what came back cannot be used, and charges only what the model cost", async () => {
    const who = await made();
    for (const wrote of ["not json", { openings: [], titles: [] }, { openings: "x" }]) {
      const job = (await read(await ask(who))).jobId as string;
      await finished(who, job, wrote);
      expect(await one("SELECT status FROM jobs WHERE id = ?1", job)).toEqual({ status: "failed" });
      expect((await status(who, job)).status).toBe("failed");
    }
    expect((await balance(who)).held).toBe(0);
    expect(await listed(who)).toEqual({ openings: [], titles: [], thumbnails: [] });
  });

  it("stops a job that is not wanted", async () => {
    const who = await made();
    const job = (await read(await ask(who))).jobId as string;
    expect((await call("DELETE", `/api/edits/${who.edit}/hooks/${job}`, undefined, as(who))).status).toBe(200);
    expect(await one("SELECT status FROM jobs WHERE id = ?1", job)).toEqual({ status: "cancelled" });
    expect((await status(who, job)).status).toBe("failed");
    expect((await balance(who)).held).toBe(0);
  });

  it("carries the clip's best moment into the editor, to open with or not", async () => {
    const who = await made({ ...CLIP, best_moment: { start: 104, end: 106, by: "model" } });
    expect(who.doc.opening).toEqual({ start: 104, end: 106 });
    const patched = await read(await call("PATCH", `/api/edits/${who.edit}`, { rev: 0, patch: openingPatch(who.doc, true), label: "Opening" }, as(who)));
    expect(patched.doc.opening).toEqual({ start: 104, end: 106, first: true });
    expect(toClipFile(patched.doc, CLIP.video).clip.best_moment).toMatchObject({ start: 104, end: 106 });
    expect((await made()).doc.opening).toBeUndefined();
  });

  it("gives the frames the render saved, and nothing else", async () => {
    const who = await made();
    const folder = `u/${who.id}/j/${who.job}/thumbs/1`;
    expect(await read(await get(who, `/api/edits/${who.edit}/thumbs`))).toEqual({ frames: [] });
    await env.FILES.put(`${folder}.json`, JSON.stringify({ version: 1, frames: [{ across: 0.5, top: 0.25 }, { across: 7, top: 0.2 }] }));
    const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]);
    await env.FILES.put(`${folder}/1.jpg`, jpeg);
    await env.FILES.put(`${folder}/2.jpg`, "<html>not a picture</html>");
    expect(await read(await get(who, `/api/edits/${who.edit}/thumbs`))).toEqual({ frames: [{ face: { across: 0.5, top: 0.25 } }, { face: null }] });
    const frame = await get(who, `/api/edits/${who.edit}/thumbs/1`);
    expect([frame.status, frame.headers.get("content-type"), frame.headers.get("x-content-type-options")]).toEqual([200, "image/jpeg", "nosniff"]);
    expect(frame.headers.get("access-control-allow-origin")).toBe("https://app.test");
    expect(new Uint8Array(await frame.arrayBuffer())).toEqual(jpeg);
    for (const k of ["2", "3", "4", "0", "x", "1.5"]) expect((await get(who, `/api/edits/${who.edit}/thumbs/${k}`)).status).toBe(404);
  });
});
