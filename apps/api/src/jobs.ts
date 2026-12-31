import { admit } from "./admission";
import { randomHex } from "./crypto";
import { spentToday } from "./costcap";
import { balances, FREE_SQL, HELD_SQL, outOfCredits } from "./credits";
import { limits, now, secretIsGood, type Env } from "./env";
import { badInput, json, notFound, Problem, readJson, text, type Context } from "./http";
import { ACTIVE, finishJob } from "./lifecycle";
import { MAX_SECONDS, price } from "./pricing";
import { limit } from "./ratelimit";
import { requireUser } from "./session";
import { downloadUrl } from "./storage";

export const STEPS = ["fetch", "transcript", "pick", "render", "finish"] as const;

interface Source {
  type: "youtube" | "upload";
  url?: string;
  key?: string;
  title: string;
}

/** Only a link to one YouTube video, rebuilt from its id: the person's own text never reaches the engine. */
export function youtubeUrl(input: string): string | null {
  let link = input.trim();
  if (/^((www|m)\.)?(youtube\.com|youtu\.be)\//i.test(link)) link = `https://${link}`;
  let url: URL;
  try {
    url = new URL(link);
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || url.username || url.password || url.port) return null;
  let id: string | null | undefined;
  if (url.hostname === "youtu.be") id = url.pathname.slice(1);
  else if (["youtube.com", "www.youtube.com", "m.youtube.com"].includes(url.hostname)) {
    id = url.pathname === "/watch" ? url.searchParams.get("v") : /^\/(?:shorts|live|embed)\/([^/]+)\/?$/.exec(url.pathname)?.[1];
  }
  return id && /^[A-Za-z0-9_-]{11}$/.test(id) ? `https://www.youtube.com/watch?v=${id}` : null;
}

/** The request of `estimate` and of a new job, checked. An upload must be this person's and complete. */
async function readRequest(env: Env, userId: string, request: Request) {
  const body = await readJson(request);
  const given = (body.source ?? {}) as Record<string, unknown>;
  const asked = (body.options ?? {}) as Record<string, unknown>;
  let source: Source;
  let uploadBytes: number | null = null;
  if (given.type === "youtube") {
    const url = youtubeUrl(text(given.url));
    if (!url) throw badInput("That is not a link to a YouTube video.", "Paste the link of one video.");
    source = { type: "youtube", url, title: url };
  } else if (given.type === "upload") {
    const upload = await env.DB.prepare("SELECT key, name, size FROM uploads WHERE user_id = ?1 AND key = ?2 AND status = 'complete'")
      .bind(userId, text(given.key))
      .first<{ key: string; name: string; size: number }>();
    if (!upload) throw new Problem(404, "upload_missing", "That upload is not there any more.", "Upload the file again.");
    source = { type: "upload", key: upload.key, title: upload.name };
    uploadBytes = upload.size;
  } else {
    throw badInput("Nothing to make clips from.", "Paste a link or upload a video.");
  }

  const options = {
    contentType: text(asked.contentType) || "auto",
    language: text(asked.language) || "auto",
    maxClips: asked.maxClips === undefined ? 10 : typeof asked.maxClips === "number" ? asked.maxClips : 0,
  };
  if (!["auto", "podcast", "gaming"].includes(options.contentType)) throw badInput("The kind of video is auto, podcast or gaming.");
  if (!/^(auto|[a-z]{2}(-[A-Za-z]{2,4})?)$/.test(options.language)) throw badInput("That is not a language code.");
  if (!Number.isInteger(options.maxClips) || options.maxClips < 1 || options.maxClips > 60) throw badInput("The number of clips is from 1 to 60.");

  // How long the video is: the website may say (it can read an uploaded file); else a guess from the file's size, taken
  // on the long side, or half an hour for a link.
  const seconds = typeof given.durationSeconds === "number" ? given.durationSeconds : 0;
  const known = seconds > 0 && seconds <= MAX_SECONDS;
  const minutes = known ? seconds / 60 : uploadBytes === null ? 30 : Math.min(MAX_SECONDS / 60, uploadBytes / (15 * 1000 * 1000));
  return { source, options, minutes, approximate: !known };
}

/** How long a finished job has been taking lately. */
async function typicalSeconds(env: Env): Promise<number> {
  const row = await env.DB.prepare(
    `SELECT AVG(finished_at - started_at) AS seconds FROM
     (SELECT finished_at, started_at FROM jobs WHERE status = 'done' AND started_at IS NOT NULL ORDER BY finished_at DESC LIMIT 20)`,
  ).first<{ seconds: number | null }>();
  return Math.round(row?.seconds ?? 180);
}

/** The wait before a job `ahead` places back in line can start. */
async function waitSeconds(env: Env, userId: string, ahead: number): Promise<number> {
  const { maxRunningGlobal, maxRunningPerUser } = limits(env);
  const row = await env.DB.prepare(
    "SELECT COUNT(*) AS running, COALESCE(SUM(user_id = ?1), 0) AS mine FROM jobs WHERE status IN ('starting', 'running')",
  )
    .bind(userId)
    .first<{ running: number; mine: number }>();
  if (row!.running + ahead < maxRunningGlobal && row!.mine < maxRunningPerUser) return 0;
  return Math.ceil((ahead + 1) / Math.max(1, maxRunningGlobal)) * (await typicalSeconds(env));
}

/** `POST /api/jobs/estimate {source,options}` → `{credits, etaSeconds}` */
export async function estimate(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request } = context;
  const asked = await readRequest(env, user.id, request);
  const { credits, runSeconds } = price(env, asked.minutes);
  const waiting = await env.DB.prepare("SELECT COUNT(*) AS n FROM jobs WHERE status = 'queued'").first<{ n: number }>();
  return json({ credits, etaSeconds: (await waitSeconds(env, user.id, waiting!.n)) + runSeconds, approximate: asked.approximate });
}

