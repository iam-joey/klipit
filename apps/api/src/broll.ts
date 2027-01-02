// B-roll (docs/phase2-editing.md, "B-roll"): stock or own footage laid over a clip.
//
// - A person's own videos are `u/<userId>/broll/<asset>.mp4`, and only those are given to a render.
// - Every stock video we fetch is kept once in `gallery/<sha256>.mp4`, with where it came from and its licence, and is
//   looked for there before a service is asked. Uploads never go there.
// - The engine's job (kind `broll`) finds the moments and the footage; what it brings is a suggestion, which the person
//   accepts. Nothing it says of a file is believed: the files are looked at here.
// - Footage is never offered for download on its own (the services' licences).
import { applyPatch, insertBrollPatch, layout, range, swapBrollPatch, type Asset, type EditDoc, type Overlay, type Patch } from "../../../packages/editdoc/src/index.ts";
import { admit } from "./admission";
import { drawsAll, MOST_SUMMARY, oneLine, suggestionOf, suggestionStatements, type Suggestion } from "./aiedit";
import { audit } from "./audit";
import { randomHex } from "./crypto";
import { change, commit, editorOn, MOST_PATCH_BYTES, OPTIONS, own, stale, stored, type EditRow } from "./edits";
import { now, type Env } from "./env";
import { failureWords } from "./failures";
import { json, notFound, Problem, readJson, text, type Context } from "./http";
import { mayStartJob, queueJob } from "./jobs";
import { ACTIVE, finishJob, GOING } from "./lifecycle";
import { probeVideoFile, type VideoInfo } from "./mp4";
import { brollPrice } from "./pricing";
import { attempt, limit } from "./ratelimit";
import { requireUser } from "./session";
import {
  foundVideo, keptFile, MOST_STOCK_BYTES, plain, plainQuery, previewFile, searchStock, services, stockDownload, stockPage, type StockName, type StockVideo,
} from "./stock";
import { downloadUrl, putUrl } from "./storage";

/** What one account keeps in its library. Footage of a one-shot edit (`unlisted`) is not of it. */
const MOST_KEPT = 100;
const MOST_KEPT_BYTES = 2 * 1024 ** 3;
/** What the gallery holds; full, nothing is added and what it has is still used. */
const MOST_GALLERY_BYTES = 200 * 1024 ** 3;
/** The newest of the gallery the engine's step is given to look in. */
const MOST_GIVEN = 3000;
/** The most inserts one job brings (`crates/engine/src/broll`). */
const MOST_INSERTS = 8;
const UPLOAD_TYPES = ["video/mp4", "video/quicktime"];
const UPLOAD_SECONDS = 15 * 60;
const LICENCES: Record<StockName, string> = { pexels: "Pexels License", pixabay: "Pixabay Content License" };
const MOST_RESULTS = 24;
/** With this many in the gallery, no service is asked. */
const ENOUGH = 12;

export const brollOn = (env: Env): boolean => env.BROLL_ENABLED === "true";

const libraryKey = (userId: string, asset: string) => `u/${userId}/broll/${asset}.mp4`;
const incomingKey = (userId: string, asset: string) => `u/${userId}/broll/incoming-${asset}`;
const galleryKey = (hash: string) => `gallery/${hash}.mp4`;
const video = { httpMetadata: { contentType: "video/mp4" } };

const unusable = () => new Problem(400, "bad_input", "That video cannot be used.", "Use an MP4 or MOV of at most 10 minutes and 80 MB.");
const full = () => new Problem(409, "broll_full", "Your b-roll takes up all the room there is for it.", "Delete some clips.");

/** After `requireUser` or `own`, so that a stranger learns nothing. */
function switchedOn(env: Env): void {
  if (!brollOn(env)) throw new Problem(503, "not_yet", "B-roll is not open yet.");
}

/** The signed-in person, where there is b-roll. */
async function person(context: Context): Promise<string> {
  const user = await requireUser(context);
  editorOn(context.env);
  switchedOn(context.env);
  return user.id;
}

interface Credit {
  source: StockName;
  id: number;
  page: string;
  author: string;
  words: string;
}

interface Held extends Credit, VideoInfo {
  hash: string;
}

interface GalleryRow extends VideoInfo {
  hash: string;
  source: StockName;
  source_id: number;
  page: string;
  author: string;
  words: string;
}

const GALLERY_COLUMNS = "hash, source, source_id, page, author, words, bytes, width, height, duration, fps";
const held = ({ source_id, ...row }: GalleryRow): Held => ({ ...row, id: source_id });

async function inGallery(env: Env, source: string, id: number): Promise<Held | null> {
  const row = await env.DB.prepare(`SELECT ${GALLERY_COLUMNS} FROM gallery WHERE source = ?1 AND source_id = ?2`).bind(source, id).first<GalleryRow>();
  return row ? held(row) : null;
}

async function byHash(env: Env, hash: string): Promise<Held | null> {
  const row = await env.DB.prepare(`SELECT ${GALLERY_COLUMNS} FROM gallery WHERE hash = ?1`).bind(hash).first<GalleryRow>();
  return row ? held(row) : null;
}

