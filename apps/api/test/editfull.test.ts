// "Edit my video" (kind `edit_full`, docs/phase2-editing.md): an upload cut tight as one video. The engine is a fake: it
// "wrote" the edit document below into the bucket, and its events are signed here.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { admit } from "../src/admission";
import { maintain } from "../src/maintenance";
import { hmacHex, sha256Hex } from "../src/crypto";
import type { Env } from "../src/env";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "./helpers";
import { mp4, sha256 } from "./mp4";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM jobs WHERE status <> 'done' AND id NOT IN (SELECT job_id FROM edits UNION SELECT job_id FROM clips)"].map((sql) => env.DB.prepare(sql)));
});

const ON: Partial<Env> = { EDITOR_ENABLED: "true", EDIT_RENDERS: "true" };
const MEASURED = { duration: 600, width: 1920, height: 1080, fps: 30 };

/** `doc.json` as the engine's `clean` step writes it, for a 16:9 video. */
const DOC = {
  format: "clipkit.edit",
  version: 1,
  id: "edit",
  rev: 0,
  canvas: { width: 1080, height: 608, fps: 30 },
  assets: { main: { kind: "video", width: 1920, height: 1080, duration: 600, fps: 30 } },
  video: { order: ["s1", "s2"], segments: { s1: { asset: "main", in: 0, out: 20 }, s2: { asset: "main", in: 23, out: 60 } } },
  framing: { f1: { asset: "main", at: 0, layout: "speaker_focus" } },
  layouts: { speaker_focus: {} },
  captions: { style: "bold", keywords: [], words: { w1: { s: 1, e: 1.4, text: "Hello" }, w2: { s: 21, e: 21.3, text: "um" } } },
  cuts: { c1: { in: 20, out: 23, reason: "filler", level: "light" }, c2: { in: 30, out: 31, reason: "filler", level: "strong" } },
  cutStrength: "normal",
};

let uploads = 0;
/** A finished upload of `who`'s, of `seconds` as the probe measured them. */
async function upload(who: Account, seconds = 600): Promise<string> {
  const id = `up${++uploads}-${who.id.slice(0, 8)}`;
  const key = `u/${who.id}/uploads/${id}/video.mp4`;
  await env.DB.prepare(
    "INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at, duration_seconds) VALUES (?1, ?2, ?3, 'r', 'talk.mp4', 5, 'video/mp4', 5, 'complete', unixepoch(), ?4)",
  )
    .bind(id, who.id, key, seconds)
    .run();
  return key;
}

const as = (who: Account, more: Partial<Env> = {}): Options => ({ cookie: who.cookie, env: { ...ON, ...more } });
const request = (key: string, more: object = {}) => ({ kind: "edit_full", source: { type: "upload", key }, ...more });

async function person(credits = 1000): Promise<Account> {
  const who = await account();
  await grant(who.id, credits);
  return who;
}

let seq = 0;
async function event(job: string, body: object): Promise<Response> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  return call("POST", `/internal/jobs/${job}/events`, text, { env: ON, headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}

const balance = async (who: Account) => read(await call("GET", "/api/credits", undefined, as(who)));
const count = async (sql: string, ...values: unknown[]) => (await env.DB.prepare(sql).bind(...values).first<{ n: number }>())!.n;
const ai = (costUsd: number) => [{ kind: "ai", provider: "openrouter", units: 1, costUsd }];

async function started(who: Account, more: object = {}): Promise<string> {
  const response = await call("POST", "/api/jobs", request(await upload(who), more), as(who));
  expect(response.status).toBe(200);
  return (await read(response)).jobId as string;
}

/** The engine's work on a job, up to its end. `doc`: what it writes as `doc.json`; null writes none. */
async function finished(who: Account, job: string, doc: object | null = DOC): Promise<void> {
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", ...MEASURED } }));
  await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify({ video: { key: "a-video-1", language: "en" } }));
  if (doc) await env.FILES.put(`${prefix}doc.json`, JSON.stringify(doc));
  await event(job, { type: "step_started", step: "clean" });
  await event(job, { type: "step_done", step: "clean", usage: ai(0.03) });
  expect((await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 57 }, usage: ai(0.02) })).status).toBe(200);
  expect((await event(job, { type: "done" })).status).toBe(200);
}

const open = (who: Account, jobId: string) => call("POST", "/api/edits", { jobId, clip: 1 }, as(who));