/** The lane of a new job (see admission.ts). `?1` is the user. */
const LANE_SQL = `MAX(
  COALESCE(
    (SELECT lane FROM jobs WHERE status IN ('starting', 'running') ORDER BY admitted_at DESC LIMIT 1),
    (SELECT MIN(lane) FROM jobs WHERE status = 'queued'),
    0),
  COALESCE((SELECT MAX(lane) + 1 FROM jobs WHERE user_id = ?1 AND status IN ${ACTIVE}), 0))`;

/**
 * A job cancelled before its first clip costs us and not the person, so one person gets only so many of those a day.
 * A mitigation: what to do about many accounts is the founder's decision (SECURITY-REVIEW-lane3.md, N1).
 */
const CANCELLED_A_DAY = 5;
const CANCELLED_UNPAID_SQL = `SELECT COUNT(*) AS n FROM jobs j WHERE j.user_id = ?1 AND j.status = 'cancelled' AND j.finished_at > ?2
  AND EXISTS (SELECT 1 FROM job_events e WHERE e.job_id = j.id AND e.cost_microusd > 0)
  AND NOT EXISTS (SELECT 1 FROM credit_ledger l WHERE l.job_id = j.id AND l.kind = 'charge')`;

/** The credits this person has used or set aside in the day since `since` (SQL). `?1` is the user. */
const todaySql = (since: string) => `(${HELD_SQL} +
  (SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE user_id = ?1 AND kind = 'charge' AND created_at > ${since}))`;

/**
 * `POST /api/jobs {source,options}` → `{jobId}`. The hold is taken at once, in the same transaction as the job: the
 * estimate, and for a video of unknown length as much as the longest one costs, as far as the balance goes. What is held
 * is also the longest video the engine will take on (`maxSeconds`).
 */
