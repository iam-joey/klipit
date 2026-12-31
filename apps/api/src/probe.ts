// How long a YouTube video is, asked of the engine (`probe`) before any credits are held. Its answer is kept for an hour
// for each video: the price and then the job ask once, and so do two people with the same video.
import { now, secretIsGood, type Env } from "./env";
import { failureProblem, paused } from "./failures";
import { jsonObject, readBody, text } from "./http";
import { limit } from "./ratelimit";

export const PROBE_CACHE_SECONDS = 60 * 60;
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
}

const side = (value: unknown): number => (Number.isInteger(value) && (value as number) > 0 && (value as number) <= 16384 ? (value as number) : 0);

/** The title is the uploader's text: no control characters and nothing that turns the direction of the line. */
const title = (value: unknown): string =>
  text(value)
    .replace(/[\p{Cc}\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]+/gu, " ")
    .trim()
    .slice(0, 200);

async function ask(env: Env, url: string): Promise<Probed> {
  const unreachable = () => failureProblem(503, "service_down");
  if (!env.MODAL_PROBE_URL || !secretIsGood(env.MODAL_START_TOKEN)) {
    console.error("MODAL_PROBE_URL or a MODAL_START_TOKEN of at least 32 characters is missing");
    throw unreachable();
  }
  let status: number;
  let body: Record<string, unknown> | null;
  try {
    const response = await fetch(env.MODAL_PROBE_URL, {
      method: "POST",
      headers: { authorization: `Bearer ${env.MODAL_START_TOKEN}`, "content-type": "application/json" },
      body: JSON.stringify({ source: { type: "youtube", url } }),
      signal: AbortSignal.timeout(CALL_MS),
    });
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
  return { durationSeconds: seconds, title: title(body.title), width: side(body.width), height: side(body.height) };
}

/** `url` is the canonical link of `videoId` (see `youtubeUrl`). Throws the `Problem` to show when the video cannot be had. */
export async function probeVideo(env: Env, userId: string, videoId: string, url: string): Promise<Probed> {
  const kept = await env.DB.prepare(
    "SELECT duration_seconds AS durationSeconds, title, width, height FROM probes WHERE video_id = ?1 AND at > ?2",
  )
    .bind(videoId, now() - PROBE_CACHE_SECONDS)
    .first<Probed>();
  if (kept) return kept;
  if (env.ADMISSION_PAUSED === "1") throw paused();
  await limit(env.DB, `probe:hour:${userId}`, PROBES_AN_HOUR, 60 * 60);
  await limit(env.DB, `probe:day:${userId}`, PROBES_A_DAY, 24 * 60 * 60);
  const found = await ask(env, url);
  await env.DB.prepare("INSERT OR REPLACE INTO probes (video_id, duration_seconds, title, width, height, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
    .bind(videoId, found.durationSeconds, found.title, found.width, found.height, now())
    .run();
  return found;
}