describe("asking for an edit of a video", () => {
  it("is refused before anything is held: off, a link, choices that are none, too long a recording", async () => {
    const who = await person();
    const key = await upload(who);
    const post = (body: object, more: Partial<Env> = {}) => call("POST", "/api/jobs", body, as(who, more));

    const off = await post(request(key), { EDITOR_ENABLED: "false" });
    expect(off.status).toBe(503);
    expect(await read(off)).toMatchObject({ code: "not_yet" });
    expect((await post(request(key, { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" } }))).status).toBe(400);
    for (const autoEdit of [{ strength: "off" }, { format: "1:1" }, { speed: 2 }, { style: "loud" }, { style: { look: "clean" } }, { style: true }, "strong", []]) {
      expect((await post(request(key, { autoEdit }))).status, JSON.stringify(autoEdit)).toBe(400);
    }
    expect((await post(request(key, { kind: "magic" }))).status).toBe(400);
    expect((await post(request(await upload(await person())))).status).toBe(404);

    const long = await post(request(await upload(who, 902)));
    expect(long.status).toBe(400);
    expect(await read(long)).toMatchObject({ code: "too_long" });
    expect((await call("POST", "/api/jobs/estimate", request(await upload(who, 902)), as(who))).status).toBe(400);
    expect(await balance(who)).toMatchObject({ held: 0 });
    expect(outside.started).toHaveLength(0);
    expect(outside.probed).toHaveLength(0);
    // A recording of 15 minutes is taken, with the second it may be over (crates/engine/limits.json), and no more.
    for (const seconds of [900, 901]) expect((await post(request(await upload(who, seconds)))).status, `${seconds}`).toBe(200);
    expect((await post(request(await upload(who, 901.5)))).status).toBe(400);
  });

  it("is priced by the recording's length, held, and sent to the engine as edit_full", async () => {
    const who = await person();
    const key = await upload(who);
    const estimate = await read(await call("POST", "/api/jobs/estimate", request(key), as(who)));
    expect(estimate).toMatchObject({ credits: 120, etaSeconds: 720 });
    // By the length, rounded up to a whole credit, and at least 10.
    for (const [seconds, credits] of [[900, 180], [61, 13], [51, 11], [50, 10], [2, 10]] as const) {
      expect(await read(await call("POST", "/api/jobs/estimate", request(await upload(who, seconds)), as(who)))).toMatchObject({ credits });
    }
    const job = (await read(await call("POST", "/api/jobs", request(key, { options: { language: "hi", maxClips: 30 } }), as(who)))).jobId as string;
    expect(await balance(who)).toMatchObject({ held: 120 });
    const [sent] = outside.started as unknown as { body: Record<string, any> }[];
    expect(sent!.body).toMatchObject({
      jobId: job,
      kind: "edit_full",
      autoEdit: { strength: "normal", format: "9:16" },
      // The engine writes where the faces are into the document only for an API that says it reads them.
      docFaces: true,
      // With the person's name for the file: the video is titled by it.
      source: { type: "upload", key, name: "talk.mp4" },
      options: { contentType: "auto", language: "hi", maxClips: 1 },
    });
    // What the hold pays for, with the tenth to spare.
    expect(sent!.body.maxSeconds).toBeGreaterThan(600);
    expect(sent!.body.maxSeconds).toBeLessThanOrEqual(901);
    expect(sent!.body.edit).toBeUndefined();
    const view = await read(await call("GET", `/api/jobs/${job}`, undefined, as(who)));
    expect(view).toMatchObject({ kind: "edit_full", title: "talk.mp4" });
    expect(view.steps.map((step: { name: string }) => step.name)).toEqual(["fetch", "transcript", "clean", "render", "finish"]);
    expect((await read(await call("GET", "/api/jobs", undefined, as(who)))).jobs).toMatchObject([{ jobId: job, kind: "edit_full" }]);
  });

  it("is a job like another: refused without credits, and five wait at most", async () => {
    // 100 welcome credits do not reach the 120 of ten minutes.
    const poor = await account();
    const dear = await call("POST", "/api/jobs", request(await upload(poor)), as(poor));
    expect(dear.status).toBe(402);
    const who = await person(5000);
    const paused = { MAX_RUNNING_PER_USER: "0" };
    for (let n = 0; n < 5; n++) expect((await call("POST", "/api/jobs", request(await upload(who)), as(who, paused))).status).toBe(200);
    expect((await call("POST", "/api/jobs", request(await upload(who)), as(who, paused))).status).toBe(429);
  });
});

describe("motion graphics in an edit of a video", () => {
  const MOTION_ON = { MOTION_ENABLED: "true" };
  /** What the engine is told, for a person of their own (so that the job starts at once). */
  const asked = async (autoEdit: object | undefined, more: Partial<Env>) => {
    const who = await person();
    outside.started.length = 0;
    const key = await upload(who);
    const response = await call("POST", "/api/jobs", request(key, autoEdit ? { autoEdit } : {}), as(who, more));
    expect(response.status).toBe(200);
    return (outside.started[0] as unknown as { body: Record<string, any> }).body.autoEdit;
  };

  it("are on unless turned off, only where they are switched on, and cost nothing more", async () => {
    const who = await person(5000);
    expect(await asked(undefined, MOTION_ON)).toEqual({ strength: "normal", format: "9:16", motion: true });
    expect(await asked({ format: "16:9", motion: true }, MOTION_ON)).toEqual({ strength: "normal", format: "16:9", motion: true });
    expect(await asked({ motion: false }, MOTION_ON)).toEqual({ strength: "normal", format: "9:16" });
    // Switched off here, whatever is asked.
    expect(await asked({ motion: true }, {})).toEqual({ strength: "normal", format: "9:16" });
    for (const motion of ["on", 1, null]) {
      expect((await call("POST", "/api/jobs", request(await upload(who), { autoEdit: { motion } }), as(who, MOTION_ON))).status, String(motion)).toBe(400);
    }
    const key = await upload(who);
    for (const motion of [true, false]) {
      expect(await read(await call("POST", "/api/jobs/estimate", request(key, { autoEdit: { motion } }), as(who, MOTION_ON)))).toMatchObject({ credits: 120 });
    }
    expect(await read(await call("GET", "/api/me", undefined, as(who, MOTION_ON)))).toMatchObject({ motion: true });
    expect(await read(await call("GET", "/api/me", undefined, as(who)))).toMatchObject({ motion: false });
  });

  it("leave the clean look as it was asked for, and nothing asks for it unless told", async () => {
    const CLEAN_ON = { CLEAN_ENABLED: "true" };
    expect(await asked({ style: "clean" }, CLEAN_ON)).toEqual({ strength: "normal", format: "9:16", style: "clean" });
    expect(await asked({ style: "clean", format: "16:9" }, { ...MOTION_ON, ...CLEAN_ON })).toEqual({ strength: "normal", format: "16:9", motion: true, style: "clean" });
    expect(await asked({}, {})).not.toHaveProperty("style");
  });

  it("are not asked for when they were switched off while the job waited in line", async () => {
    for (const [after, motion] of [[{}, undefined], [MOTION_ON, true]] as const) {
      const who = await person();
      outside.started.length = 0;
      expect((await call("POST", "/api/jobs", request(await upload(who)), as(who, { ...MOTION_ON, MAX_RUNNING_PER_USER: "0" }))).status).toBe(200);
      expect(outside.started).toHaveLength(0);
      await admit({ ...env, ...ON, ...after });
      const [sent] = outside.started as unknown as { body: Record<string, any> }[];
      expect(sent!.body.autoEdit).toEqual({ strength: "normal", format: "9:16", ...(motion && { motion }) });
    }
  });

  it("open in the editor with each moment to change or take off", async () => {
    const who = await person();
    const job = await started(who);
    const motion = {
      m1: { kind: "side_text", from: { src: 1 }, to: { src: 3.5 }, text: "One habit" },
      m2: { kind: "count", from: { src: 25 }, to: { src: 28 }, value: 40000, text: "people asked" },
    };
    await finished(who, job, { ...DOC, motion });
    const edit = await read(await open(who, job));
    expect(edit.doc.motion).toEqual(motion);

    const patched = await call("PATCH", `/api/edits/${edit.id}`, { rev: edit.rev, patch: { motion: { m1: null, m2: { text: "asked" } } } }, as(who, MOTION_ON));
    expect(patched.status).toBe(200);
    outside.started.length = 0;
    expect((await call("POST", `/api/edits/${edit.id}/render`, { rev: edit.rev + 1 }, as(who, MOTION_ON))).status).toBe(200);
    const [sent] = outside.started as unknown as { body: Record<string, any> }[];
    const clip = await (await env.FILES.get(sent!.body.edit.clipKey))!.json<{ motion: unknown[] }>();
    expect(clip.motion).toMatchObject([{ kind: "count", value: 40000, text: "asked" }]);
    expect(clip.motion).toHaveLength(1);
  });
});

describe("the clean look of an edit", () => {
  const CLEAN_ON = { CLEAN_ENABLED: "true" };
  const post = async (autoEdit: object, more: Partial<Env>) => {
    const who = await person();
    outside.started.length = 0;
    const response = await call("POST", "/api/jobs", request(await upload(who), { autoEdit }), as(who, more));
    return { status: response.status, who, sent: (outside.started[0] as unknown as { body: Record<string, any> } | undefined)?.body.autoEdit };
  };

  it("is taken only where it is switched on", async () => {
    expect(await post({ style: "clean" }, CLEAN_ON)).toMatchObject({ status: 200, sent: { strength: "normal", format: "9:16", style: "clean" } });
    expect((await post({}, CLEAN_ON)).sent).toEqual({ strength: "normal", format: "9:16" });
    for (const style of ["loud", true, null]) expect((await post({ style }, CLEAN_ON)).status, String(style)).toBe(400);
    const off = await post({ style: "clean" }, {});
    expect(off).toMatchObject({ status: 400, sent: undefined });
    expect(await read(await call("GET", "/api/me", undefined, as(off.who, CLEAN_ON)))).toMatchObject({ clean: true });
    expect(await read(await call("GET", "/api/me", undefined, as(off.who)))).toMatchObject({ clean: false });
  });

  it("is not asked for when it was switched off while the job waited in line", async () => {
    const who = await person();
    outside.started.length = 0;
    const key = await upload(who);
    expect((await call("POST", "/api/jobs", request(key, { autoEdit: { style: "clean" } }), as(who, { ...CLEAN_ON, MAX_RUNNING_PER_USER: "0" }))).status).toBe(200);
    await admit({ ...env, ...ON });
    const [sent] = outside.started as unknown as { body: Record<string, any> }[];
    expect(sent!.body.autoEdit).toEqual({ strength: "normal", format: "9:16" });
  });
});

describe("a finished edit of a video", () => {
  it("is a video to download, charged its price, and a document with its cuts", async () => {
    const who = await person();
    const job = await started(who, { autoEdit: { format: "16:9" } });
    // An edit_full job has one clip.
    expect((await event(job, { type: "clip_ready", step: "render", clip: { n: 2, title: "x", seconds: 5 } })).status).toBe(400);
    await finished(who, job);

    const view = await read(await call("GET", `/api/jobs/${job}`, undefined, as(who)));
    expect(view).toMatchObject({ status: "done", editable: true, error: null });
    expect(view.clips).toMatchObject([{ n: 1, seconds: 57 }]);
    expect(view.clips[0].downloadUrl).toContain("my-video.mp4");
    expect(view.steps.every((step: { state: string }) => step.state === "done")).toBe(true);
    // The fixed price, though it cost 15.
    expect(await balance(who)).toMatchObject({ balance: 1100 - 120, held: 0 });

    // The document is there as soon as the job is done, under an id of its own.
    const row = await env.DB.prepare("SELECT id, rev, doc_json FROM edits WHERE job_id = ?1").bind(job).first<{ id: string; rev: number; doc_json: string }>();
    expect(row).toMatchObject({ rev: 0 });
    expect(JSON.parse(row!.doc_json)).toMatchObject({ id: row!.id, cuts: DOC.cuts, cutStrength: "normal", canvas: { height: 608 }, tightened: true });
    const edit = await read(await open(who, job));
    expect(edit).toMatchObject({ id: row!.id, clip: 1, rev: 0 });

    // A cut brought back is an ordinary change, and an export an ordinary render of this job.
    const patched = await call("PATCH", `/api/edits/${row!.id}`, { rev: 0, patch: { cuts: { c1: { keep: true } }, video: { segments: { s1: { out: 23 } } } } }, as(who));
    expect(patched.status).toBe(200);
    outside.started.length = 0;
    const render = await call("POST", `/api/edits/${row!.id}/render`, { rev: 1 }, as(who));
    expect(render.status).toBe(200);
    const [sent] = outside.started as unknown as { body: Record<string, any> }[];
    expect(sent!.body).toMatchObject({ kind: "edit", edit: { sourcePrefix: `u/${who.id}/j/${job}/`, clip: 1 } });
    expect(sent!.body.autoEdit).toBeUndefined();
    const clip = (await env.FILES.get(sent!.body.edit.clipKey))!;
    expect(await clip.json()).toMatchObject({ kept: [{ start: 0, end: 60 }], recipe: { size: "16:9" } });
    // The export is told of as that video, not as clips.
    const { jobId } = await read(render);
    expect(await read(await call("GET", `/api/jobs/${jobId}`, undefined, as(who)))).toMatchObject({ kind: "edit_full" });

    // Theirs alone, and in the export of their data.
    expect((await open(await person(), job)).status).toBe(404);
    const data = await read(await call("POST", "/api/me/export", undefined, as(who)));
    expect(data.jobs[0]).toMatchObject({ kind: "edit_full", autoEdit: { strength: "normal", format: "16:9" } });
    expect(data.edits[0].document.cuts).toMatchObject(DOC.cuts);
  });

  it("keeps where the faces are in its document, through a change and its undoing", async () => {
    const faces = [{ x: 432, y: 121, width: 216, height: 212 }];
    const who = await person();
    const job = await started(who);
    await finished(who, job, { ...DOC, framing: { f1: { ...DOC.framing.f1, faces } } });
    const edit = await read(await open(who, job));
    expect(edit.doc.framing.f1.faces).toEqual(faces);
    expect((await call("PATCH", `/api/edits/${edit.id}`, { rev: 0, patch: { cuts: { c1: { keep: true } } } }, as(who))).status).toBe(200);
    expect((await call("POST", `/api/edits/${edit.id}/undo`, { rev: 1 }, as(who))).status).toBe(200);
    expect((await read(await open(who, job))).doc.framing.f1.faces).toEqual(faces);
  });

  it("takes the default template as a step that can be undone, like any clip", async () => {
    const who = await person();
    await call("POST", "/api/templates", { name: "Mine", style: { captions: { style: "bold", off: true } }, isDefault: true }, as(who));
    const job = await started(who);
    await finished(who, job);
    const edit = await read(await open(who, job));
    expect(edit).toMatchObject({ rev: 1, canUndo: true, doc: { rev: 1, captions: { off: true }, cuts: DOC.cuts } });
    const undone = await read(await call("POST", `/api/edits/${edit.id}/undo`, { rev: 1 }, as(who)));
    expect(undone.doc.captions.off).toBeUndefined();
  });

  it("is charged its price once, however much it cost or however it ends after delivery", async () => {
    const who = await person();
    const job = await started(who);
    await env.FILES.put(`u/${who.id}/j/${job}/doc.json`, JSON.stringify(DOC));
    await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 57 }, usage: ai(5) });
    await event(job, { type: "done" });
    expect(await balance(who)).toMatchObject({ balance: 1100 - 120, held: 0 });
    const later = await started(who);
    await event(later, { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 57 }, usage: ai(0.01) });
    expect(await balance(who)).toMatchObject({ balance: 1100 - 240, held: 0 });
    await event(later, { type: "failed", step: "finish", error: { code: "internal" } });
    expect(await balance(who)).toMatchObject({ balance: 1100 - 240, held: 0 });
  });

  it("stays delivered when its document cannot be kept, and makes it when it can", async () => {
    const who = await person();
    const bad = await started(who);
    await finished(who, bad, { ...DOC, video: { order: ["s9"], segments: {} } });
    expect(await read(await call("GET", `/api/jobs/${bad}`, undefined, as(who)))).toMatchObject({ status: "done", clips: [{ n: 1 }] });
    expect(await count("SELECT COUNT(*) AS n FROM edits WHERE job_id = ?1", bad)).toBe(0);
    expect(await read(await open(who, bad))).toMatchObject({ code: "cannot_edit" });

    const missing = await started(who);
    await finished(who, missing, null);
    expect((await open(who, missing)).status).toBe(410);
    await env.FILES.put(`u/${who.id}/j/${missing}/doc.json`, JSON.stringify(DOC));
    const made = await read(await open(who, missing));
    expect(made.doc.cutStrength).toBe("normal");
    // Started over, it is the engine's document again.
    await call("PATCH", `/api/edits/${made.id}`, { rev: 0, patch: { captions: { off: true } } }, as(who));
    expect((await call("DELETE", `/api/edits/${made.id}`, { rev: 1 }, as(who))).status).toBe(200);
    expect((await read(await open(who, missing))).doc.captions.off).toBeUndefined();
  });

  it("that fails gives the hold back and says why in words for a recording", async () => {
    const who = await person();
    const job = await started(who);
    await event(job, { type: "failed", step: "clean", usage: ai(0.03), error: { code: "too_long" } });
    const view = await read(await call("GET", `/api/jobs/${job}`, undefined, as(who)));
    expect(view).toMatchObject({ status: "failed", error: { code: "too_long" } });
    expect(view.error.message).toContain("10 once cut");
    expect(await balance(who)).toMatchObject({ balance: 1100, held: 0 });
    expect(await count("SELECT COUNT(*) AS n FROM edits WHERE job_id = ?1", job)).toBe(0);
  });

  it("is offered by /api/me only with the editor on", async () => {
    const who = await person();
    expect(await read(await call("GET", "/api/me", undefined, as(who)))).toMatchObject({ editor: true });
    expect(await read(await call("GET", "/api/me", undefined, as(who, { EDITOR_ENABLED: "false" })))).toMatchObject({ editor: false });
  });
});

describe("b-roll in the same go as the edit of a video", () => {
  const BROLL = { BROLL_ENABLED: "true" };
  // (The tests' own settings have it on.)
  const NONE = { BROLL_ENABLED: "false" };
  const WITH = { autoEdit: { format: "16:9", broll: true } };
  type Sent = { body: Record<string, any> };

  const withBroll = async (who: Account, more: object = WITH) => {
    const response = await call("POST", "/api/jobs", request(await upload(who), more), as(who, BROLL));
    expect(response.status).toBe(200);
    return (await read(response)).jobId as string;
  };
  const delivered = (job: string, clip: object) => event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 57, ...clip }, usage: ai(0.02) });
  const charged = async (who: Account) => 1100 - (await balance(who)).balance;

  it("is off unless asked for, and refused while it is switched off", async () => {
    const who = await person(5000);
    for (const [autoEdit, more] of [[{}, BROLL], [{ broll: false }, BROLL], [{ broll: false }, NONE]] as const) {
      outside.started.length = 0;
      const key = await upload(who);
      expect(await read(await call("POST", "/api/jobs/estimate", request(key, { autoEdit }), as(who, more)))).toMatchObject({ credits: 120 });
      const job = (await read(await call("POST", "/api/jobs", request(key, { autoEdit }), as(who, { ...more, MAX_RUNNING_PER_USER: "99", MAX_RUNNING_GLOBAL: "99" })))).jobId as string;
      expect((outside.started[0] as unknown as Sent).body.autoEdit, JSON.stringify(autoEdit)).toEqual({ strength: "normal", format: "9:16" });
      expect(await env.FILES.head(`u/${who.id}/j/${job}/gallery.json`)).toBeNull();
    }
    outside.started.length = 0;
    const held = (await balance(who)).held;
    for (const path of ["/api/jobs/estimate", "/api/jobs"]) {
      const response = await call("POST", path, request(await upload(who), WITH), as(who, NONE));
      expect(response.status, path).toBe(503);
      expect(await read(response)).toMatchObject({ code: "not_yet", message: "B-roll is not open yet." });
    }
    expect(await balance(who)).toMatchObject({ held });
    expect(outside.started).toHaveLength(0);
    for (const broll of ["on", 1, null]) {
      expect((await call("POST", "/api/jobs", request(await upload(who), { autoEdit: { broll } }), as(who, BROLL))).status, String(broll)).toBe(400);
    }
    expect(await read(await call("GET", "/api/me", undefined, as(who, BROLL)))).toMatchObject({ broll: true });
    expect(await read(await call("GET", "/api/me", undefined, as(who, NONE)))).toMatchObject({ broll: false });
  });

  it("is in the price shown, the hold and the steps, and the recording's length paid for is not stretched by it", async () => {
    const who = await person();
    const key = await upload(who);
    expect(await read(await call("POST", "/api/jobs/estimate", request(key, WITH), as(who, BROLL)))).toMatchObject({ credits: 132, etaSeconds: 810 });
    outside.started.length = 0;
    const job = await withBroll(who);
    expect(await balance(who)).toMatchObject({ held: 132 });
    const [sent] = outside.started as unknown as Sent[];
    expect(sent!.body.autoEdit).toEqual({ strength: "normal", format: "16:9", broll: true });
    // 120 credits' worth of recording, with the tenth to spare.
    expect(sent!.body.maxSeconds).toBe(660);
    expect(await (await env.FILES.get(`u/${who.id}/j/${job}/gallery.json`))!.json()).toEqual([]);
    const view = await read(await call("GET", `/api/jobs/${job}`, undefined, as(who)));
    expect(view.steps.map((step: { name: string }) => step.name)).toEqual(["fetch", "transcript", "clean", "broll", "render", "finish"]);

    const poor = await person(25);
    const dear = await call("POST", "/api/jobs", request(await upload(poor), WITH), as(poor, BROLL));
    expect(dear.status).toBe(402);
    expect((await env.FILES.list({ prefix: `u/${poor.id}/j/` })).objects).toHaveLength(0);
  });

  it("is paid for only when the video has it", async () => {
    for (const [clip, price] of [[{ broll: 2 }, 132], [{ broll: 0 }, 120], [{}, 120], [{ broll: 1, recordingSeconds: 5 }, 22], [{ broll: 0, recordingSeconds: 5 }, 10]] as const) {
      const who = await person();
      const job = await withBroll(who);
      expect((await delivered(job, clip)).status).toBe(200);
      expect((await event(job, { type: "done" })).status).toBe(200);
      expect(await charged(who), JSON.stringify(clip)).toBe(price);
      expect(await balance(who)).toMatchObject({ held: 0 });
      // The page is told when b-roll was asked for and none is in the video.
      const view = await read(await call("GET", `/api/jobs/${job}`, undefined, as(who)));
      expect(view.noBroll, JSON.stringify(clip)).toBe("broll" in clip && clip.broll > 0 ? undefined : true);
    }
    const plain = await person();
    const unasked = await started(plain);
    expect((await delivered(unasked, {})).status).toBe(200);
    expect((await read(await call("GET", `/api/jobs/${unasked}`, undefined, as(plain)))).noBroll).toBeUndefined();
    const who = await person();
    const job = await withBroll(who);
    // (No clip yet: nothing to say.)
    expect((await read(await call("GET", `/api/jobs/${job}`, undefined, as(who)))).noBroll).toBeUndefined();
    for (const broll of [9, -1, 1.5, "2"]) expect((await delivered(job, { broll })).status, String(broll)).toBe(400);
    await event(job, { type: "failed", step: "render", error: { code: "internal" } });
    expect(await charged(who)).toBe(0);
    // Switched off while it waited in line: not asked of the engine, and so never in the video.
    outside.started.length = 0;
    const late = await person();
    expect((await call("POST", "/api/jobs", request(await upload(late), WITH), as(late, { ...BROLL, MAX_RUNNING_PER_USER: "0" }))).status).toBe(200);
    await admit({ ...env, ...ON, ...NONE });
    const [sent] = outside.started as unknown as Sent[];
    expect(sent!.body.autoEdit).toEqual({ strength: "normal", format: "16:9" });
    expect(sent!.body.maxSeconds).toBe(660);
  });

  it("says nothing of b-roll on an export of such a video", async () => {
    const who = await person();
    const job = await withBroll(who);
    await finished(who, job);
    expect((await read(await call("GET", `/api/jobs/${job}`, undefined, as(who)))).noBroll).toBe(true);
    const edit = await read(await open(who, job));
    const response = await call("POST", `/api/edits/${edit.id}/render`, { rev: edit.rev }, as(who, { EDIT_RENDERS: "true" }));
    expect(response.status).toBe(200);
    const made = (await read(response)).jobId as string;
    expect((await delivered(made, {})).status).toBe(200);
    expect((await event(made, { type: "done" })).status).toBe(200);
    const view = await read(await call("GET", `/api/jobs/${made}`, undefined, as(who)));
    expect(view).toMatchObject({ kind: "edit_full", exported: true, status: "done" });
    expect(view.clips).toHaveLength(1);
    expect(view.noBroll).toBeUndefined();
  });

  it("opens in the editor with every insert of the video, taking no room of the person's b-roll", async () => {
    const who = await person();
    // A library with no room left stops neither the job nor the saving of its inserts.
    await env.DB.prepare("INSERT INTO broll_clips (user_id, asset, status, source, bytes, created_at) VALUES (?1, 'broll_up_0000000000000000', 'ready', 'upload', ?2, unixepoch())")
      .bind(who.id, 2 * 1024 ** 3)
      .run();
    const job = await withBroll(who);
    const prefix = `u/${who.id}/j/${job}/`;
    const bytes = mp4({ width: 1920, height: 1080, seconds: 5 });
    await env.FILES.put(`${prefix}broll/slot-1.mp4`, bytes);
    const clip = { asset: "broll_pexels_7", source: "pexels", id: 7, page: "https://www.pexels.com/video/a-lion-7/", author: "Bo", words: "lion", slot: 1, hash: await sha256(bytes) };
    const lost = { ...clip, asset: "broll_pexels_8", id: 8, slot: 2, hash: "0".repeat(64) };
    await env.FILES.put(`${prefix}patch.json`, JSON.stringify({ patch: {}, summary: "", clips: [clip, lost] }));
    const footage = { kind: "video", width: 99, height: 99, duration: 99, fps: 99 };
    const insert = (asset: string, from: number) => ({ asset, from: { src: from, seg: "s2" }, to: { src: from + 2, seg: "s2" }, in: 0, fit: "cover", volume: 0 });
    const doc = { ...DOC, assets: { ...DOC.assets, broll_pexels_7: footage, broll_pexels_8: footage }, overlays: { broll1: insert("broll_pexels_7", 30), broll2: insert("broll_pexels_8", 40) } };
    await env.FILES.put(`${prefix}doc.json`, JSON.stringify(doc));
    await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", ...MEASURED } }));
    await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify({ video: { key: "a-video-1", language: "en" } }));
    expect((await delivered(job, { broll: 2 })).status).toBe(200);
    expect((await event(job, { type: "done" })).status).toBe(200);

    const edit = await read(await call("POST", "/api/edits", { jobId: job, clip: 1 }, as(who, BROLL)));
    // The second was not saved (its bytes are not what was said): it stays, without a file, to be changed or removed.
    expect(Object.keys(edit.doc.overlays)).toEqual(["broll1", "broll2"]);
    // The video as it was looked at here, not as the step said it is.
    expect(edit.doc.assets.broll_pexels_7).toEqual({ kind: "video", width: 1920, height: 1080, duration: 5, fps: 30 });
    expect(edit.doc.assets.broll_pexels_8).toEqual(footage);
    expect(Object.keys(edit.files)).toEqual(["broll_pexels_7"]);
    const library = async () => (await read(await call("GET", "/api/broll/clips", undefined, as(who, BROLL)))).clips.map((one: { asset: string }) => one.asset);
    expect(await library()).toEqual(["broll_up_0000000000000000"]);
    expect(await count("SELECT COUNT(*) AS n FROM broll_clips WHERE user_id = ?1 AND unlisted = 1", who.id)).toBe(1);
    // Added by the person, it is theirs like any other, and needs room.
    const add = () => call("POST", "/api/broll/clips", { hash: clip.hash }, as(who, BROLL));
    expect(await read(await add())).toMatchObject({ code: "broll_full" });
    await env.DB.prepare("DELETE FROM broll_clips WHERE user_id = ?1 AND asset = 'broll_up_0000000000000000'").bind(who.id).run();
    expect((await add()).status).toBe(200);
    expect(await library()).toEqual(["broll_pexels_7"]);
    // Who made each is said with the edit.
    expect(edit.credits).toEqual({ broll_pexels_7: { source: "pexels", page: "https://www.pexels.com/video/a-lion-7/", author: "Bo" } });
    // The one without a file stops an export, until the words it is over are cut: then it is not in the video.
    const exported = (rev: number) => call("POST", `/api/edits/${edit.id}/render`, { rev }, as(who, { ...BROLL, EDIT_RENDERS: "true" }));
    const refused = await exported(0);
    expect(refused.status).toBe(422);
    expect(await read(refused)).toMatchObject({ code: "unsupported", message: "Some b-roll footage in this edit is missing." });
    const cut = { video: { order: ["s1", "s2", "s3"], segments: { s2: { out: 39 }, s3: { asset: "main", in: 44, out: 60 } } } };
    const shorter = await read(await call("PATCH", `/api/edits/${edit.id}`, { rev: 0, patch: cut }, as(who, BROLL)));
    expect(Object.keys(shorter.doc.overlays)).toEqual(["broll1", "broll2"]);
    expect((await exported(1)).status).toBe(200);
    // It can be taken off like any other insert.
    expect((await call("PATCH", `/api/edits/${edit.id}`, { rev: 1, patch: { overlays: { broll1: null } } }, as(who, BROLL))).status).toBe(200);
    for (const name of ["gallery.json", "patch.json", "broll/slot-1.mp4"]) expect(await env.FILES.head(`${prefix}${name}`), name).toBeNull();
  });
});

