// The watchdog, once a minute after the tidying: it tells the founders what they would else hear from users
// (docs/monitoring.md). Stuck jobs and the cost cap are raised where they are dealt with (maintenance.ts, costcap.ts).
import { raise } from "./alerts";
import { note, readChecks, type Checks } from "./checks";
import { spentToday, userCapSql, userCapsMicro, userSpentSql } from "./costcap";
import { alertEmail, summaryEmail } from "./emails";
import { limits, now, watchLimits, type Env } from "./env";
import { failureWords, NOT_OUR_FAULT } from "./failures";
import { margin, priceSql } from "./lifecycle";
import { selling, WEBHOOK_FAILED, WEBHOOK_REFUSED } from "./payments";
import { PROBE_FAILURE_SECONDS } from "./probe";
import { recent } from "./ratelimit";

const HOUR = 60 * 60;
const DAY = 24 * HOUR;
/** Probes failing for this many videos, asked by this many people, are the engine's fault and not a video's or a person's. */
const PROBE_VIDEOS = 3;
const PROBE_PEOPLE = 2;
/** In the last hour: at least this many jobs of ours failed, and they are at least this share of those that ended. */
const FAILED_AT_LEAST = 3;
const FAILED_PERCENT = 30;
/** The database's size is told of at these shares of its limit, the higher first: at its limit every write fails. */
const DATABASE_PERCENT = [80, 60];
/** Fewer credits absorbed in a day than this are not worth a mail, whatever share they are. */
const OVERRUN_AT_LEAST = 20;
/** Refused payment messages in an hour (anyone can send one), and abandoned checkouts in a day with no message at all. */
const REFUSED_AT_LEAST = 3;
const SILENT_CHECKOUTS = 3;

/**
 * Jobs that have waited too long for a machine. One that waits because its owner already has as many running as one
 * person may, or has reached the account's own cost cap, is as it should be.
 */
export async function waitingTooLong(env: Env): Promise<{ waiting: number; oldestSeconds: number }> {
  const at = now();
  const row = await env.DB.prepare(
    `SELECT COUNT(*) AS waiting, MIN(j.created_at) AS oldest FROM jobs j
     WHERE j.status = 'queued' AND j.created_at <= ?1
       AND (SELECT COUNT(*) FROM jobs r WHERE r.user_id = j.user_id AND r.status IN ('starting', 'running')) < ?2
       AND ${userSpentSql(env, "j.user_id", "?3")} < ${userCapSql("j.user_id", "?4", "?5")}`,
  )
    .bind(at - watchLimits(env).queueMinutes * 60, limits(env).maxRunningPerUser, at, ...userCapsMicro(env))
    .first<{ waiting: number; oldest: number | null }>();
  return { waiting: row!.waiting, oldestSeconds: row!.oldest === null ? 0 : at - row!.oldest };
}

async function alertOnQueue(env: Env): Promise<void> {
  const { waiting, oldestSeconds } = await waitingTooLong(env);
  if (!waiting) return;
  const minutes = Math.floor(oldestSeconds / 60);
  await raise(env, "queue_wait", HOUR, { waiting, oldestSeconds }, () =>
    alertEmail(env.APP_URL, "videos are waiting too long", [`${waiting} job(s) have waited over ${watchLimits(env).queueMinutes} minutes; the oldest ${minutes} minutes.`]),
  );
}

/** Failed jobs since `since`, counted by our own words for why; `people`: how many accounts they are from. */
async function failures(env: Env, since: number): Promise<{ code: string; n: number; people: number }[]> {
  const { results } = await env.DB.prepare(
    `SELECT COALESCE(json_extract(error_json, '$.code'), '') AS code, COUNT(*) AS n, COUNT(DISTINCT user_id) AS people FROM jobs
     WHERE status = 'failed' AND finished_at > ?1 GROUP BY 1`,
  )
    .bind(since)
    .all<{ code: string; n: number; people: number }>();
  // What the engine writes as a code is its own text: only codes we know are passed on.
  const counted = new Map<string, { code: string; n: number; people: number }>();
  for (const { code, n, people } of results) {
    const known = failureWords(code).code;
    const sum = counted.get(known) ?? { code: known, n: 0, people: 0 };
    counted.set(known, { code: known, n: sum.n + n, people: sum.people + people });
  }
  return [...counted.values()].sort((a, b) => b.n - a.n);
}

const listed = (found: { code: string; n: number }[]) => found.map(({ code, n }) => `${code} ${n}`).join(", ");

