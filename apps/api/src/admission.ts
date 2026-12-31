// Fair share. Jobs are taken lane by lane, oldest first. A new job's lane is the one being served now, or one behind the
// same person's last job: so everybody's first job goes before anybody's second, and no job is passed for ever.
// It is admitted while there is room, for the person and in all.
import { limits, now, secretIsGood, type Env } from "./env";
import { finishJob, JOB_HELD_SQL } from "./lifecycle";
import { paidSeconds } from "./pricing";

const START_TRIES = 5;
/** A Worker waits for at most 6 answers at once; one call starts no more than this many, the queue carries on. */
const STARTS_AT_ONCE = 6;
const STARTS_A_CALL = 48;

export interface StartingJob {
  id: string;
  user_id: string;
  source_json: string;
  options_json: string;
  start_attempts: number;
}

/** Running, being started, or cancelled and perhaps not yet stopped. `?1` is the time now. */
const ON_A_MACHINE = "(r.status IN ('starting', 'running') OR r.stopping_until > ?1)";

/** Takes the next waiting job, in one statement so that two callers cannot take the same one or go over a limit. */
async function claim(env: Env): Promise<StartingJob | null> {
  const { maxRunningGlobal, maxRunningPerUser } = limits(env);
  return env.DB.prepare(
    `UPDATE jobs SET status = 'starting', admitted_at = ?1, updated_at = ?1, start_attempts = start_attempts + 1
     WHERE id = (
       SELECT j.id FROM jobs j
       WHERE j.status = 'queued' AND (j.retry_at IS NULL OR j.retry_at <= ?1)
         AND EXISTS (SELECT 1 FROM users u WHERE u.id = j.user_id AND u.disabled = 0)
         AND (SELECT COUNT(*) FROM jobs r WHERE ${ON_A_MACHINE}) < ?2
         AND (SELECT COUNT(*) FROM jobs r WHERE r.user_id = j.user_id AND ${ON_A_MACHINE}) < ?3
       ORDER BY j.lane, j.created_at, j.rowid LIMIT 1)
     RETURNING id, user_id, source_json, options_json, start_attempts`,
  )
    .bind(now(), maxRunningGlobal, maxRunningPerUser)
    .first<StartingJob>();
}

/** Calls Modal. A refusal ends the job; no answer puts it back in line to be tried again. */
async function start(env: Env, job: StartingJob): Promise<void> {
  const source = JSON.parse(job.source_json) as { type: string; url?: string; videoId?: string; key?: string };
  const api = env.API_URL.replace(/\/$/, "");
  // The engine refuses a longer video than what is held for this job pays for, so no two jobs count the same credits.
  const { held } = (await env.DB.prepare(`SELECT ${JOB_HELD_SQL} AS held`).bind(job.id).first<{ held: number }>())!;
  const body = {
    jobId: job.id,
    userId: job.user_id,
    source: source.type === "youtube" ? { type: "youtube", url: source.url } : { type: "upload", key: source.key },
    // A hint for the shared cache `cache/yt/<videoId>/` (docs/phase1-plan.md); only a link has one.
    ...(source.videoId && { videoId: source.videoId }),
    options: JSON.parse(job.options_json) as unknown,
    maxSeconds: paidSeconds(env, held),
    r2Prefix: `u/${job.user_id}/j/${job.id}/`,
    callbackUrl: `${api}/internal/jobs/${job.id}/events`,
  };
  let status = 0;
  try {
    const response = await fetch(env.MODAL_START_URL, {
      method: "POST",
      headers: { authorization: `Bearer ${env.MODAL_START_TOKEN}`, "content-type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(20_000),
    });
    status = response.status;
    await response.body?.cancel();
  } catch (error) {
    console.error("start_job", job.id, (error as Error).name);
  }
  if (status >= 200 && status < 300) {
    await env.DB.prepare("UPDATE jobs SET status = 'running', started_at = COALESCE(started_at, ?2), updated_at = ?2 WHERE id = ?1 AND status = 'starting'")
      .bind(job.id, now())
      .run();
    return;
  }
  console.error("start_job answered", job.id, status);
  const refused = status >= 400 && status < 500 && status !== 408 && status !== 429;
  if (refused || job.start_attempts >= START_TRIES) return void (await finishJob(env, job.id, "failed", { code: "service_down" }));
  const delaySeconds = job.start_attempts * 15;
  await env.DB.prepare("UPDATE jobs SET status = 'queued', retry_at = ?2 WHERE id = ?1 AND status = 'starting'")
    .bind(job.id, now() + delaySeconds)
    .run();
  await env.ADMIT_QUEUE.send({ type: "admit" }, { delaySeconds });
}

/** Starts as many waiting jobs as there is room for. Safe to call at any time, any number of times at once. */
export async function admit(env: Env): Promise<void> {
  if (env.ADMISSION_PAUSED === "1") return;
  if (!secretIsGood(env.MODAL_START_TOKEN)) {
    console.error("MODAL_START_TOKEN is missing or shorter than 32 characters: no job is started");
    return;
  }
  for (let started = 0; started < STARTS_A_CALL; started += STARTS_AT_ONCE) {
    // Claimed just before they are started, so that none is left waiting as "starting".
    const claimed: StartingJob[] = [];
    while (claimed.length < STARTS_AT_ONCE) {
      const job = await claim(env);
      if (!job) break;
      claimed.push(job);
    }
    await Promise.all(claimed.map((job) => start(env, job)));
    if (claimed.length < STARTS_AT_ONCE) return;
  }
  await env.ADMIT_QUEUE.send({ type: "admit" });
}
