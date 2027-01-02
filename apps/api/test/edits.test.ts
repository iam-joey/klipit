// The editor's documents and their renders (docs/phase2-editing.md). The engine is a fake: it "wrote" the clip files
// below into the bucket, and its events are signed here.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { toClipFile } from "../../../packages/editdoc/src/index.ts";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { maintain } from "../src/maintenance";
import { fromClipFile } from "../src/seed";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM jobs WHERE status <> 'done' AND id NOT IN (SELECT job_id FROM edits)"].map((sql) => env.DB.prepare(sql)));
});

const ON: Partial<Env> = { EDIT_RENDERS: "true" };
const MEASURED = { duration: 1800, width: 1920, height: 1080, fps: 30 };
const rect = { x: 0, y: 0, width: 1080, height: 1920 };

/** A clip file as the engine writes one. */
const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 120 }, { start: 130, end: 140 }],
  cuts: [{ reason: "filler", earliest: 120, latest: 130, hide: "zoom" }],
  words: [
    { text: "Most", start: 100.1, end: 100.4, confidence: 0.9 },
    { text: "poeple", start: 100.5, end: 100.9, confidence: 0.5, fix: { change: "text", text: "people" } },
    { text: "um", start: 121, end: 121.3, confidence: 0.9, fix: { change: "removed" } },
  ],
  hook: { lines: ["editing by words"], highlight: [2] },
  parts: [
    { start: 100, layout: "speaker_focus", crop: { picture: { x: 200, y: 0, width: 608, height: 1080 } }, speaker: "left", picked: true },
    { start: 130, layout: "auto" },
  ],
  patches: [],
  layout_settings: { speaker_focus: { placement: { picture: rect }, safe_zones: { captions: { x: 60, y: 1433, width: 960, height: 301 } } } },
  captions: { style: "bold", keywords: ["editing"], swears: "show" },
  zooms: [{ at: 105, zoom: 1.2 }, { at: 110, zoom: 1 }],
  effects: [{ kind: "shake", start: 102, end: 103 }],
  sounds: { on: true, volume: 1, auto: false, cues: [{ at: 101, name: "pop", source: "auto" }] },
  recipe: { name: "bold", captions: { anim: "popin" }, ending: { fade_out: 0.5 } },
  steps: [],
};

interface Made extends Account {
  job: string;
}

const as = (who: Account, more: Partial<Env> = {}): Options => ({ cookie: who.cookie, env: { ...ON, ...more } });

let seq = 0;
async function event(job: string, body: object): Promise<Response> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  return call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}

/** A person with a finished video of one clip, its files in the bucket. */
async function made(source: object = { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, who?: Account): Promise<Made> {
  who ??= await account();
  await grant(who.id, 1000);
  const response = await call("POST", "/api/jobs", { source, options: { maxClips: 3 } }, as(who));
  expect(response.status).toBe(200);
  const job = (await read(response)).jobId as string;
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", ...MEASURED }, audio: "audio.m4a" }));
  await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify(CLIP));
  await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 30 } });
  await event(job, { type: "done" });
  return { ...who, job };
}

const create = (who: Made, body: object = { jobId: who.job, clip: 1 }) => call("POST", "/api/edits", body, as(who));
const opened = async (who: Made) => {
  const response = await create(who);
  expect(response.status).toBe(200);
  return read(response);
};
const patch = (who: Account, id: string, rev: number, change: object, more: object = {}) =>
  call("PATCH", `/api/edits/${id}`, { rev, patch: change, ...more }, as(who));
const step = (who: Account, id: string, way: "undo" | "redo", rev: number) => call("POST", `/api/edits/${id}/${way}`, { rev }, as(who));
const render = (who: Account, id: string, rev: number, more: Partial<Env> = {}) => call("POST", `/api/edits/${id}/render`, { rev }, as(who, more));
const balance = async (who: Account) => read(await call("GET", "/api/credits", undefined, as(who)));
const count = async (sql: string, ...values: unknown[]) => (await env.DB.prepare(sql).bind(...values).first<{ n: number }>())!.n;
const title = (words: string) => ({ title: { lines: [words], highlight: [] } });

