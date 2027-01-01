// Changes asked for in words (docs/phase2-editing.md, "AI edit"). The engine is a fake: its events are signed here.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import podcast from "../../../packages/editdoc/test/fixtures/podcast-clip.json";
import { applyPatch, layout, parseEditDoc, toClipFile, type EditDoc } from "../../../packages/editdoc/src/index.ts";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { quick, tidy } from "../src/tidy";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM jobs WHERE status <> 'done' AND id NOT IN (SELECT job_id FROM edits)"].map((sql) => env.DB.prepare(sql)));
});

/** A clip with two filler words and long silences in it. */
const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 110 }],
  cuts: [],
  words: [
    { text: "Um,", start: 100.1, end: 100.4, confidence: 0.9 },
    { text: "editing", start: 100.5, end: 100.9, confidence: 0.9 },
    { text: "uh", start: 101, end: 101.3, confidence: 0.9 },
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

/** A person with a finished video of one clip, opened in the editor. */
async function made(who?: Account): Promise<Made> {
  who ??= await account();
  await grant(who.id, 1000);
  const response = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, as(who));
  const job = (await read(response)).jobId as string;
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", duration: 1800, width: 1920, height: 1080, fps: 30 } }));
  await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify(CLIP));
  await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 10 } });
  await event(job, { type: "done" });
  const edit = await read(await call("POST", "/api/edits", { jobId: job, clip: 1 }, as(who)));
  return { ...who, job, edit: edit.id as string, doc: edit.doc as EditDoc };
}

const ask = (who: Made, instruction: unknown, more: Partial<Env> = {}) => call("POST", `/api/edits/${who.edit}/ai`, { instruction }, as(who, more));
const asked = async (who: Made, instruction = "make a better title") => {
  const response = await ask(who, instruction);
  expect(response.status).toBe(200);
  return (await read(response)).jobId as string;
};
const status = async (who: Made, job: string) => read(await call("GET", `/api/edits/${who.edit}/ai/${job}`, undefined, as(who)));
const patch = (who: Made, rev: number, change: object) => call("PATCH", `/api/edits/${who.edit}`, { rev, patch: change, label: "AI: it" }, as(who));
const balance = async (who: Account) => read(await call("GET", "/api/credits", undefined, as(who)));
const one = <T>(sql: string, ...values: unknown[]) => env.DB.prepare(sql).bind(...values).first<T>();

const TITLE = { title: { lines: ["A better title"], highlight: [] } };
const spent = { type: "step_done", step: "aiedit", usage: [{ kind: "ai", provider: "openrouter", units: 1000, costUsd: 0.02 }] };
/** The engine's end of an AI job: it writes `patch.json`, then says it is done. */
async function finished(who: Account, job: string, made: unknown = { patch: TITLE, summary: "Wrote a new title." }): Promise<Response> {
  if (made !== null) await env.FILES.put(`u/${who.id}/j/${job}/patch.json`, typeof made === "string" ? made : JSON.stringify(made));
  return event(job, { type: "done" });
}