describe("a recording cut where its picture stops (security review)", () => {
  // The engine now ends a whole recording's video where its picture does, dropping whatever is said after that. The
  // person must not pay for the part that was dropped. `recordingSeconds` (how much of the recording was worked on) is a
  // suggested name: today nothing tells the API that the recording was cut.
  it("is charged for the length that was kept, not for all of the recording", async () => {
    const who = await person();
    const before = (await balance(who)).balance as number;
    const job = await started(who);
    await event(job, { type: "step_started", step: "clean" });
    await event(job, { type: "step_done", step: "clean", usage: ai(0.03) });
    expect((await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 5, recordingSeconds: 5 }, usage: ai(0.02) })).status).toBe(200);
    expect((await event(job, { type: "done" })).status).toBe(200);
    // 600 seconds were held (120 credits); 5 seconds of recording cost the least there is (10).
    const after = await balance(who);
    expect(after.held).toBe(0);
    expect(before - (after.balance as number)).toBeLessThanOrEqual(10);
  });
});

describe("what is paid for a recording cut short", () => {
  it("is never more than was held, and is taken once", async () => {
    const who = await person();
    const before = (await balance(who)).balance as number;
    const job = await started(who);
    const ready = { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 5, recordingSeconds: 3600 }, usage: ai(0.02) };
    expect((await event(job, ready)).status).toBe(200);
    expect((await event(job, ready)).status).toBe(200);
    expect((await event(job, { type: "done" })).status).toBe(200);
    const after = await balance(who);
    expect(after.held).toBe(0);
    expect(before - (after.balance as number)).toBe(120);
  });
});