async function alertOnFailures(env: Env): Promise<void> {
  const since = now() - HOUR;
  const ours = (await failures(env, since))
    .filter(({ code }) => !NOT_OUR_FAULT.includes(code))
    // Dull videos give no clips too: one person's count once. Many people's say that picking is broken.
    .map((found) => (found.code === "no_picks" ? { ...found, n: found.people } : found));
  const failed = ours.reduce((sum, { n }) => sum + n, 0);
  if (failed < FAILED_AT_LEAST) return;
  const done = (await env.DB.prepare("SELECT COUNT(*) AS n FROM jobs WHERE status = 'done' AND finished_at > ?1").bind(since).first<{ n: number }>())!.n;
  if (failed * 100 < (done + failed) * FAILED_PERCENT) return;
  await raise(env, "failure_rate", HOUR, { failed, done }, () =>
    alertEmail(env.APP_URL, "many jobs are failing", [`In the last hour ${failed} job(s) failed and ${done} finished well.`, `By reason: ${listed(ours)}.`]),
  );
}

/** The address that starts jobs silent twice in a row, or probes lately unanswered for several videos and people. */
export async function engineTrouble(env: Env, { engine }: Checks): Promise<{ engine: boolean; probes: boolean; probeFails: number }> {
  const failed = (await env.DB.prepare(
    "SELECT COUNT(*) AS n, COUNT(DISTINCT video) AS videos, COUNT(DISTINCT user_id) AS people FROM probe_failures WHERE at > ?1",
  )
    .bind(now() - PROBE_FAILURE_SECONDS)
    .first<{ n: number; videos: number; people: number }>())!;
  return {
    engine: watchLimits(env).engineCheckMinutes > 0 && (engine?.fails ?? 0) >= 2,
    probes: failed.videos >= PROBE_VIDEOS && failed.people >= PROBE_PEOPLE,
    probeFails: failed.n,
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
  const { engine, probes } = await engineTrouble(env, checks);
  if (!engine && !probes) return;
  await raise(env, "engine_down", HOUR, { engine, probes }, () =>
    alertEmail(env.APP_URL, "the engine is not answering", [
      engine ? "Modal did not answer at the address that starts jobs, twice in a row." : "Video checks (probe) by several people got no answer from the engine.",
    ]),
  );
}

/** Raises `database_size_<percent>` once a day. D1 says the database's size with every answer. */
async function alertOnDatabase(env: Env): Promise<void> {
  const bytes = (await env.DB.prepare("SELECT 1").run()).meta.size_after;
  const limit = watchLimits(env).databaseLimitBytes;
  const percent = DATABASE_PERCENT.find((level) => bytes >= (limit * level) / 100);
  if (percent === undefined) return;
  const gb = (size: number) => (size / 1e9).toFixed(2);
  await raise(env, `database_size_${percent}`, DAY, { percent, bytes, limit }, () =>
    alertEmail(env.APP_URL, percent >= 80 ? "the database is nearly full" : "the database is filling up", [
      `The database holds ${gb(bytes)} GB of the ${gb(limit)} GB it may: over ${percent}%. At the limit every write fails: sign-ups, jobs and credits too.`,
    ]),
  );
}

/**
 * What the last day's jobs cost above what their owners were quoted. Nobody is charged it (lifecycle.ts), so a rising
 * share means the estimates are wrong or somebody has found a way to make us pay. Looked at once an hour.
 */
async function alertOnOverruns(env: Env): Promise<void> {
  const at = now();
  if (((await readChecks(env)).overrun?.at ?? 0) > at - HOUR) return;
  await note(env, "overrun", true);
  const row = (await env.DB.prepare(
    `SELECT COALESCE(SUM(quoted), 0) AS quoted, COALESCE(SUM(MAX(0, price - quoted)), 0) AS over, COALESCE(SUM(price > quoted), 0) AS jobs FROM
       (SELECT j.estimate_credits AS quoted, ${priceSql(env, "j.id", "?2")} AS price FROM jobs j
        WHERE j.status IN ('done', 'failed', 'cancelled') AND j.finished_at > ?1
          AND EXISTS (SELECT 1 FROM credit_ledger l WHERE l.job_id = j.id AND l.kind = 'charge'))`,
  )
    .bind(at - DAY, margin(env))
    .first<{ quoted: number; over: number; jobs: number }>())!;
  if (row.over < OVERRUN_AT_LEAST || row.over * 100 <= row.quoted * watchLimits(env).overrunPercent) return;
  await raise(env, "charge_overrun", DAY, row, () =>
    alertEmail(env.APP_URL, "jobs are costing more than quoted", [
      `In the last day ${row.jobs} job(s) cost ${row.over} credits more than their quotes of ${row.quoted} credits together. Nobody was charged the difference.`,
    ]),
  );
}

/** Payment messages that cannot be taken: paid credits would not arrive, and refunds would not be taken back. */
async function alertOnPayments(env: Env): Promise<void> {
  const failed = await recent(env.DB, WEBHOOK_FAILED, HOUR);
  if (failed) {
    await raise(env, "payments_failing", HOUR, { failed }, () =>
      alertEmail(env.APP_URL, "a payment message could not be handled", [
        `${failed} signed message(s) from Dodo failed in the last hour (the webhook answered an error). Someone may have paid and got nothing. Check DODO_API_KEY and Dodo's status; Dodo sends each again for a while.`,
      ]),
    );
  }
  const refused = await recent(env.DB, WEBHOOK_REFUSED, HOUR);
  if (refused >= REFUSED_AT_LEAST) {
    await raise(env, "payments_refused", HOUR, { refused }, () =>
      alertEmail(env.APP_URL, "payment webhook signatures are being refused", [
        `${refused} message(s) to the payment webhook had a wrong signature in the last hour. If they are Dodo's (its dashboard shows failed deliveries), DODO_WEBHOOK_SECRET is out of date.`,
      ]),
    );
  }
  if (!selling(env)) return;
  const at = now();
  const quiet = (await env.DB.prepare(
    `SELECT (SELECT COUNT(*) FROM checkouts c WHERE c.created_at > ?1 AND c.created_at <= ?2 AND NOT EXISTS (SELECT 1 FROM payments p WHERE p.session_id = c.session_id)) AS checkouts,
       (SELECT COUNT(*) FROM payment_events WHERE at > ?1) AS events`,
  )
    .bind(at - DAY, at - HOUR)
    .first<{ checkouts: number; events: number }>())!;
  if (quiet.events || quiet.checkouts < SILENT_CHECKOUTS) return;
  await raise(env, "payments_silent", DAY, quiet, () =>
    alertEmail(env.APP_URL, "no payment webhook has arrived", [
      `${quiet.checkouts} checkouts were opened in the last day and no message came from Dodo at all. Perhaps nobody finished paying; perhaps the webhook's address in Dodo is wrong.`,
    ]),
  );
}

async function alertOnStorage(env: Env): Promise<void> {
  const { bytes } = (await env.DB.prepare("SELECT COALESCE(SUM(size), 0) AS bytes FROM uploads").first<{ bytes: number }>())!;
  const limit = watchLimits(env).storageAlertBytes;
  if (bytes <= limit) return;
  const gb = (size: number) => Math.round(size / 1e9);
  await raise(env, "upload_storage", DAY, { bytes, limit }, () =>
    alertEmail(env.APP_URL, "uploads are taking much storage", [`The uploads kept and unfinished take ${gb(bytes)} GB, over the ${gb(limit)} GB alert.`]),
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
  const email = () =>
    summaryEmail(env.APP_URL, `${counts.jobs} jobs, ${counts.failed} failed`, [
      `Jobs: ${counts.jobs} new, ${counts.done} done, ${counts.failed} failed, ${counts.cancelled} cancelled. Now ${counts.running} running, ${counts.queued} waiting.`,
      why.length ? `Failures by reason: ${listed(why)}.` : "No failures.",
      `Clips delivered: ${counts.clips}.`,
      `Spent: ${usd.toFixed(2)} USD of the ${capUsd} USD daily cap.`,
      `Sign-ups: ${counts.signups} new, ${counts.confirmed} confirmed.`,
    ]);
  await raise(env, "daily_summary", DAY, { ...counts, usd }, email, due);
}

/** Each look on its own, so that one that fails does not hide the others; the first failure is thrown after them. */
export async function watch(env: Env): Promise<void> {
  let failed: unknown;
  for (const look of [() => note(env, "cron", true), () => checkEngine(env), () => alertOnQueue(env), () => alertOnFailures(env), () => alertOnDatabase(env), () => alertOnOverruns(env), () => alertOnPayments(env), () => alertOnStorage(env), () => dailySummary(env)]) {
    try {
      await look();
    } catch (error) {
      failed ??= error;
    }
  }
  if (failed) throw failed;
}