describe("seeding", () => {
  it("makes a document that lowers back to the same cut, words, framing and effects", () => {
    const doc = fromClipFile(CLIP, "edit-1", MEASURED)!;
    const { clip, unsupported } = toClipFile(doc, { ...CLIP.video });
    expect(unsupported).toEqual([]);
    expect(clip.kept).toEqual(CLIP.kept);
    expect(clip.words.map((word) => [word.text, word.start, word.fix?.change])).toEqual([["Most", 100.1, undefined], ["poeple", 100.5, "text"], ["um", 121, "removed"]]);
    expect(clip.parts.map((part) => [part.start, part.layout, part.speaker])).toEqual([[100, "speaker_focus", "left"], [130, "auto", undefined]]);
    expect(clip.zooms).toEqual([{ at: 105, zoom: 1.2 }, { at: 110, zoom: 1 }]);
    expect(clip.effects).toEqual([{ kind: "shake", start: 102, end: 103 }]);
    expect(clip.sounds.cues).toEqual([{ at: 101, name: "pop" }]);
    expect(clip.hook).toEqual(CLIP.hook);
    expect(clip.recipe).toMatchObject({ captions: { anim: "popin" }, ending: { fade_out: 0.5 } });
    // What the making of the clip cut, to be brought back.
    expect(doc.cuts).toEqual({ c1: { in: 120, out: 130, reason: "filler" } });
  });

  it("records no cut where parts play out of order, and keeps a wide clip wide", () => {
    expect(fromClipFile({ ...CLIP, kept: [CLIP.kept[1], CLIP.kept[0]] }, "edit-5", MEASURED)!.cuts).toBeUndefined();
    // A cold open: the later part first, then the whole stretch with its cut.
    const opened = { ...CLIP, kept: [{ start: 150, end: 153 }, ...CLIP.kept], cuts: [{ reason: "pause" }, { reason: "hand" }] };
    expect(fromClipFile(opened, "edit-6", MEASURED)!.cuts).toEqual({ c1: { in: 120, out: 130, reason: "hand" } });
    expect(fromClipFile({ ...CLIP, layout_settings: {}, recipe: { ...CLIP.recipe, size: "16:9" } }, "edit-7", MEASURED)!.canvas.height).toBe(608);
  });

  it("carries where the faces are, cut back to the frame", () => {
    const faces = [{ x: 432, y: 121, width: 216, height: 212 }, { x: 1000, y: 1900, width: 200, height: 200 }, { x: 1200, y: 0, width: 50, height: 50 }, { x: 1, y: 2 }];
    const doc = fromClipFile({ ...CLIP, parts: [{ ...CLIP.parts[0], faces }, CLIP.parts[1]] }, "edit-f", MEASURED)!;
    expect(doc.framing.f1!.faces).toEqual([faces[0], { x: 1000, y: 1900, width: 80, height: 20 }]);
    expect(doc.framing.f2).not.toHaveProperty("faces");
    expect(toClipFile(doc, { ...CLIP.video }).clip.parts[0]!.faces).toEqual(doc.framing.f1!.faces);
  });

  it("keeps what the clip did to its voice", () => {
    const doc = fromClipFile({ ...CLIP, voice: { clean: "light", level: true } }, "edit-v", MEASURED)!;
    expect(doc.audio).toMatchObject({ voice: { clean: "light", level: true }, sfx: {} });
    expect(fromClipFile({ ...CLIP, voice: { clean: "off", level: false } }, "edit-w", MEASURED)!.audio?.voice).toBeUndefined();
  });

  it("keeps a clip whose later moment plays first, and drops what a document cannot hold", () => {
    const moved = { ...CLIP, kept: [CLIP.kept[1], CLIP.kept[0]], effects: [{ kind: "sparkles", start: 101, end: 102 }] };
    const doc = fromClipFile(moved, "edit-2", MEASURED)!;
    expect(doc.video.order.map((id) => doc.video.segments[id]!.in)).toEqual([130, 100]);
    expect(doc.effects).toBeUndefined();
    expect(fromClipFile({ ...CLIP, kept: [] }, "edit-3", MEASURED)).toBeNull();
    expect(fromClipFile({ ...CLIP, kept: [{ start: 4000, end: 4010 }] }, "edit-4", MEASURED)).toBeNull();
  });
});

