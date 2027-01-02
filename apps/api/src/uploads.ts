// Uploads go from the browser straight to R2 in parts. The Worker starts and completes them, signs one link per part,
// and checks what arrived before a job may use it.
import { needsCredits } from "./credits";
import { randomHex } from "./crypto";
import { limits, now, type Env } from "./env";
import { failureProblem } from "./failures";
import { badInput, json, notFound, Problem, readJson, text, type Context } from "./http";
import { uploadSeconds } from "./probe";
import { attempt } from "./ratelimit";
import { requireUser } from "./session";
import { partUrl } from "./storage";
import { scrub } from "./scrub";

const PART_BYTES = 16 * 1024 * 1024;
const MAX_UNFINISHED_BYTES = 10 * 1024 ** 3;
const UPLOADS_A_DAY = 20;
/** Files that are one of several to be joined are counted by themselves: a talk recorded in takes is many files. */
const TAKES_A_DAY = 60;
/** All a person's uploads that are still kept, finished or not. */
const MAX_STORED_BYTES = 20 * 1024 ** 3;

const TYPES: Record<string, string[]> = {
  "video/mp4": ["mp4", "m4v"],
  "video/x-m4v": ["m4v", "mp4"],
  "video/quicktime": ["mov"],
  "video/webm": ["webm"],
  "video/x-matroska": ["mkv"],
};

interface Upload {
  id: string;
  key: string;
  r2_upload_id: string;
  size: number;
  part_size: number;
  status: "pending" | "complete";
  /** One of several files to be joined, or uploaded where more can be added (`createUpload`). */
  take?: number;
}

/** The file's name as it is kept: no folders, only plain characters, at most 100. */
export function cleanName(name: string): string {
  const base = name.split(/[/\\]/).pop()!;
  const plain = base.replace(/[^A-Za-z0-9._-]+/g, "-").replace(/\.{2,}/g, ".");
  const extension = /\.[A-Za-z0-9]{1,10}$/.exec(plain)?.[0] ?? "";
  // (A name in another script leaves only hyphens: that is no name, and "video" is better than its ending alone.)
  const stem = plain.slice(0, plain.length - extension.length).replace(/^[.-]+/, "");
  return (stem.slice(0, 100 - extension.length) || "video") + extension;
}

/** MP4 and MOV say `ftyp` after four bytes; WebM and MKV begin with the EBML mark. Anything else is not taken. */
export function looksLikeVideo(head: Uint8Array): boolean {
  const ftyp = String.fromCharCode(...head.subarray(4, 8)) === "ftyp";
  return ftyp || [0x1a, 0x45, 0xdf, 0xa3].every((byte, at) => head[at] === byte);
}

const partCount = (upload: Pick<Upload, "size" | "part_size">) => Math.ceil(upload.size / upload.part_size);

async function plan(env: Env, upload: Upload) {
  const count = partCount(upload);
  const seconds = limits(env).uploadUrlSeconds;
  const parts = await Promise.all(
    Array.from({ length: count }, async (_, at) => {
      const length = at + 1 < count ? upload.part_size : upload.size - upload.part_size * (count - 1);
      return { n: at + 1, url: await partUrl(env, upload.key, upload.r2_upload_id, at + 1, length, seconds) };
    }),
  );
  return { uploadId: upload.id, key: upload.key, partSize: upload.part_size, parts };
}

/** The upload of this person, or 404: somebody else's looks the same as none. */
async function own(env: Env, userId: string, id: string): Promise<Upload> {
  const upload = await env.DB.prepare("SELECT id, key, r2_upload_id, size, part_size, status, take FROM uploads WHERE id = ?1 AND user_id = ?2")
    .bind(id, userId)
    .first<Upload>();
  if (!upload) throw notFound();
  return upload;
}

/**
 * `POST /api/uploads {name,size,type,take?,silentOk?}` → `{uploadId,key,partSize,parts:[{n,url}]}`. `take`: one of several files
 * to be joined, which have a daily allowance of their own. `silentOk`: uploaded where more files can be added, so one with no
 * sound is kept (by itself no job takes it).
 */
export async function createUpload(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request } = context;
  const form = await readJson(request);
  const name = text(form.name);
  const type = text(form.type);
  const size = form.size;
  const extension = name.slice(name.lastIndexOf(".") + 1).toLowerCase();
  if (!name || !Object.hasOwn(TYPES, type) || !TYPES[type]!.includes(extension)) throw badInput("That is not a video Clipkit can read.", "Choose an MP4, MOV, WebM or MKV file.");
  if (typeof size !== "number" || !Number.isInteger(size) || size <= 0) throw badInput("The file's size is not right.");
  if (size > limits(env).maxUploadBytes) {
    throw new Problem(413, "bad_input", "That video is too big.", "Make it smaller, or paste its YouTube link instead.");
  }
  await needsCredits(env, user.id);
  const take = form.take === true;
  if ((await attempt(env.DB, `${take ? "takes" : "uploads"}:${user.id}`, take ? TAKES_A_DAY : UPLOADS_A_DAY, 24 * 60 * 60)) === null) {
    throw new Problem(429, "busy", "You have started many uploads today.", "Try again tomorrow.");
  }

  const id = randomHex(16);
  // Not the file's name in the key: for clips the engine titles an upload after its key, and that title goes to the AI services. Only "Edit my video"
  // is told the name (admission.ts), whose cutting is told nothing about the video: that keeps the privacy page's word that file names are not sent.
  const key = `u/${user.id}/uploads/${id}/video.${extension}`;
  const partSize = Math.max(PART_BYTES, Math.ceil(size / 10_000 / 1024 ** 2) * 1024 ** 2);
  const multipart = await env.FILES.createMultipartUpload(key, { httpMetadata: { contentType: type } });
  const added = await env.DB.prepare(
    `INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at, take)
     SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', ?9, ?12
     WHERE (SELECT COALESCE(SUM(size), 0) FROM uploads WHERE user_id = ?2 AND status = 'pending') + ?6 <= ?10
       AND (SELECT COALESCE(SUM(size), 0) FROM uploads WHERE user_id = ?2) + ?6 <= ?11`,
  )
    .bind(id, user.id, key, multipart.uploadId, cleanName(name), size, type, partSize, now(), MAX_UNFINISHED_BYTES, MAX_STORED_BYTES, take || form.silentOk === true ? 1 : 0)
    .run();
  if (!added.meta.changes) {
    await multipart.abort();
    throw new Problem(429, "busy", "Your uploads take up too much space.", "Finish, cancel or delete one first.");
  }
  return json(await plan(env, { id, key, r2_upload_id: multipart.uploadId, size, part_size: partSize, status: "pending" }));
}