/**
 * Keeps the file at `from`, whose SHA-256 is `hash`, in the gallery, once: by its number at the service and by its hash.
 * Null when it is not a video that can be used, is not what the hash says, or there is no room.
 */
async function intoGallery(env: Env, from: string, credit: Credit, hash: string): Promise<Held | null> {
  const there = (await inGallery(env, credit.source, credit.id)) ?? (await byHash(env, hash));
  if (there) return there;
  const info = await probeVideoFile(env, from);
  if (!info || info.bytes > MOST_STOCK_BYTES) return null;
  const object = await env.FILES.get(from);
  if (!object) return null;
  try {
    // The store takes the file only when its bytes have this hash.
    await env.FILES.put(galleryKey(hash), object.body, { ...video, sha256: hash });
  } catch (error) {
    console.warn("a video was not kept in the gallery", (error as Error).name);
    return null;
  }
  await env.DB.prepare(
    `INSERT INTO gallery (${GALLERY_COLUMNS}, licence, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) ON CONFLICT DO NOTHING`,
  )
    .bind(hash, credit.source, credit.id, credit.page, credit.author, credit.words, info.bytes, info.width, info.height, info.duration, info.fps, LICENCES[credit.source], now())
    .run();
  await makeRoom(env, hash);
  return byHash(env, hash);
}

/** A full gallery drops what was taken longest ago (never `newest`), so that it is never full for what comes next. */
async function makeRoom(env: Env, newest: string): Promise<void> {
  const { total } = (await env.DB.prepare("SELECT COALESCE(SUM(bytes), 0) AS total FROM gallery").first<{ total: number }>())!;
  let over = total - MOST_GALLERY_BYTES;
  if (over <= 0) return;
  const { results } = await env.DB.prepare("SELECT hash, bytes FROM gallery WHERE hash <> ?1 ORDER BY COALESCE(used_at, created_at), rowid LIMIT 100")
    .bind(newest)
    .all<{ hash: string; bytes: number }>();
  const gone: string[] = [];
  for (const { hash, bytes } of results) {
    if (over <= 0) break;
    gone.push(hash);
    over -= bytes;
  }
  await env.DB.prepare("DELETE FROM gallery WHERE hash IN (SELECT value FROM json_each(?1))").bind(JSON.stringify(gone)).run();
  await env.FILES.delete(gone.map(galleryKey));
}

const used = (env: Env, hash: string) => env.DB.prepare("UPDATE gallery SET used_at = ?2 WHERE hash = ?1").bind(hash, now()).run();

interface ClipRow extends VideoInfo {
  asset: string;
  source: string;
  page: string;
  author: string;
  words: string;
}

const CLIP_COLUMNS = "asset, source, page, author, words, bytes, width, height, duration, fps";

const readyClip = (env: Env, userId: string, asset: string) =>
  env.DB.prepare(`SELECT ${CLIP_COLUMNS} FROM broll_clips WHERE user_id = ?1 AND asset = ?2 AND status = 'ready'`).bind(userId, asset).first<ClipRow>();

const clipView = async (env: Env, userId: string, row: ClipRow) => ({
  asset: row.asset,
  source: row.source,
  page: row.page,
  author: row.author,
  words: row.words,
  duration: row.duration,
  width: row.width,
  height: row.height,
  previewUrl: await downloadUrl(env, libraryKey(userId, row.asset)),
});

const LIBRARY = "FROM broll_clips WHERE user_id = ?1 AND unlisted = 0";

/** The same as SQL, for the `INSERT` itself, so that requests made together cannot all pass. `?1` is the person. */
const hasRoom = (more: string) =>
  `(SELECT COUNT(*) ${LIBRARY}) < ${MOST_KEPT}
     AND (SELECT COALESCE(SUM(bytes), 0) ${LIBRARY}) + ${more} <= ${MOST_KEPT_BYTES}`;

/** Room for one more of `more` bytes: asked before the work of making one. */
async function room(env: Env, userId: string, more: number): Promise<void> {
  const used = (await env.DB.prepare(`SELECT COUNT(*) AS n, COALESCE(SUM(bytes), 0) AS bytes ${LIBRARY}`)
    .bind(userId)
    .first<{ n: number; bytes: number }>())!;
  if (used.n >= MOST_KEPT || used.bytes + more > MOST_KEPT_BYTES) throw full();
}