export async function createJob(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request, ctx } = context;
  const { maxQueuedPerUser, dailyCap, dailyCostCapUsd } = limits(env);
  const paused = () => new Problem(503, "busy", "Clipkit is not taking new videos right now.", "Try again later.");
  if (env.ADMISSION_PAUSED === "1") throw paused();
  if (!secretIsGood(env.MODAL_START_TOKEN) || !secretIsGood(env.ENGINE_EVENTS_SECRET)) {
    console.error("MODAL_START_TOKEN or ENGINE_EVENTS_SECRET is missing or shorter than 32 characters");
    throw new Problem(503, "service_down", "Clipkit cannot make clips right now.", "Try again later.");
  }
  const usd = await spentToday(env);
  if (usd >= dailyCostCapUsd) {
    console.warn("the daily cost cap is reached", JSON.stringify({ usd }));
    throw paused();
  }
  const cancelled = await env.DB.prepare(CANCELLED_UNPAID_SQL).bind(user.id, now() - 24 * 60 * 60).first<{ n: number }>();
  if (cancelled!.n >= CANCELLED_A_DAY) {
    throw new Problem(429, "busy", "You have cancelled several videos that were already being worked on.", "Try again tomorrow.");
  }

  const asked = await readRequest(env, user.id, request);
  const { credits, runSeconds } = price(env, asked.minutes);
  // Cancelling gives the hold back, so the holds do not limit how often a job can be made.
  await limit(env.DB, `jobs:hour:${user.id}`, 20, 60 * 60);
  await limit(env.DB, `jobs:day:${user.id}`, 50, 24 * 60 * 60);
  const extra = asked.approximate ? price(env, MAX_SECONDS / 60).credits - credits : 0;
  const id = randomHex(16);
  const at = now();
  let made: D1Result;
  try {
    [made] = (await env.DB.batch([
      env.DB.prepare(
        `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, estimate_credits, estimate_seconds)
         SELECT ?2, ?1, ?3, ?4, 'queued', ${LANE_SQL}, ?5, ?5, ?6, ?7
         WHERE (SELECT COUNT(*) FROM jobs WHERE user_id = ?1 AND status = 'queued') < ?8
           AND (?9 IS NULL OR ${todaySql("?5 - 86400")} + ?6 <= ?9)`,
      ).bind(user.id, id, JSON.stringify(asked.source), JSON.stringify(asked.options), at, credits, runSeconds, maxQueuedPerUser, dailyCap),
      env.DB.prepare(
        `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
         SELECT ?1, -?3, 'hold', ?2, 'job:' || ?2 || ':hold', ?4 WHERE EXISTS (SELECT 1 FROM jobs WHERE id = ?2)`,
      ).bind(user.id, id, credits, at),
      // More for a video of unknown length: what is free, within the daily cap.
      env.DB.prepare(
        `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
         SELECT ?1, -amount, 'hold', ?3, 'job:' || ?3 || ':hold:more', ?4 FROM
           (SELECT MIN(?5, ${FREE_SQL}, COALESCE(?6 - ${todaySql("?2")}, ?5)) AS amount)
         WHERE amount > 0 AND EXISTS (SELECT 1 FROM jobs WHERE id = ?3)`,
      ).bind(user.id, at - 86400, id, at, extra, dailyCap),
    ])) as [D1Result];
  } catch (error) {
    if (!String(error).includes("insufficient_credits")) throw error;
    throw outOfCredits((await balances(env, user.id)).free, credits);
  }
  if (!made.meta.changes) {
    const queued = await env.DB.prepare("SELECT COUNT(*) AS n FROM jobs WHERE user_id = ?1 AND status = 'queued'").bind(user.id).first<{ n: number }>();
    if (queued!.n >= maxQueuedPerUser) throw new Problem(429, "busy", "You have several videos waiting already.", "Wait for one to finish, or cancel one.");
    throw new Problem(402, "daily_cap", "The daily limit of credits is used up.", "Try again tomorrow.");
  }
  ctx.waitUntil(admit(env));
  return json({ jobId: id });
}

interface JobRow {
  rowid: number;
  id: string;
  user_id: string;
  source_json: string;
  status: "queued" | "starting" | "running" | "done" | "failed" | "cancelled";
  lane: number;
  created_at: number;
  admitted_at: number | null;
  started_at: number | null;
  estimate_seconds: number;
  error_json: string | null;
}

const JOB_COLUMNS = "rowid, id, user_id, source_json, status, lane, created_at, admitted_at, started_at, estimate_seconds, error_json";

async function own(env: Env, userId: string, id: string): Promise<JobRow> {
  const job = await env.DB.prepare(`SELECT ${JOB_COLUMNS} FROM jobs WHERE id = ?1 AND user_id = ?2`).bind(id, userId).first<JobRow>();
  if (!job) throw notFound();
  return job;
}

/** What the website is told about a job, without its steps and clips. */
async function summary(env: Env, job: JobRow) {
  let queuePosition: number | null = null;
  let etaSeconds: number | null = null;
  if (job.status === "queued") {
    const row = await env.DB.prepare(
      `SELECT COUNT(*) AS n FROM jobs WHERE status = 'queued'
       AND (lane < ?1 OR (lane = ?1 AND (created_at < ?2 OR (created_at = ?2 AND rowid < ?3))))`,
    )
      .bind(job.lane, job.created_at, job.rowid)
      .first<{ n: number }>();
    queuePosition = row!.n + 1;
    etaSeconds = (await waitSeconds(env, job.user_id, row!.n)) + job.estimate_seconds;
  } else if (job.status === "starting" || job.status === "running") {
    etaSeconds = Math.max(15, job.estimate_seconds - (now() - (job.started_at ?? job.admitted_at ?? now())));
  }
  const source = JSON.parse(job.source_json) as Source;
  return {
    jobId: job.id,
    // For the website, admitted and not yet answered is already running.
    status: job.status === "starting" ? "running" : job.status,
    title: source.title,
    createdAt: job.created_at,
    queuePosition,
    etaSeconds,
  };
}

