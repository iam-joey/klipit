// How long a video is, asked of the engine (`probe`) before any credits are held; what the browser says is never used.
// The answer for a YouTube video is kept for an hour, so that the price and then the job ask once, and so do two people
// with the same video. The answer for an upload is kept with it.
import { probeKey, spentToday } from "./costcap";
import { sha256Hex } from "./crypto";
import { callEngine } from "./engine";
import { limits, now, secretIsGood, type Env } from "./env";
import { failureProblem, paused } from "./failures";
import { jsonObject, notFound, Problem, readBody, text } from "./http";
import { limit } from "./ratelimit";

export const PROBE_CACHE_SECONDS = 60 * 60;
/** How long an unanswered probe counts against the engine. */
export const PROBE_FAILURE_SECONDS = 15 * 60;
/** yt-dlp reads a video's page in seconds; a Modal function may need a few more to start. */
const CALL_MS = 25_000;
/** Each answer that is not already kept is a call to Modal, so one person gets only so many. */
const PROBES_AN_HOUR = 30;
const PROBES_A_DAY = 100;

export interface Probed {
  durationSeconds: number;
  title: string;
  width: number;
  height: number;
  /** An upload asked about as one of several files that has no sound. */
  silent?: true;
  /** An upload filmed in HDR. */
  hdr?: true;
}

const side = (value: unknown): number => (Number.isInteger(value) && (value as number) > 0 && (value as number) <= 16384 ? (value as number) : 0);

/** The title is the uploader's text: no control characters and nothing that turns the direction of the line. */
const title = (value: unknown): string =>
  text(value)
    .replace(/[\p{Cc}\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]+/gu, " ")
    .trim()
    .slice(0, 200);

type ProbeSource = { type: "youtube"; url: string } | { type: "upload"; key: string };
/** What the engine is sent. It checks that an upload's key is that person's. `silentOk`: a file with no sound is not refused. */
type ProbeRequest = { source: ProbeSource; userId?: string; silentOk?: true };

/** No answer, or one that makes no sense (the engine's own 503 included): nothing was held, and asking again may work. */
const unreachable = () =>
  new Problem(503, "service_down", "Clipkit could not check that video just now.", "Try again in a minute.", {}, { "retry-after": "60" });

/**
 * An answer, or none. Who asked about what is noted for a failure (the video only as a hash), so that one person, or one
 * video the engine chokes on, is not taken for the engine being out (watch.ts). Any answer clears them all.
 */
async function ask(env: Env, userId: string, source: ProbeSource, silentOk: boolean): Promise<Probed> {
  const answered = () => env.DB.prepare("DELETE FROM probe_failures").run();
  try {
    const found = await call(env, source.type === "upload" ? { source, userId, ...(silentOk && { silentOk: true as const }) } : { source });
    await answered();
    return found;
  } catch (error) {
    if (error instanceof Problem && error.status === 503 && error.code === "service_down") {
      await env.DB.prepare("INSERT OR REPLACE INTO probe_failures (user_id, video, at) VALUES (?1, ?2, ?3)")
        .bind(userId, await sha256Hex(source.type === "youtube" ? source.url : source.key), now())
        .run();
    } else await answered();
    throw error;
  }
}

async function call(env: Env, request: ProbeRequest): Promise<Probed> {
  if (!env.MODAL_PROBE_URL || !secretIsGood(env.MODAL_START_TOKEN)) {
    console.error("MODAL_PROBE_URL or a MODAL_START_TOKEN of at least 32 characters is missing");
    throw unreachable();
  }
  let status: number;
  let body: Record<string, unknown> | null;
  try {
    const response = await callEngine(env, env.MODAL_PROBE_URL, request, CALL_MS);
    status = response.status;
    body = jsonObject(await readBody(response));
  } catch (error) {
    console.error("probe", (error as Error).name);
    throw unreachable();
  }
  // The video cannot be had: the engine's code picks our own words.
  if (status === 422) throw failureProblem(422, text(body?.code));
  const seconds = body?.durationSeconds;
  if (status !== 200 || !body || typeof seconds !== "number" || !Number.isFinite(seconds) || seconds <= 0) {
    console.error("probe answered", status);
    throw unreachable();
  }
  return { durationSeconds: seconds, title: title(body.title), width: side(body.width), height: side(body.height), ...(body.sound === false && { silent: true as const }), ...(body.hdr === true && { hdr: true as const }) };
}

/**
 * Asks the engine, unless it is paused or the day's cost cap is reached; one person gets only so many answers that were
 * not already kept. Every call is counted: it costs us, and the daily cap sees it.
 */
async function askFor(env: Env, userId: string, source: ProbeSource, silentOk = false): Promise<Probed> {
  if (env.ADMISSION_PAUSED === "1" || (await spentToday(env)) >= limits(env).dailyCostCapUsd) throw paused();
  await limit(env.DB, `probe:hour:${userId}`, PROBES_AN_HOUR, 60 * 60);
  await limit(env.DB, `probe:day:${userId}`, PROBES_A_DAY, 24 * 60 * 60);
  await env.DB.prepare("INSERT INTO rate_events (key, at) VALUES (?1, ?2)").bind(await probeKey(), now()).run();
  return ask(env, userId, source, silentOk);
}

/** `url` is the canonical link of `videoId` (see `youtubeUrl`). Throws the `Problem` to show when the video cannot be had. */
export async function probeVideo(env: Env, userId: string, videoId: string, url: string): Promise<Probed> {
  const kept = await env.DB.prepare(
    "SELECT duration_seconds AS durationSeconds, title, width, height FROM probes WHERE video_id = ?1 AND at > ?2",
  )
    .bind(videoId, now() - PROBE_CACHE_SECONDS)
    .first<Probed>();
  if (kept) return kept;
  const found = await askFor(env, userId, { type: "youtube", url });
  await env.DB.prepare("INSERT OR REPLACE INTO probes (video_id, duration_seconds, title, width, height, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
    .bind(videoId, found.durationSeconds, found.title, found.width, found.height, now())
    .run();
  return found;
}

/** A finished upload of this person, with its length once the engine has said it. */
export interface Measured {
  id: string;
  key: string;
  duration_seconds: number | null;
  /** Uploaded as one of several files to be joined. */
  take?: number;
  /** It has no sound. Known once its length is, as is its picture; `uploadSeconds` fills them in. */
  silent?: number;
  width?: number | null;
  height?: number | null;
  hdr?: number;
}

/**
 * The upload's length in seconds: the one kept with it, else asked now and kept. A key that is not the person's own never
 * reaches the engine: callers find the upload by its owner, and this looks once more.
 */
export async function uploadSeconds(env: Env, userId: string, upload: Measured): Promise<number> {
  if (!upload.key.startsWith(`u/${userId}/uploads/`)) throw notFound();
  if (upload.duration_seconds !== null) return upload.duration_seconds;
  const { durationSeconds, silent, width, height, hdr } = await askFor(env, userId, { type: "upload", key: upload.key }, Boolean(upload.take));
  Object.assign(upload, { silent: silent ? 1 : 0, width: width || null, height: height || null, hdr: hdr ? 1 : 0 });
  await env.DB.prepare("UPDATE uploads SET duration_seconds = ?2, silent = ?3, width = ?4, height = ?5, hdr = ?6 WHERE id = ?1")
    .bind(upload.id, durationSeconds, upload.silent, upload.width, upload.height, upload.hdr)
    .run();
  return durationSeconds;
}