/** Copies a gallery video into the person's own, unless it is there. `unlisted`: only for the inserts of a one-shot edit. */
async function keep(env: Env, userId: string, asset: string, from: Held, unlisted = 0): Promise<void> {
  await used(env, from.hash);
  if (await readyClip(env, userId, asset)) {
    // Asked for by the person, it is of their library from now on, and needs room there: looked for inside the statement,
    // like that of a new one.
    const taken = await env.DB.prepare(
      `UPDATE broll_clips SET created_at = ?3, unlisted = MIN(unlisted, ?4) WHERE user_id = ?1 AND asset = ?2 AND (unlisted = 0 OR ?4 = 1 OR (${hasRoom("bytes")}))`,
    )
      .bind(userId, asset, now(), unlisted)
      .run();
    if (!taken.meta.changes) throw full();
    return;
  }
  if (!unlisted) await room(env, userId, from.bytes);
  const object = await env.FILES.get(galleryKey(from.hash));
  if (!object) throw new Problem(410, "broll_gone", "That footage is not there any more.", "Search again.");
  await env.FILES.put(libraryKey(userId, asset), object.body, video);
  const kept = await env.DB.prepare(
    `INSERT INTO broll_clips (user_id, status, ${CLIP_COLUMNS}, created_at, unlisted) SELECT ?1, 'ready', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13
     WHERE ?13 = 1 OR (${hasRoom("?7")}) ON CONFLICT(user_id, asset) DO NOTHING`,
  )
    .bind(userId, asset, from.source, from.page, from.author, from.words, from.bytes, from.width, from.height, from.duration, from.fps, now(), unlisted)
    .run();
  // Nothing written: another request made the same one, or took the last of the room.
  if (!kept.meta.changes && !(await readyClip(env, userId, asset))) {
    await env.FILES.delete(libraryKey(userId, asset));
    throw full();
  }
}

const spec = (info: { width: number; height: number; duration: number; fps: number }): Asset => ({
  kind: "video",
  width: info.width,
  height: info.height,
  duration: info.duration,
  fps: info.fps,
});

/** The stored file of each asset the document's overlays show, of this person's: b-roll and the brand logo. */
export async function assetKeys(env: Env, userId: string, doc: EditDoc): Promise<Record<string, string>> {
  const shown = new Set(Object.values(doc.overlays ?? {}).map((overlay) => overlay.asset));
  const keys: Record<string, string> = {};
  const broll = [...shown].filter((asset) => asset.startsWith("broll_"));
  if (broll.length) {
    const { results } = await env.DB.prepare(
      "SELECT asset FROM broll_clips WHERE user_id = ?1 AND status = 'ready' AND asset IN (SELECT value FROM json_each(?2))",
    )
      .bind(userId, JSON.stringify(broll))
      .all<{ asset: string }>();
    for (const { asset } of results) keys[asset] = libraryKey(userId, asset);
  }
  if (shown.has("brand_logo")) {
    const kit = await env.DB.prepare("SELECT logo_key FROM brand_kits WHERE user_id = ?1").bind(userId).first<{ logo_key: string | null }>();
    if (kit?.logo_key) keys.brand_logo = kit.logo_key;
  }
  return keys;
}

/** Who made each stock video the document's overlays show: shown where the inserts are listed (docs/integrations/broll.md). */
export async function assetCredits(env: Env, userId: string, doc: EditDoc): Promise<Record<string, Pick<ClipRow, "source" | "page" | "author">>> {
  const shown = [...new Set(Object.values(doc.overlays ?? {}).map((overlay) => overlay.asset))];
  const { results } = await env.DB.prepare(
    "SELECT asset, source, page, author FROM broll_clips WHERE user_id = ?1 AND status = 'ready' AND source <> 'upload' AND asset IN (SELECT value FROM json_each(?2))",
  )
    .bind(userId, JSON.stringify(shown))
    .all<Pick<ClipRow, "asset" | "source" | "page" | "author">>();
  return Object.fromEntries(results.map(({ asset, ...credit }) => [asset, credit]));
}

// Search, and a person's own videos.

const previewPath = (env: Env, video: StockVideo, query: string) =>
  `${env.API_URL.replace(/\/$/, "")}/api/broll/preview/${video.source}/${video.id}?q=${encodeURIComponent(query)}`;

/** `GET /api/broll/search?q=` → `{results}`: our gallery first, then the services. */
export async function searchBroll(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, url } = context;
  await limit(env.DB, `broll:search:${userId}`, 120, 60 * 60);
  const query = plainQuery(url.searchParams.get("q") ?? "");
  if (!query) return json({ results: [], services: services(env) });
  const words = query.split(" ");
  const { results: rows } = await env.DB.prepare(
    `SELECT ${GALLERY_COLUMNS} FROM gallery WHERE ${words.map((_, at) => `instr(lower(words), ?${at + 1}) > 0`).join(" OR ")} ORDER BY created_at DESC LIMIT 200`,
  )
    .bind(...words)
    .all<GalleryRow>();
  const said = (row: GalleryRow) => {
    const all = new Set(row.words.toLowerCase().split(/[^\p{L}\p{N}]+/u));
    return words.filter((word) => all.has(word)).length;
  };
  const gallery = rows
    .map((row) => ({ row, score: said(row) }))
    .filter(({ score }) => score > 0)
    .sort((a, b) => b.score - a.score)
    .slice(0, MOST_RESULTS)
    .map(({ row }) => held(row));
  const results: object[] = await Promise.all(
    gallery.map(async ({ source, id, hash, page, author, words, duration, width, height }) => ({
      source, id, hash, page, author, words, duration, width, height, previewUrl: await downloadUrl(env, galleryKey(hash)),
    })),
  );
  if (gallery.length < ENOUGH) {
    const have = new Set(gallery.map((one) => `${one.source} ${one.id}`));
    for (const found of await searchStock(env, query)) {
      const size = keptFile(found);
      if (results.length >= MOST_RESULTS || !size || !previewFile(found) || have.has(`${found.source} ${found.id}`)) continue;
      const { source, id, page, author, duration } = found;
      results.push({ source, id, page, author, words: found.words, duration, width: size.width, height: size.height, previewUrl: previewPath(env, found, query) });
    }
  }
  return json({ results, services: services(env) });
}

