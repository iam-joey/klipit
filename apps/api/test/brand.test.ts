// The brand kit and saved templates (docs/phase2-editing.md). The engine is a fake, as in edits.test.ts.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { stylePatch, styleOf } from "../../../packages/editdoc/src/index.ts";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { maintain } from "../src/maintenance";
import { probePicture } from "../src/picture";
import { account, call, fakeOutside, grant, outside, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM jobs WHERE status <> 'done' AND id NOT IN (SELECT job_id FROM edits)"].map((sql) => env.DB.prepare(sql)));
});

const u32 = (n: number) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];
const le32 = (n: number) => u32(n).reverse();
const ascii = (words: string) => [...words].map((letter) => letter.charCodeAt(0));
const chunk = (name: string, data: number[]) => [...u32(data.length), ...ascii(name), ...data, 0, 0, 0, 0];
const SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const png = (width = 200, height = 100, more: number[] = []) =>
  new Uint8Array([...SIGNATURE, ...chunk("IHDR", [...u32(width), ...u32(height), 8, 6, 0, 0, 0]), ...more, ...chunk("IDAT", [1, 2, 3]), ...chunk("IEND", [])]);
const jpeg = (width = 200, height = 100) =>
  new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0, 16, ...ascii("JFIF"), 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xc0, 0, 11, 8, height >> 8, height & 255, width >> 8, width & 255, 1, 1, 0x11, 0, 0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0, 1, 2, 3, 0xff, 0xd9]);
const riff = (chunks: number[]) => new Uint8Array([...ascii("RIFF"), ...le32(chunks.length + 4), ...ascii("WEBP"), ...chunks]);
const webpChunk = (name: string, data: number[]) => [...ascii(name), ...le32(data.length), ...data, ...(data.length & 1 ? [0] : [])];
const webp = () => riff(webpChunk("VP8L", [0x2f, ...le32(199 | (99 << 14)), 0, 0, 0, 0, 0]));
const webpMoving = () => riff([...webpChunk("VP8X", [0x02, 0, 0, 0, 199, 0, 0, 99, 0, 0]), ...webpChunk("ANIM", [0, 0, 0, 0, 0, 0])]);

describe("what a logo may be", () => {
  it("reads the three kinds and their size", () => {
    expect(probePicture(png())).toEqual({ type: "image/png", width: 200, height: 100 });
    expect(probePicture(jpeg())).toEqual({ type: "image/jpeg", width: 200, height: 100 });
    expect(probePicture(webp())).toEqual({ type: "image/webp", width: 200, height: 100 });
  });

  it("refuses everything else", () => {
    const bad: Record<string, Uint8Array> = {
      svg: new TextEncoder().encode('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><script>alert(1)</script></svg>'),
      gif: new Uint8Array([...ascii("GIF89a"), 200, 0, 100, 0, ...new Array(30).fill(0)]),
      "moving png": png(200, 100, chunk("acTL", [0, 0, 0, 2, 0, 0, 0, 0])),
      "moving webp": webpMoving(),
      "something after a png": new Uint8Array([...png(), ...ascii("<html>")]),
      "something after a jpeg": new Uint8Array([...jpeg(), ...ascii("<html>")]),
      "a cut png": png().slice(0, -12),
      "too small": png(8, 8),
      "too wide": png(5000, 100),
      "too big": new Uint8Array(2 * 1024 * 1024 + 1),
    };
    for (const [name, bytes] of Object.entries(bad)) expect(probePicture(bytes), name).toBeNull();
  });
});

const brand = (who: Account, more: Partial<Env> = {}) => call("GET", "/api/brand", undefined, { cookie: who.cookie, env: more });
const announce = (who: Account, type: string, size: number) => call("POST", "/api/brand/logo", { type, size }, { cookie: who.cookie });
const complete = (who: Account) => call("POST", "/api/brand/logo/complete", {}, { cookie: who.cookie });
/** What the browser does with the link: the file lands at the upload's place. */
const put = (who: Account, bytes: Uint8Array) => env.FILES.put(`u/${who.id}/brand/upload`, bytes);
const files = async (who: Account) => (await env.FILES.list({ prefix: `u/${who.id}/brand/` })).objects.map((object) => object.key);
async function logo(who: Account, bytes: Uint8Array, type = "image/png"): Promise<Response> {
  expect((await announce(who, type, bytes.length)).status).toBe(200);
  await put(who, bytes);
  return complete(who);
}