function stepStates(job: JobRow, events: { type: string; step: string | null; clip: number | null }[]) {
  const started = new Set<string>();
  const finished = new Set<string>();
  for (const event of events) {
    const step = event.type === "clip_ready" ? "render" : event.step;
    if (!step) continue;
    started.add(step);
    // One clip rendered is not the render step done.
    if (event.type === "step_done" && !(step === "render" && event.clip !== null)) finished.add(step);
  }
  const reached = Math.max(-1, ...STEPS.map((name, at) => (started.has(name) ? at : -1)));
  return STEPS.map((name, at) => {
    let state: "waiting" | "running" | "done" | "failed" = "waiting";
    if (job.status === "done" || finished.has(name) || at < reached) state = "done";
    else if (at === reached) state = job.status === "failed" ? "failed" : "running";
    return { name, state };
  });
}

/** Fixed words for why a job failed: what the engine wrote is not shown. */
const FAILURES: Record<string, [string, string]> = {
  blocked: ["YouTube did not let us fetch that video.", "Upload the file instead."],
  private: ["That video is private.", "Upload the file instead."],
  subscribers_only: ["That video is for subscribers only.", "Upload the file instead."],
  age_restricted: ["That video is age-restricted.", "Upload the file instead."],
  geo_blocked: ["That video is not available where we fetch it from.", "Upload the file instead."],
  live_stream: ["That stream is still live.", "Try again when it has ended."],
  not_found: ["That video was not found.", "Check the link."],
  not_a_video: ["That is not a video we can read.", "Try another file or link."],
  bad_file: ["That file could not be read.", "Export it again as MP4."],
  no_speech: ["No speech was found in this video.", "Try a video where people talk."],
  no_transcript: ["The speech could not be written down.", "Try again, or try another video."],
  no_picks: ["No clips worth posting were found.", "Try a longer video."],
  too_long_for_credits: ["This video is longer than your credits pay for.", "Use a shorter video, or add credits."],
  took_too_long: ["This video took too long to process.", "Try a shorter one."],
  service_down: ["A service we rely on did not answer.", "Try again in a few minutes."],
};

function failure(job: JobRow) {
  if (job.status !== "failed") return null;
  const code = job.error_json ? text((JSON.parse(job.error_json) as { code?: unknown }).code) : "";
  const known = Object.hasOwn(FAILURES, code) ? FAILURES[code] : undefined;
  const [message, fix] = known ?? ["This video could not be processed.", "Try again, or try another video."];
  return { code: known ? code : "job_failed", message, fix };
}

/** `GET /api/jobs`: the newest 50. */
export async function listJobs(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { results } = await context.env.DB.prepare(`SELECT ${JOB_COLUMNS} FROM jobs WHERE user_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 50`)
    .bind(user.id)
    .all<JobRow>();
  return json({ jobs: await Promise.all(results.map((job) => summary(context.env, job))) });
}

/** `GET /api/jobs/:id` */
export async function getJob(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env } = context;
  const job = await own(env, user.id, context.params.id!);
  const { results: events } = await env.DB.prepare("SELECT type, step, clip FROM job_events WHERE job_id = ?1 ORDER BY seq")
    .bind(job.id)
    .all<{ type: string; step: string | null; clip: number | null }>();
  // Every clip here was charged for as it arrived (events.ts), so a job that failed or was cancelled keeps them.
  const { results: clips } = await env.DB.prepare("SELECT n, title, seconds, video_key, thumb_key FROM clips WHERE job_id = ?1 AND user_id = ?2 ORDER BY n")
    .bind(job.id, user.id)
    .all<{ n: number; title: string; seconds: number; video_key: string; thumb_key: string }>();
  return json({
    ...(await summary(env, job)),
    steps: stepStates(job, events),
    clips: await Promise.all(
      clips.map(async (clip) => ({
        n: clip.n,
        title: clip.title,
        seconds: clip.seconds,
        previewUrl: await downloadUrl(env, clip.video_key),
        downloadUrl: await downloadUrl(env, clip.video_key, `clip-${clip.n}.mp4`),
        thumbnailUrl: await downloadUrl(env, clip.thumb_key),
      })),
    ),
    error: failure(job),
  });
}

/** `DELETE /api/jobs/:id`: cancel. Asking again is fine. The engine is told with the answer to its next event. */
export async function cancelJob(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, ctx } = context;
  const job = await own(env, user.id, context.params.id!);
  if (job.status === "done" || job.status === "failed") throw new Problem(409, "bad_input", "That video has already finished.");
  if (job.status !== "cancelled") {
    await finishJob(env, job.id, "cancelled");
    ctx.waitUntil(admit(env));
  }
  return json({ ok: true });
}