/** `GET /api/broll/preview/:source/:id?q=`: a found video's smallest size, through us: the browser asks no stock service. */
export async function previewStock(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, url, params } = context;
  await limit(env.DB, `broll:preview:${userId}`, 600, 60 * 60);
  const found = await foundVideo(env, params.source!, plainQuery(url.searchParams.get("q") ?? "") ?? "", Number(params.id));
  const size = found && previewFile(found);
  if (!size) throw notFound();
  // Safari plays a video only from a server that gives parts of it.
  const asked = context.request.headers.get("range") ?? "";
  const file = await stockDownload(size.url, /^bytes=\d{1,10}-\d{0,10}$/.test(asked) ? asked : undefined);
  if (!file) throw new Problem(502, "service_down", "That preview cannot be had right now.", "Try again.");
  return new Response(file.body, {
    status: file.range ? 206 : 200,
    headers: {
      "accept-ranges": "bytes",
      ...(file.range && { "content-range": file.range }),
      "content-type": "video/mp4",
      "content-length": String(file.length),
      "cache-control": "private, max-age=3600",
      "x-content-type-options": "nosniff",
      "cross-origin-resource-policy": "same-site",
    },
  });
}

/** `GET /api/broll/clips` → `{clips}`: the person's own, the newest first. */
export async function listClips(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env } = context;
  const { results } = await env.DB.prepare(`SELECT ${CLIP_COLUMNS} FROM broll_clips WHERE user_id = ?1 AND status = 'ready' AND unlisted = 0 ORDER BY created_at DESC LIMIT ${MOST_KEPT}`)
    .bind(userId)
    .all<ClipRow>();
  return json({ clips: await Promise.all(results.map((row) => clipView(env, userId, row))) });
}

/** Remembers a place that is written to, for the sweep. */
const linked = (env: Env, userId: string, key: string) =>
  env.DB.prepare("INSERT OR REPLACE INTO upload_links (key, user_id, created_at) VALUES (?1, ?2, ?3)").bind(key, userId, now()).run();

/** A found video, fetched into the gallery. */
async function fetched(env: Env, userId: string, found: StockVideo): Promise<Held> {
  const size = keptFile(found);
  const file = size && (await stockDownload(size.url));
  const gone = new Problem(502, "service_down", "That video cannot be had right now.", "Try another.");
  if (!file) throw gone;
  // (Noted, in case this request is cut off before it takes the file away.)
  const temp = incomingKey(userId, randomHex(8));
  await linked(env, userId, temp);
  try {
    const fixed = new FixedLengthStream(file.length);
    const piped = file.body.pipeTo(fixed.writable);
    await Promise.all([env.FILES.put(temp, fixed.readable), piped]);
    const digest = new crypto.DigestStream("SHA-256");
    await (await env.FILES.get(temp))!.body.pipeTo(digest);
    const hash = [...new Uint8Array(await digest.digest)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
    const { source, id, page, author, words } = found;
    const row = await intoGallery(env, temp, { source, id, page, author, words }, hash);
    if (!row) throw unusable();
    return row;
  } catch (error) {
    if (error instanceof Problem) throw error;
    console.warn("a stock video could not be kept", (error as Error).name);
    throw gone;
  } finally {
    await env.FILES.delete(temp);
    await env.DB.prepare("DELETE FROM upload_links WHERE key = ?1").bind(temp).run();
  }
}

/** `POST /api/broll/clips {hash}` (from the gallery) or `{source, id, q}` (a search's result) → the person's clip. */
export async function addClip(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request } = context;
  const body = await readJson(request);
  await limit(env.DB, `broll:add:hour:${userId}`, 60, 60 * 60);
  await limit(env.DB, `broll:add:day:${userId}`, 200, 24 * 60 * 60);
  let row: Held | null;
  if (typeof body.hash === "string") {
    row = await byHash(env, body.hash);
    if (!row) throw notFound();
  } else {
    const id = typeof body.id === "number" && Number.isSafeInteger(body.id) ? body.id : -1;
    const found = await foundVideo(env, text(body.source), plainQuery(text(body.q)) ?? "", id);
    if (!found) throw new Problem(410, "broll_gone", "That result is no longer there.", "Search again.");
    row = await inGallery(env, found.source, found.id);
    if (!row) {
      await room(env, userId, 0);
      row = await fetched(env, userId, found);
    }
  }
  const asset = `broll_${row.source}_${row.id}`;
  await keep(env, userId, asset, row);
  return json(await clipView(env, userId, (await readyClip(env, userId, asset))!));
}