/** `GET /api/uploads/:id`: fresh part links, to go on with an upload whose links ran out. */
export async function getUpload(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const upload = await own(context.env, user.id, context.params.id!);
  if (upload.status !== "pending") throw new Problem(409, "bad_input", "That upload is already finished.");
  return json(await plan(context.env, upload));
}

/** `POST /api/uploads/:id/complete {parts:[{n,etag}]}` */
export async function completeUpload(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request } = context;
  const upload = await own(env, user.id, context.params.id!);
  const done = () => json({ uploadId: upload.id, key: upload.key, size: upload.size });
  if (upload.status === "complete") return done();

  const incomplete = new Problem(400, "upload_incomplete", "The upload is not complete.", "Upload the file again.");
  const sent = (await readJson(request)).parts;
  if (!Array.isArray(sent) || sent.length !== partCount(upload)) throw incomplete;
  const parts = new Map<number, string>();
  for (const part of sent as { n?: unknown; etag?: unknown }[]) {
    const n = typeof part?.n === "number" ? part.n : 0;
    const etag = text(part?.etag).replace(/"/g, "");
    if (!Number.isInteger(n) || n < 1 || n > sent.length || !etag || etag.length > 200) throw incomplete;
    parts.set(n, etag);
  }
  if (parts.size !== sent.length) throw incomplete;

  let size: number;
  try {
    const multipart = env.FILES.resumeMultipartUpload(upload.key, upload.r2_upload_id);
    const ordered = [...parts].sort(([a], [b]) => a - b).map(([partNumber, etag]) => ({ partNumber, etag }));
    size = (await multipart.complete(ordered)).size;
  } catch (error) {
    console.error("complete upload", upload.id, scrub(error, env));
    throw incomplete;
  }
  const head = await env.FILES.get(upload.key, { range: { offset: 0, length: 16 } });
  const video = head !== null && looksLikeVideo(new Uint8Array(await head.arrayBuffer()));
  if (size !== upload.size || !video) {
    await env.FILES.delete(upload.key);
    await env.DB.prepare("DELETE FROM uploads WHERE id = ?1").bind(upload.id).run();
    throw badInput(video ? "The file that arrived is not the one announced." : "That file is not a video.", "Choose an MP4, MOV, WebM or MKV file.");
  }
  await env.DB.prepare("UPDATE uploads SET status = 'complete' WHERE id = ?1").bind(upload.id).run();
  // Its length is asked for now, so that the price is ready. When the engine cannot say yet, the price asks again.
  try {
    await uploadSeconds(env, user.id, { ...upload, duration_seconds: null });
  } catch (error) {
    if (!(error instanceof Problem)) throw error;
    // The engine cannot use the file (unreadable, or without sound): it is thrown away, like one that is not a video.
    if (["bad_file", "not_a_video", "no_speech"].includes(error.code)) {
      await removeUpload(env, { ...upload, status: "complete" });
      throw failureProblem(400, error.code);
    }
  }
  return done();
}

/** SQL: whether the job whose source is `source` reads the upload at `key`, as its video or as one of the files joined into it. */
export const readsUpload = (source: string, key: string) =>
  `(json_extract(${source}, '$.key') = ${key} OR EXISTS (SELECT 1 FROM json_each(${source}, '$.takes') WHERE value = ${key}))`;

export async function removeUpload(env: Env, upload: Pick<Upload, "id" | "key" | "r2_upload_id" | "status">): Promise<void> {
  if (upload.status === "pending") {
    await env.FILES.resumeMultipartUpload(upload.key, upload.r2_upload_id)
      .abort()
      .catch((error) => console.error("abort upload", upload.id, scrub(error, env)));
  } else {
    await env.FILES.delete(upload.key);
  }
  await env.DB.prepare("DELETE FROM uploads WHERE id = ?1").bind(upload.id).run();
}

/** `DELETE /api/uploads/:id` */
export async function deleteUpload(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const upload = await own(context.env, user.id, context.params.id!);
  const used = await context.env.DB.prepare(
    `SELECT 1 FROM jobs WHERE user_id = ?1 AND status IN ('queued', 'starting', 'running') AND ${readsUpload("source_json", "?2")}`,
  )
    .bind(user.id, upload.key)
    .first();
  if (used) throw new Problem(409, "busy", "Clips are being made from that video.", "Cancel that job first.");
  await removeUpload(context.env, upload);
  return json({ ok: true });
}
