// B-roll (docs/phase2-editing.md, "B-roll"). The engine is a fake, its events are signed here; so are the stock services.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { layout, parseEditDoc, removeOverlayPatch, type EditDoc } from "../../../packages/editdoc/src/index.ts";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { sweepBroll } from "../src/broll";
import { probeVideoFile } from "../src/mp4";
import { keptFile, permitted, plainQuery, previewFile } from "../src/stock";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "./helpers";
import { mp4, sha256 } from "./mp4";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(
    ["DELETE FROM rate_events", "DELETE FROM gallery", "DELETE FROM stock_searches", "DELETE FROM jobs WHERE status <> 'done' AND id NOT IN (SELECT job_id FROM edits)"].map((sql) =>
      env.DB.prepare(sql),
    ),
  );
});

const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 120 }],
  cuts: [],
  words: [
    { text: "a", start: 104, end: 104.5, confidence: 0.9 },
    { text: "lion", start: 105, end: 106, confidence: 0.9 },
  ],
  hook: { lines: ["lions"], highlight: [] },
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

async function made(): Promise<Made> {
  const who = await account();
  await grant(who.id, 1000);
  const response = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, as(who));
  const job = (await read(response)).jobId as string;
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}video.json`, JSON.stringify({ info: { key: "a-video-1", duration: 1800, width: 1920, height: 1080, fps: 30 } }));
  await env.FILES.put(`${prefix}clips/1.json`, JSON.stringify(CLIP));
  await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 20 } });
  await event(job, { type: "done" });
  const edit = await read(await call("POST", "/api/edits", { jobId: job, clip: 1 }, as(who)));
  return { ...who, job, edit: edit.id as string, doc: edit.doc as EditDoc };
}

const one = <T>(sql: string, ...values: unknown[]) => env.DB.prepare(sql).bind(...values).first<T>();
const balance = async (who: Account) => read(await call("GET", "/api/credits", undefined, as(who)));
const find = (who: Made, rev = who.doc.rev, more: Partial<Env> = {}) => call("POST", `/api/edits/${who.edit}/broll`, { rev }, as(who, more));
const status = async (who: Made, job: string) => read(await call("GET", `/api/edits/${who.edit}/broll/${job}`, undefined, as(who)));
const current = async (who: Made) => read(await call("GET", `/api/edits/${who.edit}`, undefined, as(who)));
const spent = { type: "step_done", step: "broll", usage: [{ kind: "ai", provider: "openrouter", units: 1000, costUsd: 0.02 }] };

const PAGE = "https://pixabay.com/videos/id-42/";
/** What the step writes: one video it downloaded, and the change that shows it over the word "lion". */
async function brought(who: Made, job: string, { bytes = mp4(), change = {}, clip = {} } = {}): Promise<Response> {
  const prefix = `u/${who.id}/j/${job}/`;
  await env.FILES.put(`${prefix}broll/slot-1.mp4`, bytes);
  const anchor = (src: number) => ({ src, seg: who.doc.video.order[0]! });
  const patch = {
    assets: { broll_pixabay_42: { kind: "video", width: 99, height: 99, duration: 99, fps: 99 } },
    overlays: { broll1: { asset: "broll_pixabay_42", from: anchor(105), to: anchor(107), in: 3, volume: 2, rect: { x: 0, y: 0, width: 2, height: 2 }, ...change } },
  };
  const credit = { asset: "broll_pixabay_42", source: "pixabay", id: 42, page: PAGE, author: "Bo\u202e", words: "lion, savanna", query: "lion", slot: 1, hash: await sha256(bytes), ...clip };
  await env.FILES.put(`${prefix}patch.json`, JSON.stringify({ patch, summary: "Added 1 b-roll insert.", clips: [credit] }));
  await event(job, spent);
  return event(job, { type: "done" });
}

const asked = async (who: Made) => {
  const response = await find(who);
  expect(response.status).toBe(200);
  return (await read(response)).jobId as string;
};

describe("finding b-roll", () => {
  it("is off unless switched on, and only the owner's", async () => {
    const who = await made();
    expect((await find(who, who.doc.rev, { BROLL_ENABLED: "false" })).status).toBe(503);
    expect((await call("GET", "/api/broll/clips", undefined, as(who, { BROLL_ENABLED: "" }))).status).toBe(503);
    expect((await current(who)).broll).toBe(true);
    const other = await made();
    expect((await call("POST", `/api/edits/${who.edit}/broll`, { rev: 0 }, as(other))).status).toBe(404);
    expect((await call("POST", `/api/edits/${who.edit}/broll`, { rev: 0 })).status).toBe(401);
    expect((await find(who, who.doc.rev + 1)).status).toBe(409);
  });

  it("is a job of its own, held for, that the engine gets the document and the gallery of", async () => {
    const who = await made();
    const before = await balance(who);
    outside.started.length = 0;
    const job = await asked(who);
    expect((await read(await find(who))).jobId).toBe(job);
    const body = outside.started[0]!.body as unknown as Record<string, unknown>;
    expect(body).toMatchObject({ jobId: job, kind: "broll", maxSeconds: 21 });
    expect(body.ai).toBeUndefined();
    expect(body.edit).toBeUndefined();
    const prefix = `u/${who.id}/j/${job}/`;
    expect(await (await env.FILES.get(`${prefix}edit.json`))!.json()).toMatchObject({ format: "clipkit.edit" });
    expect(await (await env.FILES.get(`${prefix}gallery.json`))!.json()).toEqual([]);
    expect((await balance(who)).held).toBe(before.held + 12);
    expect((await status(who, job)).status).toBe("working");
  });

  it("keeps what comes back as a suggestion, its videos in the gallery, and applies it when accepted", async () => {
    const who = await made();
    const job = await asked(who);
    const before = (await balance(who)).balance as number;
    expect((await brought(who, job)).status).toBe(200);

    const row = (await one<Record<string, unknown>>("SELECT * FROM gallery"))!;
    expect(row).toMatchObject({ source: "pixabay", source_id: 42, licence: "Pixabay Content License", page: PAGE, author: "Bo", words: "lion, savanna", width: 1080, height: 1920, duration: 6, fps: 30 });
    expect(await env.FILES.head(`gallery/${row.hash as string}.mp4`)).not.toBeNull();
    // The job's own files are gone.
    for (const name of ["edit.json", "patch.json", "broll/slot-1.mp4"]) expect(await env.FILES.head(`u/${who.id}/j/${job}/${name}`)).toBeNull();
    // Charged what it cost, times the margin.
    expect(before - ((await balance(who)).balance as number)).toBe(6);
    expect((await balance(who)).held).toBe(0);

    const ready = await status(who, job);
    expect(ready).toMatchObject({ status: "ready", summary: "Found 1 b-roll insert.", clips: [{ asset: "broll_pixabay_42", page: PAGE, author: "Bo" }] });
    expect((await current(who)).doc).toEqual(who.doc);

    const accepted = await call("POST", `/api/edits/${who.edit}/broll/${job}/accept`, { rev: who.doc.rev }, as(who));
    expect(accepted.status).toBe(200);
    const edit = await read(accepted);
    const doc = edit.doc as EditDoc;
    expect(doc.assets.broll_pixabay_42).toEqual({ kind: "video", width: 1080, height: 1920, duration: 6, fps: 30 });
    // Silent, over the whole frame, from its start: nothing else of what the step said is taken.
    expect(doc.overlays!.broll1).toMatchObject({ asset: "broll_pixabay_42", in: 0, volume: 0, fit: "cover" });
    expect(doc.overlays!.broll1!.rect).toBeUndefined();
    expect(edit.files.broll_pixabay_42).toContain(`/u/${who.id}/broll/broll_pixabay_42.mp4?`);
    expect(await env.FILES.head(`u/${who.id}/broll/broll_pixabay_42.mp4`)).not.toBeNull();
    expect(await one("SELECT by, label FROM edit_steps WHERE edit_id = ?1 ORDER BY seq DESC", who.edit)).toEqual({ by: "ai", label: "B-roll" });
    // Undone, and the rev has moved: the suggestion is gone.
    expect((await call("POST", `/api/edits/${who.edit}/broll/${job}/accept`, { rev: doc.rev }, as(who))).status).toBe(409);
    expect((await call("POST", `/api/edits/${who.edit}/undo`, { rev: doc.rev }, as(who))).status).toBe(200);
    expect((await current(who)).doc.overlays?.broll1).toBeUndefined();
  });

  it("keeps a video once, by its number and by its bytes", async () => {
    const who = await made();
    await brought(who, await asked(who));
    await brought(who, await asked(who), { clip: { slot: undefined } });
    await brought(who, await asked(who), { clip: { id: 43, asset: "broll_pixabay_43" }, change: { asset: "broll_pixabay_43" } });
    expect(await one("SELECT COUNT(*) AS n FROM gallery")).toEqual({ n: 1 });
  });

  it("believes nothing the step says of its files", async () => {
    const who = await made();
    const turned = async (what: Parameters<typeof brought>[2]) => {
      await env.DB.prepare("DELETE FROM gallery").run();
      const job = await asked(who);
      await brought(who, job, what);
      expect((await one("SELECT status FROM jobs WHERE id = ?1", job))).toEqual({ status: "failed" });
      expect(await one("SELECT suggestion_json FROM edits WHERE id = ?1", who.edit)).toEqual({ suggestion_json: null });
    };
    await turned({ clip: { hash: "0".repeat(64) } });
    await turned({ bytes: new TextEncoder().encode("#EXTM3U\nhttp://169.254.169.254/") });
    await turned({ bytes: mp4({ sound: true }) });
    await turned({ bytes: mp4({ seconds: 900 }) });
    await turned({ clip: { asset: "brand_logo" } });
    await turned({ clip: { source: "upload" } });
    await turned({ clip: { slot: 99 } });
    await turned({ change: { asset: "main" } });
    await turned({ change: { from: { src: 5000 }, to: { src: 5002 } } });
    await turned({ change: { from: "x" } });
    expect(await one("SELECT COUNT(*) AS n FROM gallery")).toEqual({ n: 1 });
  });

  it("drops a page that is not on the service", async () => {
    const who = await made();
    await brought(who, await asked(who), { clip: { page: "https://evil.example/pixabay.com" } });
    expect(await one("SELECT page FROM gallery")).toEqual({ page: "" });
  });

  it("can be discarded, and a failure gives the hold back but for what was paid", async () => {
    const who = await made();
    const job = await asked(who);
    expect((await call("DELETE", `/api/edits/${who.edit}/broll/${job}`, undefined, as(who))).status).toBe(200);
    expect((await status(who, job)).status).toBe("failed");
    const next = await asked(who);
    await event(next, spent);
    await event(next, { type: "failed", step: "broll", error: { code: "bad_reply" } });
    expect((await status(who, next)).error.code).toBe("bad_reply");
    expect((await balance(who)).held).toBe(0);
    expect(await one("SELECT COALESCE(-SUM(delta), 0) AS n FROM credit_ledger WHERE job_id = ?1 AND kind = 'charge'", next)).toEqual({ n: 6 });
  });
});

const VIDEO = mp4();
const hit = (id: number, tags: string, host = "cdn.pixabay.com") => ({
  id,
  pageURL: `https://pixabay.com/videos/id-${id}/`,
  user: "Bo",
  tags,
  duration: 8,
  videos: {
    large: { url: `https://${host}/video/${id}_large.mp4`, width: 1080, height: 1920, size: 5000 },
    tiny: { url: `https://${host}/video/${id}_tiny.mp4`, width: 360, height: 640, size: 900 },
  },
});
const stockAsked: string[] = [];
function services(hits: object[], file = VIDEO): void {
  stockAsked.length = 0;
  outside.stock = (request) => {
    const url = new URL(request.url);
    stockAsked.push(`${url.host}${url.pathname}`);
    if (url.host === "pixabay.com") return Response.json({ hits });
    return new Response(file, { headers: { "content-type": "video/mp4", "content-length": String(file.length) } });
  };
}
const keyed = { PIXABAY_KEY: "pixabay-test-key" };
const search = async (who: Account, q: string) => read(await call("GET", `/api/broll/search?q=${encodeURIComponent(q)}`, undefined, as(who, keyed)));