/** `POST /api/broll/upload {type, size}` → `{asset, url, headers}`: where to PUT the file, then `.../complete`. */
export async function uploadClip(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request } = context;
  const body = await readJson(request);
  const type = text(body.type);
  const size = body.size;
  if (!UPLOAD_TYPES.includes(type) || typeof size !== "number" || !Number.isInteger(size) || size <= 0 || size > MOST_STOCK_BYTES) throw unusable();
  if ((await attempt(env.DB, `broll:upload:${userId}`, 20, 24 * 60 * 60)) === null) {
    throw new Problem(429, "busy", "You have uploaded many videos today.", "Try again tomorrow.");
  }
  const asset = `broll_up_${randomHex(8)}`;
  const announced = await env.DB.prepare(
    `INSERT INTO broll_clips (user_id, asset, status, source, bytes, created_at) SELECT ?1, ?2, 'pending', 'upload', ?3, ?4 WHERE ${hasRoom("?3")}`,
  )
    .bind(userId, asset, size, now())
    .run();
  if (!announced.meta.changes) throw full();
  const key = incomingKey(userId, asset);
  await linked(env, userId, key);
  return json({ asset, url: await putUrl(env, key, type, size, UPLOAD_SECONDS), headers: { "content-type": type } });
}

const uploaded = (asset: string) => /^broll_up_[0-9a-f]{16}$/.test(asset);

/** `POST /api/broll/upload/:asset/complete`: looks at what arrived and keeps it, or throws it away. */
export async function completeClip(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, params } = context;
  const asset = params.asset!;
  const row = uploaded(asset)
    ? await env.DB.prepare("SELECT bytes FROM broll_clips WHERE user_id = ?1 AND asset = ?2 AND status = 'pending'").bind(userId, asset).first<{ bytes: number }>()
    : null;
  const object = row && (await env.FILES.get(incomingKey(userId, asset)));
  if (!row || !object) throw new Problem(400, "upload_incomplete", "The upload is not complete.", "Upload the video again.");
  const discard = async () => {
    await env.FILES.delete([incomingKey(userId, asset), libraryKey(userId, asset)]);
    await env.DB.prepare("DELETE FROM broll_clips WHERE user_id = ?1 AND asset = ?2").bind(userId, asset).run();
  };
  if (object.size !== row.bytes) {
    await object.body.cancel();
    await discard();
    throw unusable();
  }
  // Copied first and looked at after: the upload's place can be written to again by its link.
  await env.FILES.put(libraryKey(userId, asset), object.body, video);
  const info = await probeVideoFile(env, libraryKey(userId, asset));
  if (!info || info.bytes !== row.bytes) {
    await discard();
    throw unusable();
  }
  await env.DB.prepare("UPDATE broll_clips SET status = 'ready', width = ?3, height = ?4, duration = ?5, fps = ?6 WHERE user_id = ?1 AND asset = ?2")
    .bind(userId, asset, info.width, info.height, info.duration, info.fps)
    .run();
  await env.FILES.delete(incomingKey(userId, asset));
  return json(await clipView(env, userId, (await readyClip(env, userId, asset))!));
}

/** `DELETE /api/broll/clips/:asset`. An edit that shows it can no longer be exported until it is taken off. */
export async function removeClip(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, params } = context;
  const asset = params.asset!;
  const gone = await env.DB.prepare("DELETE FROM broll_clips WHERE user_id = ?1 AND asset = ?2").bind(userId, asset).run();
  if (!gone.meta.changes) throw notFound();
  await env.FILES.delete([libraryKey(userId, asset), incomingKey(userId, asset)]);
  return json({ ok: true });
}

// With "Edit my video" (jobs.ts), in the same go as the cutting.

/** The newest of our gallery, which the `broll` step looks in first, under a job's `prefix`; returns the key. */
export async function putGallery(env: Env, prefix: string): Promise<string> {
  const { results } = await env.DB.prepare(`SELECT ${GALLERY_COLUMNS} FROM gallery ORDER BY created_at DESC LIMIT ${MOST_GIVEN}`).all<GalleryRow>();
  const key = `${prefix}gallery.json`;
  await env.FILES.put(key, JSON.stringify(results.map(held).map(({ bytes: _, ...one }) => one)));
  return key;
}

/** How often b-roll may be looked for: in the editor, and with a one-shot edit. */
export const findLimit = async (env: Env, userId: string) => {
  await limit(env.DB, `broll:hour:${userId}`, 10, 60 * 60);
  await limit(env.DB, `broll:day:${userId}`, 30, 24 * 60 * 60);
};

/**
 * The document of a whole recording made with b-roll, its footage made the person's own like that of any insert, though
 * not of their library: what the `broll` step brought goes into the gallery and is copied for them. Every insert stays:
 * the video was made with them. One whose video could not be kept has no file, and the editor offers to change it.
 */
