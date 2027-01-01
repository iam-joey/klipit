// The daily cost caps, in all and per account: what the engine reports it spent in the last 24 hours, plus what the jobs
// that may still be spending are expected to cost, plus the probes. At a cap no job is taken or started; before the one in all
// is reached the founder is told, so that the product does not stop without anybody knowing.
import { raise } from "./alerts";
import { sha256Hex } from "./crypto";
import { costAlertEmail } from "./emails";
import { limits, now, watchLimits, type Env } from "./env";
import { MAX_JOB_MICRO_USD } from "./pricing";

const DAY = 24 * 60 * 60;
/** Percentages of the cap at which the alert is raised, the highest first. */
const ALERT_AT = [100, 80];
/** What one probe is taken to cost: a few seconds of a machine, and the proxy. */
const PROBE_MICRO_USD = 2_000;

/** Running, being started, or cancelled and perhaps not yet stopped. `r` is the job, `now` the time now. */
export const onAMachine = (r: string, now: string) => `(${r}.status IN ('starting', 'running') OR ${r}.stopping_until > ${now})`;

/** The name under which `rate_events` counts every probe. */
export const probeKey = () => sha256Hex("probe:all");

/** Millionths of a dollar one held credit stands for: the hold is the expected cost times the margin, in cents. */
const microPerCredit = (env: Env) => Math.round(10_000 / (limits(env).margin || 1));

/**
 * What the jobs that may still be spending can cost beyond what has been reported for them: those running, and those
 * cancelled that the engine has not been heard from since (`stopping_until` still set), for as long as a step may be
 * silent. That is longer than a cancelled job keeps its place among the running.
 */
const stillToComeSql = (env: Env, now: string, whose = "") => `(SELECT COALESCE(SUM(MAX(0,
    MIN(r.estimate_credits * ${microPerCredit(env)}, ${MAX_JOB_MICRO_USD}) - (SELECT COALESCE(SUM(cost_microusd), 0) FROM job_events WHERE job_id = r.id))), 0)
  FROM jobs r WHERE (r.status IN ('starting', 'running')
    OR (r.stopping_until IS NOT NULL AND r.finished_at > ${now} - ${Math.round(watchLimits(env).stuckMinutes * 60)}))${whose})`;

/**
 * Writes down, as spent, what one account's running jobs may still cost: for a deletion, which takes the jobs away. The
 * engine's next word of them is answered 404, and stops them.
 */
export const stillToCome = (env: Env, userId: string) =>
  env.DB.prepare(
    `INSERT OR IGNORE INTO job_events (job_id, seq, type, cost_microusd, created_at)
     SELECT r.id, -1, 'deleted', MAX(0, MIN(r.estimate_credits * ${microPerCredit(env)}, ${MAX_JOB_MICRO_USD}) - (SELECT COALESCE(SUM(cost_microusd), 0) FROM job_events WHERE job_id = r.id)), ?2
     FROM jobs r WHERE r.user_id = ?1 AND (r.status IN ('starting', 'running') OR r.stopping_until > ?2)`,
  ).bind(userId, now());

/** Everything that counts against the cap in all, in millionths of a dollar. The arguments are the placeholders. */
export const spentSql = (env: Env, now: string, probes: string) => `(
  (SELECT COALESCE(SUM(micro), 0) FROM
    (SELECT MIN(SUM(cost_microusd), ${MAX_JOB_MICRO_USD}) AS micro FROM job_events WHERE created_at > ${now} - ${DAY} GROUP BY job_id))
  + ${stillToComeSql(env, now)}
  + (SELECT COUNT(*) * ${PROBE_MICRO_USD} FROM rate_events WHERE key = ${probes} AND at > ${now} - ${DAY}))`;

/**
 * The same for one account, failed and cancelled jobs included: none of them is free to us. Only jobs started in the last
 * two days are looked at: one started before that has long been silent.
 */
export const userSpentSql = (env: Env, user: string, now: string) => `(
  (SELECT COALESCE(SUM(MIN(COALESCE((SELECT SUM(cost_microusd) FROM job_events WHERE job_id = o.id AND created_at > ${now} - ${DAY}), 0),
      ${MAX_JOB_MICRO_USD})), 0)
    FROM jobs o WHERE o.user_id = ${user} AND o.admitted_at > ${now} - ${2 * DAY})
  + ${stillToComeSql(env, now, ` AND r.user_id = ${user}`)})`;

/**
 * The account's own cap in millionths of a dollar. One that has only its welcome credits gets the small one; credits
 * paid for lift it. Those are payments and what the founder adds by hand, less what is taken back (a refunded or disputed
 * payment, a correction); a refund of a job only gives back what was charged and does not count.
 */
export const userCapSql = (user: string, newCap: string, cap: string) =>
  `(CASE WHEN (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger
      WHERE user_id = ${user} AND kind = 'grant' AND json_extract(detail_json, '$.refund') IS NULL) > 0
    THEN ${cap} ELSE ${newCap} END)`;

export const userCapsMicro = (env: Env) => {
  const { newUserDailyCostCapUsd, userDailyCostCapUsd } = limits(env);
  return [Math.round(newUserDailyCostCapUsd * 1_000_000), Math.round(userDailyCostCapUsd * 1_000_000)] as const;
};

export async function spentToday(env: Env): Promise<number> {
  const row = await env.DB.prepare(`SELECT ${spentSql(env, "?1", "?2")} AS micro`)
    .bind(now(), await probeKey())
    .first<{ micro: number }>();
  return row!.micro / 1_000_000;
}

export async function userAtCap(env: Env, userId: string): Promise<boolean> {
  const row = await env.DB.prepare(`SELECT ${userSpentSql(env, "?1", "?2")} >= ${userCapSql("?1", "?3", "?4")} AS full`)
    .bind(userId, now(), ...userCapsMicro(env))
    .first<{ full: number }>();
  return row!.full === 1;
}

export async function probesToday(env: Env): Promise<number> {
  const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM rate_events WHERE key = ?1 AND at > ?2")
    .bind(await probeKey(), now() - DAY)
    .first<{ n: number }>();
  return row!.n;
}

/** Raises `daily_cost` once a day for each level. */
export async function alertOnCost(env: Env): Promise<void> {
  const capUsd = limits(env).dailyCostCapUsd;
  const usd = await spentToday(env);
  const percent = ALERT_AT.find((level) => usd >= (capUsd * level) / 100);
  if (percent === undefined) return;
  await raise(env, `daily_cost_${percent}`, DAY, { percent, usd, capUsd }, () => costAlertEmail(env.APP_URL, percent, usd, capUsd));
}