describe("searching and adding footage", () => {
  it("asks the gallery first, then a service once a day, and never shows another host's files", async () => {
    const who = await account();
    services([hit(1, "lion, grass"), hit(2, "lion", "evil.example")]);
    const found = await search(who, "a Lion!");
    expect(found.results.map((one: { id: number }) => one.id)).toEqual([1]);
    expect(found.results[0].previewUrl).toBe("https://api.test/api/broll/preview/pixabay/1?q=a%20lion");
    await search(who, "a lion");
    expect(stockAsked).toEqual(["pixabay.com/api/videos/"]);

    const preview = await call("GET", "/api/broll/preview/pixabay/1?q=a%20lion", undefined, as(who, keyed));
    expect(preview.status).toBe(200);
    expect(preview.headers.get("content-type")).toBe("video/mp4");
    expect((await preview.arrayBuffer()).byteLength).toBe(VIDEO.length);
    expect(stockAsked.at(-1)).toBe("cdn.pixabay.com/video/1_tiny.mp4");
    // A player asks for a part: the service is asked for that part.
    const whole = outside.stock!;
    outside.stock = (request) => {
      expect(request.headers.get("range")).toBe("bytes=0-1");
      return new Response("ab", { status: 206, headers: { "content-type": "video/mp4", "content-length": "2", "content-range": "bytes 0-1/900" } });
    };
    const part = await call("GET", "/api/broll/preview/pixabay/1?q=a%20lion", undefined, { ...as(who, keyed), headers: { range: "bytes=0-1" } });
    expect([part.status, part.headers.get("content-range"), await part.text()]).toEqual([206, "bytes 0-1/900", "ab"]);
    outside.stock = whole;
    expect((await call("GET", "/api/broll/preview/pixabay/2?q=a%20lion", undefined, as(who, keyed))).status).toBe(404);
    expect((await call("GET", "/api/broll/preview/pixabay/1?q=a%20lion")).status).toBe(401);

    const added = await call("POST", "/api/broll/clips", { source: "pixabay", id: 1, q: "a lion" }, as(who, keyed));
    expect(added.status).toBe(200);
    expect(await read(added)).toMatchObject({ asset: "broll_pixabay_1", width: 1080, height: 1920, duration: 6 });
    expect(stockAsked.at(-1)).toBe("cdn.pixabay.com/video/1_large.mp4");
    expect((await env.FILES.list({ prefix: `u/${who.id}/broll/` })).objects.map((object) => object.key)).toEqual([`u/${who.id}/broll/broll_pixabay_1.mp4`]);
    expect(await one("SELECT hash, words FROM gallery")).toEqual({ hash: await sha256(VIDEO), words: "lion, grass" });

    // Another person finds it in the gallery, and it is copied without the service being asked for the file.
    const other = await account();
    const again = await search(other, "lion");
    expect(again.results[0]).toMatchObject({ hash: await sha256(VIDEO), id: 1 });
    const asks = stockAsked.length;
    expect((await call("POST", "/api/broll/clips", { hash: again.results[0].hash }, as(other, keyed))).status).toBe(200);
    expect(stockAsked.length).toBe(asks);
  });

  it("without a key only the gallery is searched", async () => {
    const who = await account();
    expect(await read(await call("GET", "/api/broll/search?q=lion", undefined, as(who)))).toEqual({ results: [], services: [] });
  });

  it("keeps nothing of a download that is not the video it should be", async () => {
    const who = await account();
    services([hit(3, "lion")], new TextEncoder().encode("<html>"));
    await search(who, "lion");
    expect((await call("POST", "/api/broll/clips", { source: "pixabay", id: 3, q: "lion" }, as(who, keyed))).status).toBe(400);
    outside.stock = () => new Response(null, { status: 302, headers: { location: "http://169.254.169.254/latest" } });
    expect((await call("POST", "/api/broll/clips", { source: "pixabay", id: 3, q: "lion" }, as(who, keyed))).status).toBe(502);
    expect((await env.FILES.list({ prefix: `u/${who.id}/` })).objects).toEqual([]);
    expect(await one("SELECT COUNT(*) AS n FROM gallery")).toEqual({ n: 0 });
  });

  it("reads queries, hosts and sizes as the engine does", () => {
    expect(plainQuery("https://evil.example/?k=1 and more words")).toBe("https evil example k 1");
    expect(plainQuery("<>\u202e")).toBeNull();
    for (const url of ["http://cdn.pixabay.com/a.mp4", "https://cdn.pixabay.com.evil.com/a.mp4", "https://cdn.pixabay.com@evil.com/a.mp4", "https://cdn.pixabay.com:8443/a.mp4"]) {
      expect(permitted(url), url).toBe(false);
    }
    const sizes = [[3840, 2160], [1080, 1920], [540, 960], [2160, 3840]].map(([width, height]) => ({ url: `https://cdn.pixabay.com/${width}.mp4`, width: width!, height: height!, size: 1 }));
    const video = { source: "pixabay" as const, id: 1, page: "", author: "", words: "", duration: 5, files: sizes };
    expect([keptFile(video)!.width, previewFile(video)!.width]).toEqual([1080, 540]);
  });
});

