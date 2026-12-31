// The watchdog, once a minute after the tidying: it tells the founders what they would else hear from users
// (docs/monitoring.md). Stuck jobs and the cost cap are raised where they are dealt with (maintenance.ts, costcap.ts).
import { raise } from "./alerts";
import { note, readChecks, type Checks } from "./checks";
import { spentToday } from "./costcap";
import { alertEmail, summaryEmail } from "./emails";
import { limits, now, watchLimits, type Env } from "./env";
import { failureWords, NOT_OUR_FAULT } from "./failures";

const HOUR = 60 * 60;
const DAY = 24 * HOUR;
/** In the last hour: at least this many jobs of ours failed, and they are at least this share of those that ended. */
const FAILED_AT_LEAST = 3;
const FAILED_PERCENT = 30;

/**
 * Jobs that have waited too long for a machine. One that waits because its owner already has as many running as one
 * person may is as it should be.
 */
export async function waitingTooLong(env: Env): Promise<{ waiting: number; oldestSeconds: number }> {
  const at = now();
  const row = await env.DB.prepare(
    `SELECT COUNT(*) AS waiting, MIN(j.created_at) AS oldest FROM jobs j
     WHERE j.status = 'queued' AND j.created_at <= ?1
       AND (SELECT COUNT(*) FROM jobs r WHERE r.user_id = j.user_id AND r.status IN ('starting', 'running')) < ?2`,
  )
    .bind(at - watchLimits(env).queueMinutes * 60, limits(env).maxRunningPerUser)
    .first<{ waiting: number; oldest: number | null }>();
  return { waiting: row!.waiting, oldestSeconds: row!.oldest === null ? 0 : at - row!.oldest };
}

async function alertOnQueue(env: Env): Promise<void> {
  const { waiting, oldestSeconds } = await waitingTooLong(env);
  if (!waiting) return;
  const minutes = Math.floor(oldestSeconds / 60);
  await raise(env, "queue_wait", now() - HOUR, { waiting, oldestSeconds }, () =>
    alertEmail(env.APP_URL, "videos are waiting too long", [`${waiting} job(s) have waited over ${watchLimits(env).queueMinutes} minutes; the oldest ${minutes} minutes.`]),
  );
}

/** Failed jobs since `since`, counted by our own words for why. */
async function failures(env: Env, since: number): Promise<{ code: string; n: number }[]> {
  const { results } = await env.DB.prepare(
    `SELECT COALESCE(json_extract(error_json, '$.code'), '') AS code, COUNT(*) AS n FROM jobs
     WHERE status = 'failed' AND finished_at > ?1 GROUP BY 1`,
  )
    .bind(since)
    .all<{ code: string; n: number }>();
  // What the engine writes as a code is its own text: only codes we know are passed on.
  const counted = new Map<string, number>();
  for (const { code, n } of results) {
    const known = failureWords(code).code;
    counted.set(known, (counted.get(known) ?? 0) + n);
  }
  return [...counted].map(([code, n]) => ({ code, n })).sort((a, b) => b.n - a.n);
}

const listed = (found: { code: string; n: number }[]) => found.map(({ code, n }) => `${code} ${n}`).join(", ");

async function alertOnFailures(env: Env): Promise<void> {
  const since = now() - HOUR;
  const ours = (await failures(env, since)).filter(({ code }) => !NOT_OUR_FAULT.includes(code));
  const failed = ours.reduce((sum, { n }) => sum + n, 0);
  if (failed < FAILED_AT_LEAST) return;
  const done = (await env.DB.prepare("SELECT COUNT(*) AS n FROM jobs WHERE status = 'done' AND finished_at > ?1").bind(since).first<{ n: number }>())!.n;
  if (failed * 100 < (done + failed) * FAILED_PERCENT) return;
  await raise(env, "failure_rate", since, { failed, done }, () =>
    alertEmail(env.APP_URL, "many jobs are failing", [`In the last hour ${failed} job(s) failed and ${done} finished well.`, `By reason: ${listed(ours)}.`]),
  );
}

/** The address that starts jobs silent twice in a row, or the last few probes, all recent, without an answer. */
export function engineTrouble(env: Env, { engine, probe }: Checks): { engine: boolean; probes: boolean } {
  return {
    engine: watchLimits(env).engineCheckMinutes > 0 && (engine?.fails ?? 0) >= 2,
    probes: (probe?.fails ?? 0) >= 3 && now() - probe!.at < 15 * 60,
  };
}