describe("a recording cut short, as the person sees and pays for it", () => {
  const speech = (costUsd: number) => [{ kind: "speech", provider: "deepgram", units: 10, costUsd }];
  /** A job of a 600 s recording (120 held) whose speech-to-text cost `usd`, rendered and done. */
  async function run(usd: number, recordingSeconds?: number) {
    const who = await person();
    const before = (await balance(who)).balance as number;
    const job = await started(who);
    await event(job, { type: "step_done", step: "transcript", usage: speech(usd) });
    await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 5, ...(recordingSeconds !== undefined && { recordingSeconds }) }, usage: ai(0.02) });
    expect((await event(job, { type: "done" })).status).toBe(200);
    const after = await balance(who);
    expect(after.held).toBe(0);
    return { charged: before - (after.balance as number), shown: await read(await call("GET", `/api/jobs/${job}`, undefined, as(who))) };
  }

  it("is told how much of the recording was edited, and only when it was cut", async () => {
    expect((await run(0.01, 5)).shown.cutShort).toEqual({ kept: 5, of: 600 });
    expect((await run(0.01)).shown).not.toHaveProperty("cutShort");
    expect((await run(0.01, 600)).shown).not.toHaveProperty("cutShort");
  });

  it("pays at least what the speech-to-text of all of it cost, times the margin, and never more than was held", async () => {
    // 0.01 USD is 3 credits: under the least price. 0.2 USD is 60. 1 USD is 300, and 120 were held.
    expect((await run(0.01, 1.1)).charged).toBe(10);
    expect((await run(0.2, 1.1)).charged).toBe(60);
    expect((await run(1, 1.1)).charged).toBe(120);
    // A recording that was not cut pays its price, whatever the speech cost.
    expect((await run(0.01)).charged).toBe(120);
  });
});