describe("own footage", () => {
  const upload = async (who: Account, bytes: Uint8Array, said = bytes.length) => {
    const plan = await read(await call("POST", "/api/broll/upload", { type: "video/quicktime", size: said }, as(who)));
    expect(plan.url).toContain(`/u/${who.id}/broll/incoming-${plan.asset}?`);
    await env.FILES.put(`u/${who.id}/broll/incoming-${plan.asset}`, bytes);
    return { asset: plan.asset as string, done: await call("POST", `/api/broll/upload/${plan.asset}/complete`, {}, as(who)) };
  };

  it("is looked at before it is kept, never reaches the gallery, and can be deleted", async () => {
    const who = await account();
    expect((await call("POST", "/api/broll/upload", { type: "image/gif", size: 10 }, as(who))).status).toBe(400);
    expect((await call("POST", "/api/broll/upload", { type: "video/mp4", size: 81 * 1024 * 1024 }, as(who))).status).toBe(400);
    const good = await upload(who, mp4({ width: 1920, height: 1080, turned: true, seconds: 4, fps: 25 }));
    expect(good.done.status).toBe(200);
    expect(await read(good.done)).toMatchObject({ source: "upload", width: 1920, height: 1080, duration: 4 });
    for (const [bytes, said] of [[new TextEncoder().encode("not a video at all"), undefined], [mp4(), 5], [mp4({ sound: true }), undefined]] as const) {
      expect((await upload(who, bytes, said)).done.status).toBe(400);
    }
    expect((await env.FILES.list({ prefix: `u/${who.id}/` })).objects.map((object) => object.key)).toEqual([`u/${who.id}/broll/${good.asset}.mp4`]);
    expect((await read(await call("GET", "/api/broll/clips", undefined, as(who)))).clips.map((clip: { asset: string }) => clip.asset)).toEqual([good.asset]);
    expect(await one("SELECT COUNT(*) AS n FROM gallery")).toEqual({ n: 0 });

    const other = await account();
    expect((await call("DELETE", `/api/broll/clips/${good.asset}`, undefined, as(other))).status).toBe(404);
    expect((await call("POST", `/api/broll/upload/${good.asset}/complete`, {}, as(other))).status).toBe(400);
    expect((await call("DELETE", `/api/broll/clips/${good.asset}`, undefined, as(who))).status).toBe(200);
    expect((await env.FILES.list({ prefix: `u/${who.id}/` })).objects).toEqual([]);
  });

  it("goes in at a moment, is swapped, is rendered from this person's own key, and comes off", async () => {
    const who = await made();
    const first = await upload(who, mp4({ seconds: 5, note: "one" }));
    const second = await upload(who, mp4({ seconds: 8, note: "two" }));
    const insert = (body: object) => call("POST", `/api/edits/${who.edit}/inserts`, body, as(who));
    expect((await insert({ rev: 0, asset: "broll_up_0000000000000000", at: 1 })).status).toBe(404);
    expect((await insert({ rev: 0, asset: first.asset, at: 500 })).status).toBe(422);
    expect((await call("PATCH", `/api/edits/${who.edit}`, { rev: 0, patch: { assets: { [first.asset]: { kind: "video" } } } }, as(who))).status).toBe(400);

    let edit = await read(await insert({ rev: 0, asset: first.asset, at: 5 }));
    const [id] = Object.keys(edit.doc.overlays as object) as [string];
    expect(edit.doc.overlays[id]).toMatchObject({ asset: first.asset, volume: 0 });
    edit = await read(await insert({ rev: edit.rev, asset: second.asset, overlay: id }));
    expect(edit.doc.overlays[id].asset).toBe(second.asset);
    expect(Object.keys(edit.files)).toEqual([second.asset]);

    outside.started.length = 0;
    const render = await call("POST", `/api/edits/${who.edit}/render`, { rev: edit.rev }, as(who, { EDIT_RENDERS: "true" }));
    expect(render.status).toBe(200);
    expect((outside.started[0]!.body as unknown as { edit: { assets: object } }).edit.assets).toEqual({ [second.asset]: `u/${who.id}/broll/${second.asset}.mp4` });
    const { jobId } = await read(render);
    const lowered = await (await env.FILES.get(`u/${who.id}/j/${jobId}/edit.json`))!.json<{ overlays: { asset: string }[] }>();
    expect(lowered.overlays.map((overlay) => overlay.asset)).toEqual([second.asset]);

    // Its clip deleted, the edit cannot be exported; taken off, it can.
    await call("DELETE", `/api/broll/clips/${second.asset}`, undefined, as(who));
    edit = await read(await call("PATCH", `/api/edits/${who.edit}`, { rev: edit.rev, patch: { captions: { off: true } } }, as(who)));
    const refused = await call("POST", `/api/edits/${who.edit}/render`, { rev: edit.rev }, as(who, { EDIT_RENDERS: "true" }));
    expect(refused.status).toBe(422);
    expect(await read(refused)).toMatchObject({ code: "unsupported", message: "Some b-roll footage in this edit is missing." });
    const parsed = parseEditDoc(edit.doc, { reorder: true });
    const doc = parsed.ok ? parsed.doc : (edit.doc as EditDoc);
    expect(layout(doc).duration).toBeGreaterThan(0);
    edit = await read(await call("PATCH", `/api/edits/${who.edit}`, { rev: edit.rev, patch: removeOverlayPatch(doc) }, as(who)));
    expect(edit.doc.overlays?.[id]).toBeUndefined();
  });

  it("goes with the account, is in its data export, and old clips no edit shows are swept", async () => {
    const who = await made();
    const shown = await upload(who, mp4({ note: "shown" }));
    const spare = await upload(who, mp4({ note: "spare" }));
    await call("POST", `/api/edits/${who.edit}/inserts`, { rev: 0, asset: shown.asset, at: 5 }, as(who));
    await env.DB.prepare("UPDATE broll_clips SET created_at = 0").run();
    await sweepBroll(env);
    expect((await env.FILES.list({ prefix: `u/${who.id}/broll/` })).objects.map((object) => object.key)).toEqual([`u/${who.id}/broll/${shown.asset}.mp4`]);
    expect(spare.asset).not.toBe(shown.asset);

    const data = await read(await call("POST", "/api/me/export", {}, as(who)));
    expect(data.broll).toMatchObject([{ asset: shown.asset, source: "upload" }]);
    expect((await call("DELETE", "/api/me", { password: "correct horse battery" }, as(who))).status).toBe(200);
    expect(await one("SELECT COUNT(*) AS n FROM broll_clips WHERE user_id = ?1", who.id)).toEqual({ n: 0 });
    expect((await env.FILES.list({ prefix: `u/${who.id}/` })).objects).toEqual([]);
  });
});