describe("the brand kit", () => {
  it("is nobody's without a sign-in, and nothing while the editor is off", async () => {
    expect((await call("GET", "/api/brand")).status).toBe(401);
    const who = await account();
    for (const [method, path] of [["GET", "/api/brand"], ["PATCH", "/api/brand"], ["POST", "/api/brand/logo"], ["POST", "/api/brand/logo/complete"], ["DELETE", "/api/brand/logo"], ["GET", "/api/templates"], ["POST", "/api/templates"]] as const) {
      const response = await call(method, path, method === "GET" || method === "DELETE" ? undefined : {}, { cookie: who.cookie, env: { EDITOR_ENABLED: "false" } });
      expect(response.status, `${method} ${path}`).toBe(503);
    }
  });

  it("keeps colours of six hex digits and a font of ours", async () => {
    const who = await account();
    const set = (body: object) => call("PATCH", "/api/brand", body, { cookie: who.cookie });
    expect(await read(await brand(who))).toMatchObject({ colours: [], font: null, logo: null });
    expect(await read(await set({ colours: ["#FF8800", "#ff8800", "#000000"], font: "Inter Bold" }))).toMatchObject({ colours: ["#ff8800", "#000000"], font: "Inter Bold" });
    expect(await read(await set({ font: null }))).toMatchObject({ colours: ["#ff8800", "#000000"], font: null });
    for (const bad of [{ colours: ["red"] }, { colours: ["#fff"] }, { colours: ["#000000", "#111111", "#222222", "#333333", "#444444"] }, { colours: "#000000" }, { font: "Comic Sans" }]) {
      expect((await set(bad)).status, JSON.stringify(bad)).toBe(400);
    }
    expect((await read(await brand(who))).colours).toHaveLength(2);
  });

  it("gives a link that fixes the file's size and kind, and keeps only what it looked at", async () => {
    const who = await account();
    const announced = await read(await announce(who, "image/png", png().length));
    const url = new URL(announced.url);
    expect(url.pathname.endsWith(`/u/${who.id}/brand/upload`)).toBe(true);
    expect(url.searchParams.get("X-Amz-SignedHeaders")).toBe("content-length;content-type;host");
    await put(who, png());
    const done = await read(await complete(who));
    expect(done.logo).toMatchObject({ type: "image/png", width: 200, height: 100, bytes: png().length });
    const kept = await files(who);
    expect(kept).toHaveLength(1);
    expect(kept[0]).toMatch(/\/brand\/logo-[0-9a-f]{16}\.png$/);
    // The link used again writes over the upload's place only.
    await put(who, new TextEncoder().encode("<svg/>"));
    expect((await complete(who)).status).toBe(400);
    expect((await read(await brand(who))).logo).toMatchObject({ type: "image/png" });
    // A newer logo replaces it.
    expect((await logo(who, jpeg(), "image/jpeg")).status).toBe(200);
    expect((await files(who)).filter((key) => key.includes("logo-"))).toEqual([expect.stringMatching(/\.jpg$/)]);
    expect((await read(await call("DELETE", "/api/brand/logo", undefined, { cookie: who.cookie }))).logo).toBeNull();
    expect(await files(who)).toEqual([]);
  });

  it("refuses what is not the picture that was announced, and throws it away", async () => {
    const who = await account();
    expect((await complete(who)).status).toBe(400);
    for (const [type, size] of [["image/svg+xml", 100], ["image/gif", 100], ["image/png", 2 * 1024 * 1024 + 1], ["image/png", 0]] as const) {
      expect((await announce(who, type, size)).status, `${type} ${size}`).toBe(400);
    }
    // Not the size announced.
    await announce(who, "image/png", png().length + 1);
    await put(who, png());
    expect((await complete(who)).status).toBe(400);
    expect(await files(who)).toEqual([]);
    // Another kind than announced.
    expect((await logo(who, jpeg(), "image/png")).status).toBe(400);
    expect((await logo(who, new TextEncoder().encode("<svg xmlns='http://www.w3.org/2000/svg'/>".padEnd(60)))).status).toBe(400);
    expect(await files(who)).toEqual([]);
    expect((await read(await brand(who))).logo).toBeNull();
  });

  it("takes ten logos a day, and the cron empties an upload nobody finished", async () => {
    const who = await account();
    for (let n = 0; n < 10; n++) expect((await announce(who, "image/png", 100)).status).toBe(200);
    expect((await announce(who, "image/png", 100)).status).toBe(429);
    await put(who, png());
    await maintain(env);
    expect(await files(who)).toHaveLength(1);
    await env.DB.prepare("UPDATE brand_kits SET pending_at = pending_at - 90000 WHERE user_id = ?1").bind(who.id).run();
    await maintain(env);
    expect(await files(who)).toEqual([]);
    expect((await complete(who)).status).toBe(400);
  });
});