describe("asking the AI for a change", () => {
  it("is off unless switched on, and only the owner's", async () => {
    const who = await made();
    for (const off of [{ AI_EDIT_ENABLED: "false" }, { AI_EDIT_ENABLED: undefined }, { EDITOR_ENABLED: "false" }]) {
      expect((await ask(who, "remove the ums", off)).status).toBe(503);
    }
    expect((await read(await call("GET", `/api/edits/${who.edit}`, undefined, as(who)))).ai).toBe(true);
    expect((await read(await call("GET", `/api/edits/${who.edit}`, undefined, as(who, { AI_EDIT_ENABLED: "false" })))).ai).toBe(false);
    expect((await call("POST", `/api/edits/${who.edit}/ai`, { instruction: "x" }, {})).status).toBe(401);
    const other = await account();
    expect((await call("POST", `/api/edits/${who.edit}/ai`, { instruction: "x" }, as(other))).status).toBe(404);
    for (const bad of ["", "   ", 7, "x".repeat(501)]) expect((await ask(who, bad)).status).toBe(400);
    expect(outside.started).toHaveLength(1);
  });

  it("removes filler words and pauses at once, for nothing", async () => {
    const who = await made();
    const before = await balance(who);
    const answer = await read(await ask(who, "Please remove the ums and pauses"));
    expect(answer).toMatchObject({ credits: 0, rev: 0 });
    expect(answer.jobId).toBeUndefined();
    expect(answer.summary).toMatch(/^Removed 2 filler words, cut \d pauses?, [\d.]+ seconds shorter\.$/);
    expect(await balance(who)).toEqual(before);
    const changed = await read(await patch(who, 0, answer.patch));
    expect(layout(changed.doc, { frames: false }).duration).toBeLessThan(layout(who.doc, { frames: false }).duration - 5);
    expect(toClipFile(changed.doc, CLIP.video).unsupported).toEqual([]);
    const again = await read(await ask(who, "remove the ums"));
    expect(again).toMatchObject({ patch: {}, summary: "There were no filler words or pauses to remove." });
  });

  it("starts one small job for anything else, on the document without what was measured", async () => {
    const who = await made();
    const before = await balance(who);
    const response = await read(await ask(who, "make  a better\ntitle"));
    expect(response).toMatchObject({ credits: 8, rev: 0 });
    const job = response.jobId as string;
    expect((await balance(who)).held).toBe(before.held + 8);
    const sent = outside.started.at(-1)!.body as Record<string, any>;
    const prefix = `u/${who.id}/j/${job}/`;
    expect(sent).toMatchObject({ jobId: job, kind: "ai_edit", r2Prefix: prefix, maxSeconds: 11, ai: { instruction: "make a better title" }, options: { language: "en" } });
    expect(await (await env.FILES.get(`${prefix}edit.json`))!.json()).toEqual(who.doc);
    expect((await status(who, job)).status).toBe("working");
    expect((await call("POST", `/api/edits/${who.edit}/ai`, { instruction: "x", rev: 3 }, as(who))).status).toBe(409);
    const listed = await read(await call("GET", "/api/jobs", undefined, as(who)));
    expect(listed.jobs.map((each: { jobId: string }) => each.jobId)).toEqual([who.job]);
    // The same again is the same job; anything else waits.
    expect(await read(await ask(who, "make a better title"))).toEqual({ jobId: job, credits: 0, rev: 0 });
    expect((await ask(who, "something else")).status).toBe(429);
    expect((await balance(who)).held).toBe(before.held + 8);
  });

  it("starts one job when asked twice at once", async () => {
    const who = await made();
    const both = await Promise.all([ask(who, "one thing"), ask(who, "another thing")]);
    expect(both.map((response) => response.status).sort()).toEqual([200, 429]);
    expect(await one("SELECT COUNT(*) AS n FROM jobs WHERE user_id = ?1 AND kind = 'ai_edit'", who.id)).toEqual({ n: 1 });
  });

  it("keeps what is suggested, charged by cost, until it is applied as the AI's change", async () => {
    const who = await made();
    const before = await balance(who);
    const job = await asked(who);
    await event(job, spent);
    expect((await finished(who, job)).status).toBe(200);
    expect((await env.FILES.list({ prefix: `u/${who.id}/j/${job}/` })).objects).toEqual([]);
    expect(await status(who, job)).toMatchObject({ status: "ready", rev: 0, patch: TITLE, summary: "Wrote a new title." });
    // 0.02 dollars times the margin of 3.
    expect((await balance(who)).balance).toBe(before.balance - 6);
    expect((await balance(who)).held).toBe(before.held);
    expect((await read(await call("GET", `/api/edits/${who.edit}`, undefined, as(who)))).rev).toBe(0);
    expect((await patch(who, 0, (await status(who, job)).patch)).status).toBe(200);
    expect(await one("SELECT by FROM edit_steps WHERE edit_id = ?1", who.edit)).toEqual({ by: "ai" });
    expect(await one("SELECT suggestion_json AS kept FROM edits WHERE id = ?1", who.edit)).toEqual({ kept: null });
    expect(await status(who, job)).toMatchObject({ status: "failed", error: { code: "stale_edit" } });
    // The same words sent again are the person's.
    expect((await patch(who, 1, TITLE)).status).toBe(200);
    expect(await one("SELECT by FROM edit_steps WHERE edit_id = ?1 AND seq = 2", who.edit)).toEqual({ by: "person" });
  });

  it("charges for work on a clip that changed meanwhile, and suggests nothing", async () => {
    const who = await made();
    const job = await asked(who);
    expect((await patch(who, 0, TITLE)).status).toBe(200);
    await event(job, spent);
    await finished(who, job, { patch: { title: null }, summary: "Removed the title." });
    expect(await status(who, job)).toMatchObject({ status: "failed", error: { code: "stale_edit" } });
    expect(await one("SELECT COALESCE(-SUM(delta), 0) AS n FROM credit_ledger WHERE job_id = ?1 AND kind = 'charge'", job)).toEqual({ n: 6 });
  });

  it("charges a failed job what the model cost, unless the fault was ours or no model was paid", async () => {
    const charged = async (usage: object[], code: string) => {
      const who = await made();
      const job = await asked(who);
      expect((await event(job, { type: "failed", step: "aiedit", usage, error: { code } })).status).toBe(200);
      expect((await balance(who)).held).toBe(0);
      expect(await status(who, job)).toMatchObject({ status: "failed" });
      return (await one<{ n: number }>("SELECT COALESCE(-SUM(delta), 0) AS n FROM credit_ledger WHERE job_id = ?1 AND kind = 'charge'", job))!.n;
    };
    const machine = { kind: "compute", provider: "modal", units: 10, costUsd: 0.001 };
    // 0.021 dollars times the margin of 3, rounded up.
    expect(await charged([...spent.usage, machine], "bad_reply")).toBe(7);
    expect(await charged(spent.usage, "key_refused")).toBe(0);
    expect(await charged([machine], "bad_input")).toBe(0);
  });

  it("fails the job when what comes back is not a change the editor takes", async () => {
    const changes = [{ assets: { main: { duration: 1 } } }, { canvas: { fps: 60 } }, { video: { order: [] } }, { audio: { voice: { gain: 3 } } }];
    for (const file of [...changes.map((change) => ({ patch: change, summary: "x" })), null, "not json", { patch: "no", summary: "x" }]) {
      const who = await made();
      const job = await asked(who);
      await event(job, spent);
      expect((await finished(who, job, file)).status).toBe(200);
      expect(await status(who, job), JSON.stringify(file)).toMatchObject({ status: "failed", error: { code: "bad_reply" } });
      expect(await one("SELECT suggestion_json AS kept FROM edits WHERE id = ?1", who.edit)).toEqual({ kept: null });
      expect((await balance(who)).held).toBe(0);
      // The model was paid for, so it is charged.
      expect(await one("SELECT COALESCE(-SUM(delta), 0) AS n FROM credit_ledger WHERE job_id = ?1 AND kind = 'charge'", job)).toEqual({ n: 6 });
    }
  });

  it("takes, suggests and asks for motion graphics only where they are switched on", async () => {
    const ON = { MOTION_ENABLED: "true" };
    const who = await made();
    const moment = { kind: "count", from: { src: 100.5 }, to: { src: 103.5 }, value: 99000, text: "people" };
    const put = { motion: { m1: moment } };
    const send = (rev: number, change: object, more: Partial<Env> = {}) => call("PATCH", `/api/edits/${who.edit}`, { rev, patch: change, label: "Motion" }, as(who, more));
    const view = async (more: Partial<Env> = {}) => read(await call("GET", `/api/edits/${who.edit}`, undefined, as(who, more)));

    // Off: none is put on, and a suggestion of one is not a change the editor takes.
    expect((await view()).motion).toBe(false);
    const design = { motionStyle: { look: "stage", accent: "#fff", fonts: "bold" } };
    for (const change of [put, design]) {
      const refused = await send(0, change);
      expect(refused.status).toBe(503);
      expect(await read(refused)).toMatchObject({ code: "not_yet" });
    }
    const off = await asked(who);
    expect((outside.started.at(-1) as unknown as { body: { ai: object } }).body.ai).toEqual({ instruction: "make a better title" });
    await event(off, spent);
    await finished(who, off, { patch: put, summary: "Added 1 motion graphic." });
    expect(await status(who, off)).toMatchObject({ status: "failed", error: { code: "bad_reply" } });

    // On: the job is told, the suggestion is kept and the change taken.
    expect((await view(ON)).motion).toBe(true);
    const job = (await read(await ask(who, "add motion graphics", ON))).jobId as string;
    expect((outside.started.at(-1) as unknown as { body: { ai: object } }).body.ai).toEqual({ instruction: "add motion graphics", motion: true });
    await event(job, spent);
    await env.FILES.put(`u/${who.id}/j/${job}/patch.json`, JSON.stringify({ patch: put, summary: "Added 1 motion graphic." }));
    const done = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, type: "done" });
    await call("POST", `/internal/jobs/${job}/events`, done, { env: ON, headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, done) } });
    expect(await status(who, job)).toMatchObject({ status: "ready", patch: put });
    expect((await send(0, put, ON)).status).toBe(200);
    expect((await view(ON)).doc.motion).toEqual(put.motion);
    // A limit of the document is held.
    expect((await send(1, { motion: { m1: { value: -1 } } }, ON)).status).toBe(400);
    // Switched off again: what is there can still be taken off, and let go of a part that is cut away, not changed.
    expect((await send(1, { motion: { m1: { value: 5 } } })).status).toBe(503);
    expect((await send(1, { motion: { m1: { from: { src: 101, seg: null } } } })).status).toBe(503);
    expect((await send(1, { motion: { m1: { from: { seg: null }, to: { seg: null } } } })).status).toBe(200);
    expect((await send(2, { motion: { m1: null } })).status).toBe(200);
    // The design too: put on only where motion graphics are, taken off anywhere.
    expect((await send(3, design, ON)).status).toBe(200);
    expect((await send(4, { motionStyle: { accent: "#000000" } })).status).toBe(503);
    expect((await send(4, { motionStyle: null })).status).toBe(200);
  });

  it("makes no clips, whatever its engine says", async () => {
    const who = await made();
    const job = await asked(who);
    expect((await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "x", seconds: 3 } })).status).toBe(400);
    expect(await one("SELECT COUNT(*) AS n FROM clips WHERE job_id = ?1", job)).toEqual({ n: 0 });
  });

  it("can be discarded, while it works and after", async () => {
    const who = await made();
    const drop = (job: string, by: Account = who) => call("DELETE", `/api/edits/${who.edit}/ai/${job}`, undefined, as(by));
    const first = await asked(who);
    expect((await drop(first, await account())).status).toBe(404);
    expect((await drop(who.job)).status).toBe(404);
    expect((await drop(first)).status).toBe(200);
    expect((await balance(who)).held).toBe(0);
    expect(await status(who, first)).toMatchObject({ status: "failed", error: { code: "cancelled" } });
    const second = await asked(who);
    await finished(who, second);
    expect((await drop(second)).status).toBe(200);
    expect(await status(who, second)).toMatchObject({ status: "failed", error: { code: "gone" } });
    expect((await patch(who, 0, TITLE)).status).toBe(200);
    expect(await one("SELECT by FROM edit_steps WHERE edit_id = ?1", who.edit)).toEqual({ by: "person" });
  });

  it("keeps one suggestion an account, and shows it in the export", async () => {
    const who = await made();
    const first = await asked(who);
    await finished(who, first);
    const other = await made(who);
    const second = await asked(other);
    await finished(who, second);
    expect((await status(who, first)).status).toBe("failed");
    expect((await status(other, second)).status).toBe("ready");
    const out = await read(await call("POST", "/api/me/export", undefined, as(who)));
    expect(out.edits.filter((edit: any) => edit.aiSuggestion).map((edit: any) => edit.id)).toEqual([other.edit]);
    expect(out.jobs.map((job: any) => job.instruction).filter(Boolean)).toEqual(["make a better title", "make a better title"]);
  });

  it("stops after ten failed a day, charged as they are, and leaves clip-making alone", async () => {
    const who = await made();
    for (let n = 0; n < 10; n++) {
      const job = await asked(who);
      await event(job, spent);
      await finished(who, job, null);
    }
    expect((await ask(who, "once more")).status).toBe(429);
    const clips = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, as(who));
    expect(clips.status).toBe(200);
  });

  it("is limited to thirty jobs an hour", async () => {
    const who = await made();
    await grant(who.id, 5000);
    for (let n = 0; n < 30; n++) {
      const job = await asked(who);
      await call("DELETE", `/api/edits/${who.edit}/ai/${job}`, undefined, as(who));
    }
    expect((await ask(who, "once more")).status).toBe(429);
  });
});