describe("an edit of several files", () => {
  const several = (keys: unknown, more: object = {}) => ({ kind: "edit_full", source: { type: "upload", keys }, ...more });
  const post = (who: Account, body: object, path = "") => call("POST", `/api/jobs${path}`, body, as(who));

  it("is priced and limited by their length together, and only a person's own finished files are joined", async () => {
    const who = await person();
    const [one, two] = [await upload(who, 300), await upload(who, 250)];
    const estimate = await read(await post(who, several([one, two]), "/estimate"));
    // (How long it takes is what past jobs took, which is not pinned here.)
    expect(estimate).toMatchObject({ credits: 110, seconds: 550 });
    // One file in the list is that file.
    expect(await read(await post(who, several([one]), "/estimate"))).toEqual({ credits: 60, etaSeconds: expect.any(Number) });

    const long = await post(who, several([await upload(who, 600), await upload(who, 302)]));
    expect(long.status).toBe(400);
    expect(await read(long)).toMatchObject({ code: "too_long", message: expect.stringContaining("Together") });
    const theirs = await upload(await person(), 10);
    expect((await post(who, several([one, theirs]))).status).toBe(404);
    expect((await post(who, several([one, `u/${who.id}/uploads/none/video.mp4`]))).status).toBe(404);
    const eleven = await Promise.all(Array.from({ length: 11 }, () => upload(who, 5)));
    for (const keys of [[], [one, one], [one, 5], "x", eleven]) expect((await post(who, several(keys))).status, JSON.stringify(keys)).toBe(400);
    expect((await post(who, several(eleven.slice(1)), "/estimate")).status).toBe(200);
    // Clips are made from one file.
    expect((await post(who, { source: { type: "upload", keys: [one, two] } })).status).toBe(400);
    expect(await balance(who)).toMatchObject({ held: 0 });
    expect(outside.started).toHaveLength(0);
  });

  it("is sent to the engine in the person's order, to be kept as an upload of its own that the exports read", async () => {
    const who = await person();
    const [one, two] = [await upload(who, 300), await upload(who, 250)];
    const made = await post(who, several([two, one], { autoEdit: { format: "16:9" } }));
    expect(made.status).toBe(200);
    const job = (await read(made)).jobId as string;
    expect(await balance(who)).toMatchObject({ held: 110 });
    const joined = `u/${who.id}/uploads/${job}/joined.mp4`;
    const [sent] = outside.started as unknown as { body: Record<string, any> }[];
    expect(sent!.body.source).toEqual({ type: "upload", key: joined, name: "talk.mp4", takes: [two, one] });
    expect(sent!.body.maxSeconds).toBeGreaterThan(550);
    const row = () => env.DB.prepare("SELECT user_id, status, size, name FROM uploads WHERE key = ?1").bind(joined).first();
    expect(await row()).toMatchObject({ user_id: who.id, status: "complete", name: "talk.mp4", size: 10 });

    // While the job runs none of the files can be taken away, by hand or by the weekly cleanup.
    const remove = (key: string) => call("DELETE", `/api/uploads/${key.split("/")[3]}`, undefined, as(who));
    for (const key of [one, two, joined]) expect((await remove(key)).status, key).toBe(409);
    await env.DB.prepare("UPDATE uploads SET created_at = 0 WHERE user_id = ?1").bind(who.id).run();
    await maintain(env);
    expect(await count("SELECT COUNT(*) AS n FROM uploads WHERE user_id = ?1", who.id)).toBe(3);
    await env.DB.prepare("UPDATE uploads SET created_at = unixepoch() WHERE user_id = ?1").bind(who.id).run();

    await finished(who, job, { ...DOC, takes: [0, 300] });
    const edit = await read(await open(who, job));
    expect(edit.doc.takes).toEqual([0, 300]);
    // Where the files start was measured: no change may touch it.
    expect((await call("PATCH", `/api/edits/${edit.id}`, { rev: edit.rev, patch: { takes: [0, 5] } }, as(who))).status).toBe(400);
    // The files that were joined can go once the job is over; the export reads the joined one.
    expect((await remove(one)).status).toBe(200);
    outside.started.length = 0;
    const render = await call("POST", `/api/edits/${edit.id}/render`, { rev: edit.rev }, as(who));
    expect(render.status).toBe(200);
    const [again] = outside.started as unknown as { body: Record<string, any> }[];
    expect(again!.body.source).toEqual({ type: "upload", key: joined });

    const data = await read(await call("POST", "/api/me/export", undefined, as(who)));
    expect(data.jobs.find((found: { id: string }) => found.id === job).source).toMatchObject({ files: [two, one].map((key) => key.slice(`u/${who.id}/`.length)) });
  });

  it("keeps a file with no sound only as one of several, and needs sound in one of them", async () => {
    const who = await person();
    const done = async (take: boolean) => {
      const made = await read(await call("POST", "/api/uploads", { name: "b-roll.mp4", size: 4096, type: "video/mp4", take }, { cookie: who.cookie }));
      const bytes = new Uint8Array(4096);
      bytes.set([0, 0, 0, 24, 102, 116, 121, 112]);
      const row = await env.DB.prepare("SELECT r2_upload_id FROM uploads WHERE key = ?1").bind(made.key).first<{ r2_upload_id: string }>();
      const etag = (await env.FILES.resumeMultipartUpload(made.key, row!.r2_upload_id).uploadPart(1, bytes)).etag;
      return { key: made.key as string, response: await call("POST", `/api/uploads/${made.uploadId}/complete`, { parts: [{ n: 1, etag }] }, as(who)) };
    };
    outside.probeAnswer = { durationSeconds: 20, sound: false };
    const mute = await done(true);
    expect(mute.response.status).toBe(200);
    expect(outside.probed.at(-1)!.body).toMatchObject({ source: { type: "upload", key: mute.key }, silentOk: true });
    outside.probeAnswer = { durationSeconds: 30 };
    await done(false);
    expect(outside.probed.at(-1)!.body).not.toHaveProperty("silentOk");

    const talk = await upload(who, 300);
    expect((await post(who, several([talk, mute.key]), "/estimate")).status).toBe(200);
    const alone = await post(who, request(mute.key));
    expect(await read(alone)).toMatchObject({ code: "no_speech" });
    expect(await read(await post(who, { source: { type: "upload", key: mute.key } }))).toMatchObject({ code: "no_speech" });
    outside.probeAnswer = { durationSeconds: 20, sound: false };
    const other = await done(true);
    expect(await read(await post(who, several([mute.key, other.key])))).toMatchObject({ code: "no_speech" });
  });
});

