// How long a job still takes, from how long the last ones of its kind took: each one's events say when each step began.
// Until enough have been done, the guess made with the price (pricing.ts) is all there is.
import { now, type Env } from "./env";

/** The done jobs looked at, and the fewest that say anything: with fewer, a slow one or two would be believed. */
const LATELY = 20;
const LEAST_LATELY = 10;
/** A job counts for no more than this many times the middle one: one that hung says little about the next. */
const OUTLIER = 3;
/** The share of those jobs the estimate is long enough for: one that runs out early is worse than a generous one. */
const SHARE = 0.75;
/** The shortest estimate before the job's last step is at work, and while it is. Under a minute reads "less than a minute". */
const SOONEST = 60;
const SOONEST_LAST = 15;

const LATEST = `SELECT id, started_at, finished_at, estimate_seconds FROM jobs
  WHERE status = 'done' AND kind = ?1 AND started_at IS NOT NULL ORDER BY finished_at DESC LIMIT ${LATELY}`;

/**
 * How long the last jobs of `kind` took from the start of `step` (with none, of the job) to their end, as a share of what
 * was guessed for each, so that a long video's job speaks for a short one's. Null when too few have been done.
 */
async function measured(env: Env, kind: string, step: string | null): Promise<number | null> {
  const from = step === null ? "j.started_at" : "MIN(e.created_at)";
  const events = step === null ? "" : "JOIN job_events e ON e.job_id = j.id AND e.type = 'step_started' AND e.step = ?2 GROUP BY j.id";
  const query = env.DB.prepare(`SELECT (j.finished_at - ${from}) * 1.0 / MAX(1, j.estimate_seconds) AS share FROM (${LATEST}) j ${events}`);
  const { results } = await (step === null ? query.bind(kind) : query.bind(kind, step)).all<{ share: number }>();
  if (results.length < LEAST_LATELY) return null;
  const shares = results.map((row) => row.share).sort((a, b) => a - b);
  const most = OUTLIER * shares[Math.ceil(shares.length / 2) - 1]!;
  return Math.min(most, shares[Math.ceil(SHARE * shares.length) - 1]!);
}

/** How long a whole job of `kind` is likely to run, `guess` being what its price guessed. */
async function runs(env: Env, kind: string, guess: number): Promise<number> {
  const share = await measured(env, kind, null);
  return share === null ? guess : Math.round(share * guess);
}

/** The same for a job that has not started: never under a minute, as nothing of it is at work. */
export const likelySeconds = async (env: Env, kind: string, guess: number): Promise<number> => Math.max(SOONEST, await runs(env, kind, guess));

interface Running {
  id: string;
  kind: string;
  admitted_at: number | null;
  started_at: number | null;
  estimate_seconds: number;
}

/**
 * What is left of a job at work whose steps are `steps`: what the last jobs still had to run when they were where this one
 * is (the furthest step it has begun), less the time since it got there.
 */
export async function secondsLeft(env: Env, job: Running, steps: readonly string[]): Promise<number> {
  const { results } = await env.DB.prepare(
    `SELECT CASE WHEN type = 'clip_ready' THEN 'render' ELSE step END AS step, MIN(created_at) AS at FROM job_events
     WHERE job_id = ?1 AND type IN ('step_started', 'clip_ready') GROUP BY 1`,
  )
    .bind(job.id)
    .all<{ step: string; at: number }>();
  const begun = results.sort((a, b) => steps.indexOf(b.step) - steps.indexOf(a.step)).find((row) => steps.includes(row.step));
  const time = now();
  const share = begun ? await measured(env, job.kind, begun.step) : null;
  const left =
    share !== null
      ? share * job.estimate_seconds - (time - begun!.at)
      : (await runs(env, job.kind, job.estimate_seconds)) - (time - (job.started_at ?? job.admitted_at ?? time));
  return Math.max(begun?.step === steps.at(-1) ? SOONEST_LAST : SOONEST, Math.round(left));
}