describe("cutting fillers and pauses without a model", () => {
  it("takes only the plain asks, as the engine does", () => {
    for (const plain of ["remove the ums", "Please cut all the pauses", "delete silences", "take out the uhs and ums", "get rid of the filler words"]) {
      expect(quick(plain), plain).not.toBeNull();
    }
    for (const more of ["make it punchier", "remove the ums and make the captions bigger", "remove the words", "don't remove the pauses", "remove the part about pauses", "remove", "keep the ums", "add a pause"]) {
      expect(quick(more), more).toBeNull();
    }
  });

  it("unpins what was pinned to a part that goes, and stays a document the editor takes", () => {
    const doc = (parseEditDoc(structuredClone(podcast), { reorder: true }) as { ok: true; doc: EditDoc }).doc;
    for (const word of Object.values(doc.captions.words)) if (word.s === 7.16) word.text = "Um,";
    const made = tidy(doc, "en", { fillers: true, pauses: true });
    const applied = applyPatch(doc, made.patch, { reorder: true });
    expect(applied.ok).toBe(true);
    expect(made.summary).toContain("1 filler word");
    expect(tidy(doc, "xx", { fillers: true, pauses: false }).patch).toBeNull();
  });

  it("cuts nothing that the person brought back", () => {
    const doc = (parseEditDoc(structuredClone(podcast), { reorder: true }) as { ok: true; doc: EditDoc }).doc;
    for (const word of Object.values(doc.captions.words)) if (word.s === 7.16) word.text = "Um,";
    const pauses = tidy(doc, "en", { fillers: false, pauses: true }).patch;
    doc.cuts = { c1: { in: 7.1, out: 7.5, reason: "filler", keep: true } };
    expect(tidy(doc, "en", { fillers: true, pauses: false }).patch).toBeNull();
    doc.cuts = { c1: { in: 0, out: doc.assets.main!.duration!, reason: "pause" } };
    expect(tidy(doc, "en", { fillers: false, pauses: true }).patch).toEqual(pauses);
    doc.cuts.c1!.keep = true;
    expect(tidy(doc, "en", { fillers: true, pauses: true }).patch).toBeNull();
  });
});