describe("an edit", () => {
  it("is made once from the finished clip, with what was measured of the video", async () => {
    const who = await made();
    const edit = await opened(who);
    expect(edit).toMatchObject({ jobId: who.job, clip: 1, rev: 0, canUndo: false, canRedo: false });
    expect(edit.doc.id).toBe(edit.id);
    expect(edit.doc.assets.main).toEqual({ kind: "video", width: 1920, height: 1080, duration: 1800, fps: 30 });
    expect((await opened(who)).id).toBe(edit.id);
    // The style the clip was made in comes with opening it, for the preview; a change does not repeat it.
    expect(edit.recipe).toEqual(CLIP.recipe);
    expect((await read(await call("GET", `/api/edits/${edit.id}`, undefined, as(who)))).recipe).toEqual(CLIP.recipe);
    expect((await read(await patch(who, edit.id, 0, title("New")))).recipe).toBeUndefined();
    expect(await count("SELECT COUNT(*) AS n FROM edits WHERE user_id = ?1", who.id)).toBe(1);
    // Nothing of the browser's goes into it.
    const again = await read(await call("POST", "/api/edits", { jobId: who.job, clip: 1, doc: { assets: {} }, duration: 1 }, as(who)));
    expect(again.doc.assets.main.duration).toBe(1800);
  });

  it("is only its owner's, of a clip that is there", async () => {
    const who = await made();
    const other = await made();
    const edit = await opened(who);
    expect((await create(who, { jobId: who.job, clip: 2 })).status).toBe(404);
    expect((await create(who, { jobId: other.job, clip: 1 })).status).toBe(404);
    expect((await create(who, { jobId: "../x", clip: 1 })).status).toBe(400);
    expect((await call("POST", "/api/edits", { jobId: who.job, clip: 1 })).status).toBe(401);
    expect((await call("GET", `/api/edits/${edit.id}`, undefined, as(other))).status).toBe(404);
    expect((await patch(other, edit.id, 0, title("Mine now"))).status).toBe(404);
    expect((await step(other, edit.id, "undo", 0)).status).toBe(404);
    expect((await render(other, edit.id, 0)).status).toBe(404);
    expect((await call("DELETE", `/api/edits/${edit.id}`, undefined, as(other))).status).toBe(404);
    expect((await call("PATCH", `/api/edits/${edit.id}`, { rev: 0, patch: title("x") }, { cookie: who.cookie, headers: { origin: "https://evil.test" } })).status).toBe(403);

    const gone = await made();
    await env.FILES.delete(`u/${gone.id}/j/${gone.job}/clips/1.json`);
    expect((await create(gone)).status).toBe(410);
  });

  it("takes a change on the newest rev only", async () => {
    const who = await made();
    const { id } = await opened(who);
    const changed = await patch(who, id, 0, title("A better title"), { label: "New title", by: "ai" });
    expect(changed.status).toBe(200);
    expect(changed.headers.get("etag")).toBe('"1"');
    expect(await read(changed)).toMatchObject({ rev: 1, canUndo: true, doc: { rev: 1, title: { lines: ["A better title"] } } });
    const late = await patch(who, id, 0, title("Too late"));
    expect(late.status).toBe(409);
    expect(await read(late)).toMatchObject({ code: "stale_edit", rev: 1 });
    const byHeader = await call("PATCH", `/api/edits/${id}`, { patch: title("By header") }, { ...as(who), headers: { "if-match": '"1"' } });
    expect(byHeader.status).toBe(200);
    expect((await patch(who, id, -1, title("x"))).status).toBe(400);
    const steps = await env.DB.prepare("SELECT by, label FROM edit_steps WHERE edit_id = ?1 ORDER BY seq").bind(id).all();
    expect(steps.results).toEqual([{ by: "person", label: "New title" }, { by: "person", label: "" }]);
  });

  it("writes one of two changes made at once, with its own step only", async () => {
    const who = await made();
    const { id } = await opened(who);
    const both = await Promise.all([patch(who, id, 0, title("One")), patch(who, id, 0, title("Two"))]);
    expect(both.map((response) => response.status).sort()).toEqual([200, 409]);
    expect(await count("SELECT COUNT(*) AS n FROM edit_steps WHERE edit_id = ?1", id)).toBe(1);
  });

  it("refuses what the validator refuses, what was measured, and what is too big", async () => {
    const who = await made();
    const { id } = await opened(who);
    for (const change of [
      { assets: { main: { duration: 90000 } } },
      { canvas: { fps: 120 } },
      { canvas: null },
      { id: "other" },
      { rev: 9 },
      { video: { segments: { s1: { out: 5000 } } } },
      { title: { lines: ["x"], highlight: [], font: "/etc/passwd" } },
      { captions: { style: "../../x" } },
      { framing: { f1: { crop: { picture: { x: 0, y: 0, width: 9000, height: 1080 } } } } },
    ]) {
      const response = await patch(who, id, 0, change);
      expect(response.status, JSON.stringify(change)).toBe(400);
      expect((await read(response)).errors.length).toBeGreaterThan(0);
    }
    expect((await patch(who, id, 0, { title: { short: "x".repeat(300_000) } })).status).toBe(413);
    expect(await read(await call("GET", `/api/edits/${id}`, undefined, as(who)))).toMatchObject({ rev: 0, canUndo: false });
  });

  it("is undone and redone as new revs, and something new forgets what was undone", async () => {
    const who = await made();
    const { id } = await opened(who);
    expect((await step(who, id, "undo", 0)).status).toBe(409);
    await patch(who, id, 0, title("First"));
    await patch(who, id, 1, title("Second"));
    let edit = await read(await step(who, id, "undo", 2));
    expect(edit).toMatchObject({ rev: 3, canRedo: true, doc: { title: { lines: ["First"] } } });
    edit = await read(await step(who, id, "undo", 3));
    expect(edit).toMatchObject({ rev: 4, canUndo: false, doc: { title: { lines: ["editing by words"], highlight: [2] } } });
    edit = await read(await step(who, id, "redo", 4));
    expect(edit).toMatchObject({ rev: 5, canUndo: true, canRedo: true, doc: { title: { lines: ["First"] } } });
    expect((await step(who, id, "undo", 4)).status).toBe(409);
    // With the rev in `If-Match` alone.
    const header = await call("POST", `/api/edits/${id}/undo`, undefined, { ...as(who), headers: { "if-match": "5" } });
    expect(await read(header)).toMatchObject({ rev: 6 });
    edit = await read(await patch(who, id, 6, title("Third")));
    expect(edit).toMatchObject({ rev: 7, canRedo: false });
    expect((await step(who, id, "redo", 7)).status).toBe(409);
  });

  it("keeps a capped history, and can be started over", async () => {
    const who = await made();
    const { id } = await opened(who);
    for (let rev = 0; rev < 205; rev++) expect((await patch(who, id, rev, title(`Title ${rev}`))).status).toBe(200);
    expect(await count("SELECT COUNT(*) AS n FROM edit_steps WHERE edit_id = ?1", id)).toBe(200);
    expect(await count("SELECT MIN(seq) AS n FROM edit_steps WHERE edit_id = ?1", id)).toBe(6);
    // Starting over is a change like any other: it names the rev it was made on.
    expect((await call("DELETE", `/api/edits/${id}`, undefined, as(who))).status).toBe(400);
    const stale = await call("DELETE", `/api/edits/${id}`, { rev: 204 }, as(who));
    expect(stale.status).toBe(409);
    expect(await read(stale)).toMatchObject({ code: "stale_edit", rev: 205 });
    expect(await count("SELECT COUNT(*) AS n FROM edit_steps WHERE edit_id = ?1", id)).toBe(200);
    expect((await call("DELETE", `/api/edits/${id}`, { rev: 205 }, as(who))).status).toBe(200);
    expect(await count("SELECT COUNT(*) AS n FROM edit_steps WHERE edit_id = ?1", id)).toBe(0);
    expect((await opened(who)).rev).toBe(0);
  });

  it("shares one budget of room with the account's other edits, also between requests at once", async () => {
    const who = await made();
    const { id } = await opened(who);
    // Rows that fill the account's 50 MB to within `left` bytes.
    const fill = async (left: number) => {
      await env.DB.prepare("DELETE FROM edits WHERE user_id = ?1 AND id <> ?2").bind(who.id, id).run();
      const used = await count(
        "SELECT (SELECT SUM(length(CAST(doc_json AS BLOB))) FROM edits WHERE user_id = ?1) + (SELECT COALESCE(SUM(length(CAST(patch_json AS BLOB)) + length(CAST(inverse_json AS BLOB))), 0) FROM edit_steps WHERE user_id = ?1) AS n",
        who.id,
      );
      let room = 50_000_000 - used - left;
      for (let n = 2; room > 0; n++) {
        const size = Math.min(room, 1_000_000);
        room -= size;
        await env.DB.prepare(
          "INSERT INTO edits (id, user_id, job_id, clip, rev, doc_json, mark, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 0, substr(hex(zeroblob(500000)), 1, ?5), '', 0, 0)",
        )
          .bind(`fill-${who.id}-${n}`, who.id, who.job, n, size)
          .run();
      }
    };
    expect((await patch(who, id, 0, title("Before"))).status).toBe(200);
    await fill(100);
    const refused = await patch(who, id, 1, title("x".repeat(100)));
    expect(refused.status).toBe(413);
    expect((await read(refused)).code).toBe("edits_full");
    expect(await count("SELECT COUNT(*) AS n FROM edit_steps WHERE edit_id = ?1", id)).toBe(1);
    // What adds nothing still works, and so does making room.
    expect((await step(who, id, "undo", 1)).status).toBe(200);

    // No new edit either, and two at once cannot both take the last of the room.
    const second = await made({ type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, who);
    await fill(10);
    expect((await read(await create(second))).code).toBe("edits_full");
    const third = await made({ type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, who);
    const size = await count("SELECT length(CAST(doc_json AS BLOB)) AS n FROM edits WHERE id = ?1", id);
    await fill(Math.floor(size * 1.5));
    const both = await Promise.all([create(second), create(third)]);
    expect(both.map((response) => response.status).sort()).toEqual([200, 413]);
    await env.DB.prepare("DELETE FROM edits WHERE user_id = ?1 AND id LIKE 'fill-%'").bind(who.id).run();
  });

  it("goes with the job's files", async () => {
    const who = await made();
    const { id } = await opened(who);
    await patch(who, id, 0, title("x"));
    await env.DB.prepare("UPDATE jobs SET finished_at = 1000 WHERE id = ?1").bind(who.job).run();
    await maintain(env);
    expect(await count("SELECT COUNT(*) AS n FROM edits WHERE id = ?1", id)).toBe(0);
    expect(await count("SELECT COUNT(*) AS n FROM edit_steps WHERE edit_id = ?1", id)).toBe(0);
    expect((await create(who)).status).toBe(404);
  });
});

describe("the preview", () => {
  const media = (who: Account, id: string) => call("GET", `/api/edits/${id}/media`, undefined, as(who));
  const files = (who: Made) => `u/${who.id}/j/${who.job}/preview/1`;

  it("is a short-lived link to the engine's small video, and the words around the clip, for the owner only", async () => {
    const who = await made();
    const { id } = await opened(who);
    const none = await media(who, id);
    expect(await read(none)).toEqual({ videoUrl: null, start: 0, end: 0, words: [] });

    const words = [
      { s: 90, e: 90.4, text: "Before", speaker: "x" },
      { s: 100.1, e: 100.4, text: "Most" },
      { s: "101", e: 101.4, text: "no moment" },
      { s: 102, e: 101, text: "backwards" },
      { s: 103, e: 104, text: "x".repeat(101) },
    ];
    await env.FILES.put(`${files(who)}.json`, JSON.stringify({ version: 1, start: 90, end: 150, width: 854, height: 480, words }));
    await env.FILES.put(`${files(who)}.mp4`, "made-up picture");
    const answer = await media(who, id);
    expect(answer.status).toBe(200);
    expect(answer.headers.get("cache-control")).toBe("no-store");
    const body = await read(answer);
    expect(body).toMatchObject({ start: 90, end: 150, words: [{ s: 90, e: 90.4, text: "Before" }, { s: 100.1, e: 100.4, text: "Most" }] });
    expect(body.words).toHaveLength(2);
    const link = new URL(body.videoUrl);
    expect(decodeURIComponent(link.pathname)).toContain(`/${files(who)}.mp4`);
    expect(link.searchParams.get("X-Amz-Expires")).toBe("3600");
    expect(link.searchParams.get("X-Amz-Signature")).toBeTruthy();

    // The cleaned sound is linked only where the engine made it.
    expect(body.voice).toBeUndefined();
    // An empty one is what a render puts where it made none.
    await env.FILES.put(`${files(who)}.voice-light.m4a`, "");
    await env.FILES.put(`${files(who)}.voice-strong.m4a`, "made-up sound");
    const heard = (await read(await media(who, id))).voice;
    expect(Object.keys(heard)).toEqual(["strong"]);
    expect(decodeURIComponent(new URL(heard.strong).pathname)).toContain(`/${files(who)}.voice-strong.m4a`);

    const other = await made();
    expect((await media(other, id)).status).toBe(404);
    expect((await call("GET", `/api/edits/${id}/media`)).status).toBe(401);
  });

  it("is nothing without a words file that says where the video starts", async () => {
    const who = await made();
    const { id } = await opened(who);
    await env.FILES.put(`${files(who)}.mp4`, "made-up picture");
    for (const bad of ["not json", JSON.stringify({ start: 5, end: 1, words: [] }), JSON.stringify({ words: [] }), `{"start":0,"end":9,"words":[],"pad":"${"x".repeat(1_000_001)}"}`]) {
      await env.FILES.put(`${files(who)}.json`, bad);
      expect(await read(await media(who, id))).toMatchObject({ videoUrl: null, words: [] });
    }
  });
});

describe("the editor switched off", () => {
  it("answers no edit route, also for a document made while it was on", async () => {
    const who = await made();
    const { id } = await opened(who);
    const off = as(who, { EDITOR_ENABLED: "false" });
    for (const [method, path, body] of [
      ["GET", ""],
      ["GET", "/media"],
      ["PATCH", "", { rev: 0, patch: title("x") }],
      ["POST", "/undo", { rev: 0 }],
      ["POST", "/redo", { rev: 0 }],
      ["POST", "/render", { rev: 0 }],
      ["DELETE", ""],
    ] as const) {
      const response = await call(method, `/api/edits/${id}${path}`, body, off);
      expect(response.status, `${method} ${path}`).toBe(503);
      expect((await read(response)).code).toBe("not_yet");
    }
    expect((await call("GET", `/api/edits/${id}`, undefined, { env: { EDITOR_ENABLED: "false" } })).status).toBe(401);
    expect(await count("SELECT COUNT(*) AS n FROM edits WHERE id = ?1 AND rev = 0", id)).toBe(1);
  });

  it("offers no editing and makes no document", async () => {
    const who = await made();
    const job = (more: Partial<Env>) => call("GET", `/api/jobs/${who.job}`, undefined, as(who, more)).then(read);
    expect((await job({})).editable).toBe(true);
    for (const off of [{ EDITOR_ENABLED: "false" }, { EDITOR_ENABLED: undefined }]) {
      expect((await job(off)).editable).toBe(false);
      const refused = await call("POST", "/api/edits", { jobId: who.job, clip: 1 }, as(who, off));
      expect(refused.status).toBe(503);
      expect((await read(refused)).code).toBe("not_yet");
    }
  });

  it("is never offered on a render's own clips", async () => {
    const who = await made();
    const { id } = await opened(who);
    const { jobId } = await read(await render(who, id, 0));
    expect((await read(await call("GET", `/api/jobs/${jobId}`, undefined, as(who)))).editable).toBe(false);
  });
});

describe("rendering an edit", () => {
  it("is off until the engine can", async () => {
    const who = await made();
    const { id } = await opened(who);
    for (const off of [{ EDIT_RENDERS: undefined }, { EDIT_RENDERS: "false" }]) expect((await render(who, id, 0, off)).status).toBe(503);
    expect(await count("SELECT COUNT(*) AS n FROM jobs WHERE user_id = ?1 AND kind = 'edit'", who.id)).toBe(0);
  });

  it("holds credits, sends the engine the lowered document, and charges for the clip it delivers", async () => {
    const who = await made();
    const { id } = await opened(who);
    await patch(who, id, 0, title("A better title"));
    const before = await balance(who);
    outside.started.length = 0;
    const response = await render(who, id, 1);
    expect(response.status).toBe(200);
    const { jobId, credits } = await read(response);
    expect(credits).toBeGreaterThan(0);
    expect(await balance(who)).toMatchObject({ held: credits, balance: before.balance });

    expect(outside.started).toHaveLength(1);
    const sent = outside.started[0]!.body as Record<string, any>;
    expect(sent).toMatchObject({
      jobId,
      userId: who.id,
      kind: "edit",
      source: { type: "youtube", url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ" },
      edit: { sourcePrefix: `u/${who.id}/j/${who.job}/`, clip: 1, clipKey: `u/${who.id}/j/${jobId}/edit.json` },
      maxSeconds: 31,
      r2Prefix: `u/${who.id}/j/${jobId}/`,
    });
    const lowered = await (await env.FILES.get(sent.edit.clipKey))!.json<Record<string, any>>();
    expect(lowered).toMatchObject({ id, hook: { lines: ["A better title"] }, video: { key: "a-video-1", width: 1920, duration: 1800 } });

    // A second click makes nothing and holds nothing.
    expect(await read(await render(who, id, 1))).toEqual({ jobId, credits: 0 });
    expect((await balance(who)).held).toBe(credits);
    // The export is among the person's videos, so that it can be found again.
    const listed = await read(await call("GET", "/api/jobs", undefined, as(who)));
    expect(listed.jobs.map((job: { jobId: string; exported?: boolean }) => [job.jobId, job.exported])).toEqual([[jobId, true], [who.job, undefined]]);

    await event(jobId, { type: "clip_ready", step: "render", clip: { n: 1, title: "A better title", seconds: 30 }, usage: [{ costUsd: 0.01 }] });
    await event(jobId, { type: "done" });
    const job = await read(await call("GET", `/api/jobs/${jobId}`, undefined, as(who)));
    expect(job).toMatchObject({ status: "done", exported: true, clips: [{ n: 1, title: "A better title" }] });
    // It only renders.
    expect(job.steps.map((step: { name: string }) => step.name)).toEqual(["render", "finish"]);
    expect(await balance(who)).toMatchObject({ held: 0, balance: before.balance - 3 });
    expect((await read(await render(who, id, 1))).jobId).toBe(jobId);
  });

  it("renders a new rev as a new job, and a failed render again", async () => {
    const who = await made();
    const { id } = await opened(who);
    const first = (await read(await render(who, id, 0))).jobId;
    await event(first, { type: "failed", error: { code: "unexpected" } });
    const second = (await read(await render(who, id, 0))).jobId;
    expect(second).not.toBe(first);
    await patch(who, id, 0, title("x"));
    expect((await render(who, id, 0)).status).toBe(409);
    expect((await read(await render(who, id, 1))).jobId).not.toBe(second);
  });

  it("starts nothing for what cannot be drawn yet, without credits, or without the source", async () => {
    const who = await made();
    const { id } = await opened(who);
    await patch(who, id, 0, { texts: { t1: { kind: "text", text: "hello", from: { t: 0 }, to: { t: 2 }, x: 0.5, y: 0.5 } } });
    const unsupported = await render(who, id, 1);
    expect(unsupported.status).toBe(422);
    expect(await read(unsupported)).toMatchObject({ code: "unsupported", unsupported: ["texts.t1"] });
    await step(who, id, "undo", 1);

    await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, ?2, 'charge', ?3, unixepoch())")
      .bind(who.id, -(await balance(who)).balance, `spent:${who.id}`)
      .run();
    const poor = await render(who, id, 2);
    expect(poor.status).toBe(402);
    expect(await count("SELECT COUNT(*) AS n FROM jobs WHERE user_id = ?1 AND kind = 'edit'", who.id)).toBe(0);
    expect((await env.FILES.list({ prefix: `u/${who.id}/` })).objects.filter((object) => object.key.endsWith("edit.json"))).toEqual([]);
  });

  it("is priced by the stretch that is fetched, with the proxy for a link only", async () => {
    const who = await made();
    const { id } = await opened(who);
    const proxied = { YOUTUBE_PROXY: "true", PROXY_USD_PER_GB: "4" } as Partial<Env>;
    const first = (await read(await render(who, id, 0, proxied))).credits;
    // A second kept stretch 500 s further on: the same short video, but more to fetch.
    expect((await patch(who, id, 0, { video: { order: ["s1", "s2", "far"], segments: { far: { asset: "main", in: 600, out: 602 } } } })).status).toBe(200);
    const spread = (await read(await render(who, id, 1, proxied))).credits;
    expect(spread).toBeGreaterThan(first * 5);
    await patch(who, id, 1, { video: { segments: { far: { in: 1100, out: 1102 } } } });
    const tooFar = await render(who, id, 2, proxied);
    expect(tooFar.status).toBe(422);
    expect((await read(tooFar)).code).toBe("too_spread");
  });

  it("takes a stretch as long as the longest recording (901 s, crates/engine/limits.json), and no longer", async () => {
    const who = await made();
    const { id } = await opened(who);
    const { doc } = await read(await call("GET", `/api/edits/${id}`, undefined, { cookie: who.cookie }));
    const first = Math.min(...doc.video.order.map((name: string) => doc.video.segments[name].in));
    const until = (end: number) => ({ asset: "main", in: end - 2, out: end });
    const order = [...doc.video.order, "far"];
    // 900 and 901 s from the first kept moment to the last are exported; 902 are not.
    for (const [rev, span, status] of [[0, 900, 200], [1, 901, 200], [2, 902, 422]] as const) {
      expect((await patch(who, id, rev, { video: { order, segments: { far: until(first + span) } } })).status).toBe(200);
      const answer = await render(who, id, rev + 1);
      expect(answer.status, `${span} s`).toBe(status);
      if (status === 422) expect((await read(answer)).code).toBe("too_spread");
    }
  });

  it("needs the upload the clip came from", async () => {
    const who = await account();
    const key = `u/${who.id}/uploads/up1/video.mp4`;
    await env.DB.prepare(
      "INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at, duration_seconds) VALUES (?1, ?2, ?3, 'r', 'talk.mp4', 5, 'video/mp4', 5, 'complete', unixepoch(), 1800)",
    )
      .bind(`up-${who.id}`, who.id, key)
      .run();
    const mine = await made({ type: "upload", key }, who);
    const { id } = await opened(mine);
    await env.DB.prepare("DELETE FROM uploads WHERE user_id = ?1").bind(who.id).run();
    const gone = await render(mine, id, 0);
    expect(gone.status).toBe(410);
    expect((await read(gone)).code).toBe("source_gone");
  });
});