/** Whether something answers at the engine's address. Nothing is sent and no job is started. */
async function reaches(url: string): Promise<boolean> {
  try {
    const response = await fetch(url, { method: "GET", redirect: "manual", signal: AbortSignal.timeout(10_000) });
    await response.body?.cancel();
    // Only POST is served, so 405 is a good answer; 404 is Modal's for an app that is not deployed.
    return response.status < 500 && response.status !== 404;
  } catch {
    return false;
  }
}

async function checkEngine(env: Env): Promise<void> {
  const every = watchLimits(env).engineCheckMinutes * 60;
  const checks = await readChecks(env);
  if (every > 0) {
    const last = checks.engine;
    // A failure is looked at again at the next run, to tell a blip from an outage.
    if (!last || now() - last.at >= (last.fails ? 50 : every)) {
      const ok = await reaches(env.MODAL_START_URL);
      await note(env, "engine", ok);
      checks.engine = { at: now(), fails: ok ? 0 : (last?.fails ?? 0) + 1 };
    }
  }
  const { engine, probes } = engineTrouble(env, checks);
  if (!engine && !probes) return;
  await raise(env, "engine_down", now() - HOUR, { engine, probes }, () =>
    alertEmail(env.APP_URL, "the engine is not answering", [
      engine ? "Modal did not answer at the address that starts jobs, twice in a row." : "The last video checks (probe) got no answer from the engine.",
    ]),
  );
}

async function dailySummary(env: Env): Promise<void> {
  if (!env.ALERT_EMAIL) return;
  const at = now();
  const due = at - (at % DAY) + watchLimits(env).summaryHourUtc * HOUR;
  if (at < due) return;
  const since = at - DAY;
  // Asked every minute, counted once a day.
  const sent = await env.DB.prepare("SELECT at FROM alerts WHERE name = 'daily_summary'").first<{ at: number }>();
  if (sent && sent.at >= due) return;
  const counts = (await env.DB.prepare(
    `SELECT
       (SELECT COUNT(*) FROM jobs WHERE created_at > ?1) AS jobs,
       (SELECT COUNT(*) FROM jobs WHERE status = 'done' AND finished_at > ?1) AS done,
       (SELECT COUNT(*) FROM jobs WHERE status = 'failed' AND finished_at > ?1) AS failed,
       (SELECT COUNT(*) FROM jobs WHERE status = 'cancelled' AND finished_at > ?1) AS cancelled,
       (SELECT COUNT(*) FROM jobs WHERE status = 'queued') AS queued,
       (SELECT COUNT(*) FROM jobs WHERE status IN ('starting', 'running')) AS running,
       (SELECT COUNT(*) FROM job_events WHERE type = 'clip_ready' AND created_at > ?1) AS clips,
       (SELECT COUNT(*) FROM users WHERE created_at > ?1) AS signups,
       (SELECT COUNT(*) FROM users WHERE verified_at > ?1) AS confirmed`,
  )
    .bind(since)
    .first<Record<"jobs" | "done" | "failed" | "cancelled" | "queued" | "running" | "clips" | "signups" | "confirmed", number>>())!;
  const why = await failures(env, since);
  const usd = Math.round((await spentToday(env)) * 100) / 100;
  const capUsd = limits(env).dailyCostCapUsd;
  await raise(env, "daily_summary", due - 1, { ...counts, usd }, () =>
    summaryEmail(env.APP_URL, `${counts.jobs} jobs, ${counts.failed} failed`, [
      `Jobs: ${counts.jobs} new, ${counts.done} done, ${counts.failed} failed, ${counts.cancelled} cancelled. Now ${counts.running} running, ${counts.queued} waiting.`,
      why.length ? `Failures by reason: ${listed(why)}.` : "No failures.",
      `Clips delivered: ${counts.clips}.`,
      `Spent: ${usd.toFixed(2)} USD of the ${capUsd} USD daily cap.`,
      `Sign-ups: ${counts.signups} new, ${counts.confirmed} confirmed.`,
    ]),
  );
}

/** Each look on its own, so that one that fails does not hide the others; the first failure is thrown after them. */
export async function watch(env: Env): Promise<void> {
  let failed: unknown;
  for (const look of [() => note(env, "cron", true), () => checkEngine(env), () => alertOnQueue(env), () => alertOnFailures(env), () => dailySummary(env)]) {
    try {
      await look();
    } catch (error) {
      failed ??= error;
    }
  }
  if (failed) throw failed;
}