describe("what a joined recording takes up, and for how long", () => {
  const several = (keys: string[]) => ({ kind: "edit_full", source: { type: "upload", keys } });
  /** A job that joins two files of `who`'s, its engine about to write the joined one. */
  async function joining(who: Account) {
    const takes = [await upload(who, 300), await upload(who, 250)];
    const made = await call("POST", "/api/jobs", several(takes), as(who));
    expect(made.status).toBe(200);
    const job = (await read(made)).jobId as string;
    return { job, takes, joined: `u/${who.id}/uploads/${job}/joined.mp4` };
  }
  const kept = (...keys: string[]) => Promise.all(keys.map((key) => count("SELECT COUNT(*) AS n FROM uploads WHERE key = ?1", key)));
  const age = (job: string) => env.DB.prepare("UPDATE jobs SET finished_at = unixepoch() - 86500 WHERE id = ?1").bind(job).run();

  it("has no row, and no file for long, once its job is cancelled or fails", async () => {
    for (const end of ["cancelled", "failed"]) {
      const who = await person();
      const { job, takes, joined } = await joining(who);
      expect(await kept(joined)).toEqual([1]);
      // `fetch` wrote it before the job went wrong.
      await env.FILES.put(joined, "joined");
      if (end === "cancelled") expect((await call("DELETE", `/api/jobs/${job}`, undefined, as(who))).status).toBe(200);
      else expect((await event(job, { type: "failed", step: "clean", error: { code: "internal" } })).status).toBe(200);
      expect(await kept(joined, ...takes), end).toEqual([0, 1, 1]);
      await maintain(env);
      expect(await env.FILES.head(joined), end).toBeNull();
      // An engine that had not yet heard may still write it: it is looked for for a day.
      await env.FILES.put(joined, "joined");
      await maintain(env);
      expect(await env.FILES.head(joined), end).toBeNull();
    }
  });

  it("is not made at all for a job that is refused", async () => {
    const who = await person(0);
    const takes = [await upload(who, 300), await upload(who, 250)];
    expect((await call("POST", "/api/jobs", several(takes), as(who))).status).toBe(402);
    expect(await count("SELECT COUNT(*) AS n FROM uploads WHERE user_id = ?1", who.id)).toBe(2);
  });

  it("is kept when its video was delivered before the job went wrong", async () => {
    const who = await person();
    const { job, joined } = await joining(who);
    expect((await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "talk", seconds: 57 } })).status).toBe(200);
    expect((await event(job, { type: "failed", step: "finish", error: { code: "internal" } })).status).toBe(200);
    expect(await kept(joined)).toEqual([1]);
  });

  it("frees the files that were joined a day after the video is made, and edits and exports go on without them", async () => {
    const who = await person();
    const { job, takes, joined } = await joining(who);
    for (const key of [...takes, joined]) await env.FILES.put(key, "video");
    await finished(who, job, { ...DOC, takes: [0, 300] });
    // Not yet.
    await maintain(env);
    expect(await kept(...takes, joined)).toEqual([1, 1, 1]);
    await age(job);
    await maintain(env);
    expect(await kept(...takes, joined)).toEqual([0, 0, 1]);
    expect(await env.FILES.head(takes[0]!)).toBeNull();
    expect(await env.FILES.head(joined)).not.toBeNull();

    const edit = await read(await open(who, job));
    outside.started.length = 0;
    expect((await call("POST", `/api/edits/${edit.id}/render`, { rev: edit.rev }, as(who))).status).toBe(200);
    const [again] = outside.started as unknown as { body: Record<string, any> }[];
    expect(again!.body.source).toEqual({ type: "upload", key: joined });
    expect(again!.body).not.toHaveProperty("takesLoad");
  });

  it("keeps a file that a job still has to read, or that is the video of another job", async () => {
    const who = await person();
    const { job, takes, joined } = await joining(who);
    const [one, two] = takes as [string, string];
    // The first was also edited by itself, and the second is to be joined again.
    const alone = (await read(await call("POST", "/api/jobs", request(one), as(who)))).jobId as string;
    await finished(who, job);
    await finished(who, alone);
    const again = await call("POST", "/api/jobs", several([two, await upload(who, 10)]), as(who));
    expect(again.status).toBe(200);
    await age(job);
    await maintain(env);
    expect(await kept(one, two, joined)).toEqual([1, 1, 1]);
    expect((await call("DELETE", `/api/jobs/${(await read(again)).jobId}`, undefined, as(who))).status).toBe(200);
    await maintain(env);
    expect(await kept(one, two, joined)).toEqual([1, 0, 1]);
  });

  it("tells the engine how much work the joining is, by the size and colours of each picture", async () => {
    const who = await person();
    const measured = async (probed: object) => {
      const key = await upload(who);
      await env.DB.prepare("UPDATE uploads SET duration_seconds = NULL WHERE key = ?1").bind(key).run();
      outside.probeAnswer = probed;
      return { key, ready: await call("POST", "/api/jobs/estimate", request(key), as(who)) };
    };
    const small = await measured({ durationSeconds: 60, width: 1280, height: 720 });
    const large = await measured({ durationSeconds: 60, width: 2160, height: 3840, hdr: true });
    expect([small.ready.status, large.ready.status]).toEqual([200, 200]);
    expect((await call("POST", "/api/jobs", several([small.key, large.key]), as(who))).status).toBe(200);
    const [sent] = outside.started as unknown as { body: Record<string, any> }[];
    // 60 seconds, and 60 more at four times the pixels and twice for HDR.
    expect(sent!.body.takesLoad).toBe(540);
    expect(sent!.body.source).not.toHaveProperty("takesLoad");
  });

  it("counts takes by themselves, 60 a day, and single files still 20", async () => {
    const who = await person();
    const start = (take: boolean) => call("POST", "/api/uploads", { name: "a.mp4", size: 4096, type: "video/mp4", take, silentOk: true }, as(who));
    const used = async (name: string, times: number) => {
      const key = await sha256Hex(`${name}:${who.id}`);
      await env.DB.batch(Array.from({ length: times }, () => env.DB.prepare("INSERT INTO rate_events (key, at) VALUES (?1, unixepoch())").bind(key)));
    };
    await used("uploads", 20);
    expect((await start(false)).status).toBe(429);
    await used("takes", 59);
    expect((await start(true)).status).toBe(200);
    expect((await start(true)).status).toBe(429);
    // What is kept is still limited by its size, takes or not.
    const other = await person();
    await env.DB.prepare(
      "INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at) VALUES (?1, ?2, ?3, '', 'big.mp4', ?4, 'video/mp4', ?4, 'complete', unixepoch())",
    )
      .bind(`big-${other.id}`, other.id, `u/${other.id}/uploads/big/video.mp4`, 20 * 1024 ** 3)
      .run();
    expect((await call("POST", "/api/uploads", { name: "a.mp4", size: 4096, type: "video/mp4", take: true }, as(other))).status).toBe(429);
  });
});