export async function keepInserts(env: Env, userId: string, jobId: string, doc: EditDoc): Promise<EditDoc> {
  const stockAssets = Object.keys(doc.assets).filter((asset) => asset.startsWith("broll_"));
  if (!stockAssets.length) return doc;
  const prefix = `u/${userId}/j/${jobId}/`;
  const clips = (await stored(env, `${prefix}patch.json`, 2 * MOST_PATCH_BYTES))?.clips;
  const told = Array.isArray(clips) ? (clips as unknown[]).slice(0, MOST_INSERTS) : [];
  const assets = { ...doc.assets };
  for (const asset of stockAssets) {
    try {
      let row = await readyClip(env, userId, asset);
      const one = row ? undefined : told.find((clip) => record(clip).asset === asset);
      const found = one === undefined ? null : await brought(env, prefix, one);
      if (found) {
        await keep(env, userId, asset, found.row, 1);
        row = await readyClip(env, userId, asset);
      }
      if (row) assets[asset] = spec(row);
    } catch (error) {
      console.warn("a b-roll video was not kept", (error as Error).name);
    }
  }
  return { ...doc, assets };
}

// In an edit.

/**
 * `POST /api/edits/:id/inserts {rev, asset, at, corner?}` puts one of the person's clips in at `at` seconds of the
 * video; with `{overlay}` in place of `at` it swaps the footage of that insert. Taking one off is a PATCH.
 */
export async function insertBroll(context: Context): Promise<Response> {
  const { userId, edit, body, doc } = await change(context);
  switchedOn(context.env);
  const { env } = context;
  const asset = text(body.asset);
  const row = await readyClip(env, userId, asset);
  if (!row) throw notFound();
  const footage = spec(row);
  let patch: Patch | null = null;
  const overlay = typeof body.overlay === "string" ? body.overlay : null;
  if (overlay) {
    const there = Object.hasOwn(doc.overlays ?? {}, overlay) ? doc.overlays![overlay]! : null;
    const on = there && range(layout(doc, { frames: false }), there.from, there.to);
    if (on) patch = swapBrollPatch(doc, overlay, asset, footage, on.end - on.start);
  } else if (typeof body.at === "number" && Number.isFinite(body.at)) {
    patch = insertBrollPatch(doc, asset, footage, body.at, { corner: body.corner === true });
  }
  if (!patch) throw new Problem(422, "no_room", "That video does not fit there.", "Choose another moment, or a longer video.");
  return commit(env, userId, edit, doc, patch, "person", overlay ? "B-roll swapped" : "B-roll added");
}

/** What a broll job's `source_json.broll` says. */
interface Finding {
  id: string;
  rev: number;
  from: string;
  clip: number;
  /** How long the clip is, for the engine's `maxSeconds`. */
  seconds: number;
}

/** `POST /api/edits/:id/broll {rev}` → `{jobId, credits, rev}`: has the engine find moments and footage. */
export async function findBroll(context: Context): Promise<Response> {
  const { userId, edit, doc } = await change(context);
  switchedOn(context.env);
  const { env, ctx } = context;
  // Asked again while it is working: the same job.
  const going = () =>
    env.DB.prepare(`SELECT id, source_json FROM jobs WHERE user_id = ?1 AND kind = 'broll' AND status IN ${ACTIVE}`).bind(userId).first<{ id: string; source_json: string }>();
  const same = (job: { id: string; source_json: string } | null) => {
    if (!job) return null;
    const { broll } = JSON.parse(job.source_json) as { broll: Finding };
    if (broll.id !== edit.id || broll.rev !== edit.rev) throw new Problem(429, "busy", "B-roll is still being found for another clip.", "Wait for it to finish.");
    return json({ jobId: job.id, credits: 0, rev: edit.rev });
  };
  const already = same(await going());
  if (already) return already;

  await mayStartJob(env, userId, "broll");
  const from = await env.DB.prepare("SELECT source_json, options_json FROM jobs WHERE id = ?1 AND user_id = ?2")
    .bind(edit.job_id, userId)
    .first<{ source_json: string; options_json: string }>();
  if (!from) throw notFound();
  const { credits, runSeconds } = brollPrice(env);
  await findLimit(env, userId);

  const id = randomHex(16);
  const prefix = `u/${userId}/j/${id}/`;
  // There before the job is, so that no engine can be started without them. They hold no key, link or account.
  await env.FILES.put(`${prefix}edit.json`, edit.doc_json);
  await putGallery(env, prefix);
  const language = text(((await stored(env, `u/${userId}/j/${edit.job_id}/clips/${edit.clip}.json`))?.video as Record<string, unknown> | undefined)?.language).slice(0, 10);
  const seconds = Math.ceil(layout(doc, { frames: false }).duration) + 1;
  const broll: Finding = { id: edit.id, rev: edit.rev, from: edit.job_id, clip: edit.clip, seconds };
  const options = { ...(JSON.parse(from.options_json) as object), ...(language && { language }) };
  let queued = false;
  try {
    queued = await queueJob(env, userId, { id, kind: "broll", source: { ...(JSON.parse(from.source_json) as object), broll }, options, credits, runSeconds });
  } finally {
    if (!queued) await env.FILES.delete([`${prefix}edit.json`, `${prefix}gallery.json`]);
  }
  // Another request got there first.
  if (!queued) {
    const other = same(await going());
    if (other) return other;
    throw new Problem(429, "busy", "B-roll has just been found.", "Try again.");
  }
  await audit(env, "broll_find", userId);
  ctx.waitUntil(admit(env));
  return json({ jobId: id, credits, rev: edit.rev });
}