// --- templates -------------------------------------------------------------------------------------------------------

const templates = (who: Account) => call("GET", "/api/templates", undefined, { cookie: who.cookie });
const save = (who: Account, body: object) => call("POST", "/api/templates", body, { cookie: who.cookie });
const change = (who: Account, id: string, body: object) => call("PATCH", `/api/templates/${id}`, body, { cookie: who.cookie });
const STYLE = { captions: { style: "big_word" }, ending: { fade_out: 1 }, title: "off" };

describe("saved templates", () => {
  it("are named styles, one of them the default at most", async () => {
    const who = await account();
    const first = (await read(await save(who, { name: "  Loud \n one ", style: STYLE, isDefault: true }))).templates[0];
    expect(first).toMatchObject({ name: "Loud one", style: STYLE, isDefault: true });
    const two = (await read(await save(who, { name: "Quiet", style: { zoom: 1 }, isDefault: true }))).templates;
    expect(two.map((one: { isDefault: boolean }) => one.isDefault)).toEqual([false, true]);
    const renamed = (await read(await change(who, first.id, { name: "Louder", isDefault: true }))).templates;
    expect(renamed.map((one: { name: string; isDefault: boolean }) => [one.name, one.isDefault])).toEqual([["Louder", true], ["Quiet", false]]);
    const none = (await read(await change(who, first.id, { isDefault: false }))).templates;
    expect(none.some((one: { isDefault: boolean }) => one.isDefault)).toBe(false);
    expect((await read(await call("DELETE", `/api/templates/${first.id}`, undefined, { cookie: who.cookie }))).templates).toHaveLength(1);
  });

  it("hold only the listed settings", async () => {
    const who = await account();
    for (const body of [
      { name: "x", style: {} },
      { name: "x", style: { words: {} } },
      { name: "x", style: { ending: { logo: { image: "/etc/passwd" } } } },
      { name: "x", style: { captions: { style: "../bold" } } },
      { name: "x" },
      { name: "", style: STYLE },
      { name: "a".repeat(41), style: STYLE },
    ]) {
      expect((await save(who, body)).status, JSON.stringify(body)).toBe(400);
    }
    expect((await read(await templates(who))).templates).toEqual([]);
  });

  it("are at most twenty, also when saved at once", async () => {
    const who = await account();
    const all = await Promise.all(Array.from({ length: 23 }, (_, n) => save(who, { name: `T${n}`, style: STYLE })));
    expect(all.filter((response) => response.status === 409)).toHaveLength(3);
    expect((await read(await templates(who))).templates).toHaveLength(20);
  });

  it("are only their owner's", async () => {
    const who = await account();
    const other = await account();
    const { id } = (await read(await save(who, { name: "Mine", style: STYLE }))).templates[0];
    expect((await read(await templates(other))).templates).toEqual([]);
    expect((await change(other, id, { name: "Theirs", isDefault: true })).status).toBe(404);
    expect((await call("DELETE", `/api/templates/${id}`, undefined, { cookie: other.cookie })).status).toBe(404);
    expect((await read(await templates(who))).templates[0]).toMatchObject({ name: "Mine", isDefault: false });
  });
});