describe("reading an MP4", () => {
  it("says what the video is, and nothing of anything else", async () => {
    await env.FILES.put("t/a.mp4", mp4({ width: 640, height: 360, seconds: 2.5, fps: 25 }));
    expect(await probeVideoFile(env, "t/a.mp4")).toMatchObject({ width: 640, height: 360, duration: 2.5, fps: 25 });
    const cut = mp4().slice(0, 60);
    const lying = mp4().slice();
    new DataView(lying.buffer).setUint32(0, 4);
    for (const bytes of [cut, lying, mp4({ width: 8 }), mp4({ seconds: 0 }), new Uint8Array(64)]) {
      await env.FILES.put("t/b.mp4", bytes);
      expect(await probeVideoFile(env, "t/b.mp4")).toBeNull();
    }
    expect(await probeVideoFile(env, "t/none.mp4")).toBeNull();
  });
});

describe("the brand logo on an edit", () => {
  // A PNG's header and its end: all the Worker reads.
  const u32 = (n: number) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
  const chunk = (name: string, data: number[]) => [...u32(data.length), ...new TextEncoder().encode(name), ...data, 0, 0, 0, 0];
  const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, ...chunk("IHDR", [...u32(200), ...u32(100), 8, 6, 0, 0, 0]), ...chunk("IDAT", [1, 2, 3]), ...chunk("IEND", [])]);

  async function withLogo(who: Made) {
    expect((await call("POST", "/api/brand/logo", { type: "image/png", size: PNG.length }, as(who))).status).toBe(200);
    await env.FILES.put(`u/${who.id}/brand/upload`, PNG);
    expect((await call("POST", "/api/brand/logo/complete", {}, as(who))).status).toBe(200);
  }
  const put = (who: Made, body: object, by: Account = who) => call("POST", `/api/edits/${who.edit}/logo`, body, as(by));

  it("is the owner's own, kept copy, put on and moved, and goes to the export by our key alone", async () => {
    const who = await made();
    const other = await made();
    await withLogo(other);
    expect((await read(await put(who, { rev: 0 }))).code).toBe("no_logo");
    await withLogo(who);
    expect((await put(who, { rev: 0 }, other)).status).toBe(404);
    expect((await call("POST", `/api/edits/${who.edit}/logo`, { rev: 0 })).status).toBe(401);
    expect((await put(who, { rev: 0, place: "middle" })).status).toBe(400);
    expect((await put(who, { rev: 0, size: "big" })).status).toBe(400);

    // Nothing a request says of a file is listened to.
    const first = await read(await put(who, { rev: 0, key: `u/${other.id}/brand/upload`, asset: "broll_up_0", logo: "https://evil.example/x.png" }));
    expect(Object.keys(first.doc.assets)).toEqual(["main", "brand_logo"]);
    expect(first.doc.overlays.brand_logo.asset).toBe("brand_logo");
    expect(new URL(first.files.brand_logo as string).pathname).toMatch(new RegExp(`/u/${who.id}/brand/logo-[0-9a-f]{16}\\.png$`));

    const moved = await read(await put(who, { rev: first.rev, place: "bottom_left", size: 0.2 }));
    expect(moved.doc.overlays.brand_logo.rect.x).toBe(48);
    expect(Object.keys(moved.doc.overlays)).toEqual(["brand_logo"]);

    outside.started.length = 0;
    expect((await call("POST", `/api/edits/${who.edit}/render`, { rev: moved.rev }, as(who, { EDIT_RENDERS: "true" }))).status).toBe(200);
    const sent = outside.started.at(-1)!.body as unknown as { edit: { assets: Record<string, string> } };
    expect(Object.keys(sent.edit.assets)).toEqual(["brand_logo"]);
    expect(sent.edit.assets.brand_logo).toMatch(new RegExp(`^u/${who.id}/brand/logo-[0-9a-f]{16}\\.png$`));

    const off = await read(await call("PATCH", `/api/edits/${who.edit}`, { rev: moved.rev, patch: removeOverlayPatch(moved.doc, "brand_logo") }, as(who)));
    expect(off.doc.overlays ?? {}).toEqual({});
  });
});