/** The caller's b-roll job of this edit; 404 for any other. */
async function asked(context: Context) {
  const { userId, edit } = await own(context);
  switchedOn(context.env);
  const job = await context.env.DB.prepare(
    "SELECT id, status, source_json, error_json FROM jobs WHERE id = ?1 AND user_id = ?2 AND kind = 'broll' AND json_extract(source_json, '$.broll.id') = ?3",
  )
    .bind(context.params.jobId!, userId, edit.id)
    .first<{ id: string; status: string; source_json: string; error_json: string | null }>();
  if (!job) throw notFound();
  return { userId, edit, job, broll: (JSON.parse(job.source_json) as { broll: Finding }).broll };
}

/** `GET /api/edits/:id/broll/:jobId` → `{status: "working" | "ready" | "failed", rev, summary?, clips?, error?}` */
export async function getBroll(context: Context): Promise<Response> {
  const { edit, job, broll } = await asked(context);
  const { env } = context;
  const answer = (status: "working" | "ready" | "failed", more: object = {}) => json({ jobId: job.id, status, rev: broll.rev, ...more });
  if (GOING.includes(job.status)) return answer("working");
  if (job.status === "done") {
    const suggestion = suggestionOf(edit);
    if (suggestion?.jobId === job.id && suggestion.rev === edit.rev) {
      const clips = await Promise.all(
        (suggestion.clips ?? []).map(async ({ hash, asset, source, page, author }) => ({ asset, source, page, author, previewUrl: await downloadUrl(env, galleryKey(hash)) })),
      );
      return answer("ready", { summary: suggestion.summary, clips });
    }
    const error =
      edit.rev === broll.rev
        ? { code: "gone", message: "That suggestion is not there any more.", fix: "Find it again." }
        : { code: "stale_edit", message: "The clip changed while the footage was looked for.", fix: "Find it again." };
    return answer("failed", { error });
  }
  const { code } = job.status === "cancelled" ? { code: "cancelled" } : failureWords(text((JSON.parse(job.error_json ?? "{}") as { code?: unknown }).code));
  const message = job.status === "cancelled" ? "That request was cancelled." : "No b-roll could be found for this clip.";
  return answer("failed", { error: { code, message, fix: "Try again later, or add your own." } });
}

/** `DELETE /api/edits/:id/broll/:jobId`: discard the suggestion, or stop the job that would make it. */
export async function discardBroll(context: Context): Promise<Response> {
  const { edit, job } = await asked(context);
  const { env, ctx } = context;
  if (GOING.includes(job.status) && (await finishJob(env, job.id, "cancelled"))) ctx.waitUntil(admit(env));
  await env.DB.prepare("UPDATE edits SET suggestion_json = NULL WHERE id = ?1 AND json_extract(suggestion_json, '$.jobId') = ?2").bind(edit.id, job.id).run();
  return json({ ok: true });
}

/** `POST /api/edits/:id/broll/:jobId/accept {rev}`: the suggested footage becomes the person's, and the edit shows it. */
export async function acceptBroll(context: Context): Promise<Response> {
  const { job } = await asked(context);
  const { userId, edit, doc } = await change(context);
  const { env } = context;
  const suggestion = suggestionOf(edit);
  if (suggestion?.jobId !== job.id || suggestion.rev !== edit.rev) throw stale(edit.rev);
  for (const clip of suggestion.clips ?? []) {
    const row = await byHash(env, clip.hash);
    if (!row) throw new Problem(410, "broll_gone", "That footage is not there any more.", "Find it again.");
    await keep(env, userId, clip.asset, row);
  }
  return commit(env, userId, edit, doc, suggestion.patch, "ai", "B-roll");
}

// The end of the job.

/** A broll job's files (the document and gallery it read, the patch and videos it wrote) are of no use once it has ended. */
export async function dropBrollFiles(env: Env, job: { id: string; user_id: string }): Promise<void> {
  const slots = Array.from({ length: MOST_INSERTS }, (_, at) => `broll/slot-${at + 1}.mp4`);
  await env.FILES.delete(["edit.json", "gallery.json", "patch.json", ...slots].map((name) => `u/${job.user_id}/j/${job.id}/${name}`));
}

const record = (value: unknown): Record<string, unknown> => (typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : {});

/** One video the step brought, kept in the gallery; null when what it says of it does not hold. */
async function brought(env: Env, prefix: string, told: unknown) {
  const { source, id, asset, hash, slot, page, author, words } = record(told);
  if ((source !== "pexels" && source !== "pixabay") || typeof id !== "number" || !Number.isSafeInteger(id) || id < 0) return null;
  if (asset !== `broll_${source}_${id}` || typeof hash !== "string" || !/^[0-9a-f]{64}$/.test(hash)) return null;
  let row = await inGallery(env, source, id);
  if (!row && typeof slot === "number" && Number.isInteger(slot) && slot >= 1 && slot <= MOST_INSERTS) {
    const credit = { source, id, page: stockPage(page, source), author: plain(author, 80), words: plain(words, 300) } satisfies Credit;
    row = await intoGallery(env, `${prefix}broll/slot-${slot}.mp4`, credit, hash);
  }
  // (Just suggested: not the next to be dropped.)
  if (row) await used(env, row.hash);
  return row ? { asset, row } : null;
}