const rect = { x: 0, y: 0, width: 1080, height: 1920 };
const CLIP = {
  version: 2,
  id: "clip-1",
  video: { key: "a-video-1", origin: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", title: "A long talk", duration: 1800, width: 1920, height: 1080, language: "en", transcript: "a-model" },
  kept: [{ start: 100, end: 120 }],
  words: [{ text: "Most", start: 100.1, end: 100.4, confidence: 0.9 }],
  hook: { lines: ["editing by words"], highlight: [2] },
  parts: [{ start: 100, layout: "speaker_focus", crop: { picture: { x: 200, y: 0, width: 608, height: 1080 } } }],
  layout_settings: { speaker_focus: { placement: { picture: rect }, safe_zones: { captions: { x: 60, y: 1433, width: 960, height: 301 } } } },
  captions: { style: "bold", keywords: [], swears: "show" },
  zooms: [{ at: 105, zoom: 1.2 }, { at: 110, zoom: 1 }],
  recipe: { name: "bold", ending: { fade_out: 0.5 } },
  steps: [],
};

let seq = 0;
async function event(job: string, body: object): Promise<void> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  await call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}
/** A finished video of one clip, made now. */
async function made(who: Account): Promise<string> {
  await grant(who.id, 1000);
  const response = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, { cookie: who.cookie });
  const job = (await read(response)).jobId as string;
  await env.FILES.put(`u/${who.id}/j/${job}/video.json`, JSON.stringify({ info: { key: "a-video-1", duration: 1800, width: 1920, height: 1080, fps: 30 }, audio: "audio.m4a" }));
  await env.FILES.put(`u/${who.id}/j/${job}/clips/1.json`, JSON.stringify(CLIP));
  await event(job, { type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 20 } });
  await event(job, { type: "done" });
  return job;
}
const open = async (who: Account, jobId: string) => read(await call("POST", "/api/edits", { jobId, clip: 1 }, { cookie: who.cookie }));
const post = (who: Account, path: string, body: object) => call("POST", path, body, { cookie: who.cookie });

describe("the default template on new videos", () => {
  it("is on their clips as one step that can be undone, as it was when the video was made", async () => {
    const who = await account();
    const before = await made(who);
    const { id } = (await read(await save(who, { name: "Loud", style: STYLE, isDefault: true }))).templates[0];
    const after = await made(who);
    // Changed later: the video already made keeps what it was made with.
    await change(who, id, { style: { captions: { style: "plain" } } });

    const styled = await open(who, after);
    expect(styled).toMatchObject({ rev: 1, canUndo: true });
    expect(styled.doc.captions.style).toBe("big_word");
    expect(styled.doc.ending).toEqual({ fade_out: 1 });
    expect(styled.doc.title).toBeUndefined();
    const undone = await read(await post(who, `/api/edits/${styled.id}/undo`, { rev: 1 }));
    expect(undone.doc.captions.style).toBe("bold");
    expect(undone.doc.title.lines).toEqual(["editing by words"]);

    const plain = await open(who, before);
    expect(plain).toMatchObject({ rev: 0, canUndo: false });
    expect(plain.doc.captions.style).toBe("bold");
  });

  it("is put on by hand as any change is, and leaves a clip it cannot change", async () => {
    const who = await account();
    const clip = await open(who, await made(who));
    const change = stylePatch(clip.doc, { zoom: 1.5, look: { name: "warm" } });
    const applied = await read(await call("PATCH", `/api/edits/${clip.id}`, { rev: 0, patch: change, label: "Template: Close" }, { cookie: who.cookie }));
    expect(applied.doc.look).toEqual({ name: "warm" });
    expect(applied.doc.zooms.z1.keys).toEqual([{ at: 0, scale: 1.5 }]);
    expect(styleOf(applied.doc)).toEqual({ captions: { style: "bold" }, look: { name: "warm" }, zoom: 1.5, ending: { fade_out: 0.5 } });
  });

  it("that changes nothing of a clip makes no step", async () => {
    const who = await account();
    await save(who, { name: "Same", style: { captions: { style: "bold" } }, isDefault: true });
    expect(await open(who, await made(who))).toMatchObject({ rev: 0, canUndo: false });
  });
});

// Security review (SECURITY-REVIEW-brand.md, L1). Fails until fixed.
describe("review: a logo is only a picture", () => {
  it("refuses a JPEG with something after its end, also when that ends like a JPEG", () => {
    const polyglot = new Uint8Array([...jpeg(), ...ascii("<html><script>alert(1)</script></html>"), 0xff, 0xd9]);
    expect(probePicture(polyglot)).toBeNull();
  });
});