/**
 * The end of a broll job: what it brought goes into the gallery, and the statements keep the change as a suggestion, to
 * run in the batch that ends the job and before it ends. Null when nothing there can be used.
 */
export async function keepBroll(env: Env, job: { id: string; user_id: string; source_json: string }): Promise<D1PreparedStatement[] | null> {
  const prefix = `u/${job.user_id}/j/${job.id}/`;
  const made = record(await stored(env, `${prefix}patch.json`, 2 * MOST_PATCH_BYTES));
  if (typeof made.summary !== "string" || !Array.isArray(made.clips)) return null;
  const clips = new Map<string, Held>();
  for (const found of await Promise.all((made.clips as unknown[]).slice(0, MOST_INSERTS).map((told) => brought(env, prefix, told)))) {
    if (found) clips.set(found.asset, found.row);
  }
  const { broll } = JSON.parse(job.source_json) as { broll: Finding };
  const edit = await env.DB.prepare("SELECT id, job_id, clip, rev, doc_json FROM edits WHERE id = ?1 AND user_id = ?2").bind(broll.id, job.user_id).first<EditRow>();
  // Changed or thrown away meanwhile: the footage is in the gallery, and there is nothing to keep the change for.
  if (!edit || edit.rev !== broll.rev) return [];
  const doc = JSON.parse(edit.doc_json) as EditDoc;

  // Only new overlays of the footage it brought, silent and over the whole frame: the step says no more than where.
  const overlays: Record<string, Overlay> = {};
  const assets: Record<string, Asset> = {};
  const shown: NonNullable<Suggestion["clips"]> = [];
  for (const [id, value] of Object.entries(record(record(made.patch).overlays)).slice(0, MOST_INSERTS)) {
    const { asset, from, to } = record(value);
    const row = typeof asset === "string" ? clips.get(asset) : undefined;
    if (!row || typeof asset !== "string" || Object.hasOwn(doc.overlays ?? {}, id)) continue;
    overlays[id] = { asset, from: from as Overlay["from"], to: to as Overlay["to"], in: 0, fit: "cover", volume: 0 };
    assets[asset] = spec(row);
    if (!shown.some((one) => one.asset === asset)) shown.push({ asset, source: row.source, id: row.id, page: row.page, author: row.author, hash: row.hash });
  }
  const count = Object.keys(overlays).length;
  // It brought footage and none of it holds: the job failed.
  if (!count && (made.clips as unknown[]).length) return null;
  const patch: Patch = count ? { assets, overlays } : {};
  if (count) {
    const applied = applyPatch(doc, patch, OPTIONS);
    // Each is over words the video still has.
    if (!applied.ok || !Object.values(overlays).every(({ from, to }) => range(layout(applied.doc, { frames: false }), from, to))) return null;
    if (!(await drawsAll(env, job.user_id, edit, doc, applied.doc, (asset) => Object.hasOwn(assets, asset)))) return null;
  }
  const summary = count ? `Found ${count} b-roll ${count === 1 ? "insert" : "inserts"}.` : [...oneLine(made.summary)].slice(0, MOST_SUMMARY).join("");
  return suggestionStatements(env, job, edit.id, { jobId: job.id, rev: broll.rev, patch, summary, clips: shown });
}

// The cron.

/**
 * Stock searches go after a day, uploads never finished and whatever an upload link wrote too, and a person's clips after 30
 * days unless an edit shows them.
 */
export async function sweepBroll(env: Env): Promise<void> {
  const day = now() - 24 * 60 * 60;
  await env.DB.prepare("DELETE FROM stock_searches WHERE at <= ?1").bind(day).run();
  const { results: links } = await env.DB.prepare("SELECT key FROM upload_links WHERE created_at < ?1 LIMIT 500").bind(day).all<{ key: string }>();
  if (links.length) {
    const keys = links.map((link) => link.key);
    await env.FILES.delete(keys);
    await env.DB.prepare("DELETE FROM upload_links WHERE key IN (SELECT value FROM json_each(?1))").bind(JSON.stringify(keys)).run();
  }
  const { results } = await env.DB.prepare(
    `SELECT user_id, asset FROM broll_clips c WHERE (status = 'pending' AND created_at < ?1)
       OR (status = 'ready' AND created_at < ?2 AND NOT EXISTS (SELECT 1 FROM edits e WHERE e.user_id = c.user_id AND instr(e.doc_json, '"' || c.asset || '"') > 0))
     LIMIT 100`,
  )
    .bind(day, now() - 30 * 24 * 60 * 60)
    .all<{ user_id: string; asset: string }>();
  for (const { user_id, asset } of results) {
    await env.FILES.delete([libraryKey(user_id, asset), incomingKey(user_id, asset)]);
    await env.DB.prepare("DELETE FROM broll_clips WHERE user_id = ?1 AND asset = ?2").bind(user_id, asset).run();
  }
}
