// The money of a job, and how it ends. A clip is paid for in the same transaction that delivers it; the end of the job, the
// release of its hold and the last charge are one transaction too. So each happens once or not at all.
import { randomHex } from "./crypto";
import { limits, now, type Env } from "./env";
import { OURS_ALONE } from "./failures";
import { MAX_JOB_MICRO_USD } from "./pricing";

/** The statuses of a job that has not ended. */
export const GOING = ["queued", "starting", "running"];
export const ACTIVE = `('${GOING.join("', '")}')`;

/** How long a cancelled job keeps its place among the running when the engine says nothing more. */
const STOPPING_SECONDS = 15 * 60;

export type Ending = "done" | "failed" | "cancelled";

/** What is still held for a job. `?1` is the job. */
export const JOB_HELD_SQL = "(SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE job_id = ?1 AND kind IN ('hold', 'release'))";
/** What job `?1` has been charged, in credits. The ledger outlives the clips, which are deleted after 30 days. */
export const CHARGED_SQL = "(SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE job_id = ?1 AND kind = 'charge')";
/** Millionths of a dollar the engine reported for the proxy. `job` is the job's id in the statement. */
const proxySql = (job: string) => `(SELECT COALESCE(SUM(CAST(ROUND(json_extract(line.value, '$.costUsd') * 1000000) AS INTEGER)), 0)
  FROM job_events e, json_each(e.usage_json) AS line WHERE e.job_id = ${job} AND json_extract(line.value, '$.kind') = 'proxy')`;
/**
 * What the person pays of what a job has cost so far, in credits: millionths of a dollar x margin in hundredths /
 * 1,000,000, rounded up. `job` is the job's id in the statement, `times` the margin in hundredths. With
 * `PROXY_COST_TO_USER=off` the proxy is ours to pay; the cost caps count it all the same.
 */
export const priceSql = (env: Env, job = "?1", times = "?2") => `(SELECT (MIN(COALESCE(SUM(cost_microusd), 0) - ${limits(env).proxyCostToUser ? "0" : proxySql(job)},
  ${MAX_JOB_MICRO_USD}) * CAST(${times} AS INTEGER) + 999999) / 1000000 FROM job_events WHERE job_id = ${job})`;

/** What the speech-to-text of job `?1` cost, times the margin in hundredths `times`, in credits, rounded up. */
const speechPriceSql = (times: string) => `(SELECT (MIN(COALESCE(SUM(CAST(ROUND(json_extract(line.value, '$.costUsd') * 1000000) AS INTEGER)), 0), ${MAX_JOB_MICRO_USD})
  * CAST(${times} AS INTEGER) + 999999) / 1000000 FROM job_events e, json_each(e.usage_json) AS line WHERE e.job_id = ?1 AND json_extract(line.value, '$.kind') = 'speech')`;

export const margin = (env: Env) => Math.round(limits(env).margin * 100);

/**
 * Charges what the job has cost and is not yet paid, for one `batch`, out of its own hold and nothing else: the hold is
 * the price the person was shown, and the most they pay. What a job costs above it is ours (watch.ts tells the founder
 * when that adds up). "Edit my video" has a fixed price (pricing.ts): all of its hold is charged once its video is there,
 * or, for a recording the engine had to cut short, `whole` credits of it (never less than what the speech-to-text of all
 * of it cost, times the margin: all its words are in the document), and the rest is given back when the job ends.
 * `part` names the charge (a clip, or the end); `only` is a condition on the job `j`, with `?5` bound to `value`.
 */
export function chargeStatements(env: Env, jobId: string, part: string, only: string, value: string | number, whole = Number.MAX_SAFE_INTEGER): D1PreparedStatement[] {
  // A whole recording is charged once, with its video: what is then left of the hold is not for the end of the job to take.
  const amount = `CASE WHEN j.kind = 'edit_full' AND EXISTS (SELECT 1 FROM clips WHERE job_id = j.id)
      THEN CASE WHEN ${CHARGED_SQL} > 0 THEN 0 ELSE MIN(MAX(?6, ${speechPriceSql("?2")}), ${JOB_HELD_SQL}) END
    ELSE MIN(${priceSql(env)} - ${CHARGED_SQL}, ${JOB_HELD_SQL}) END`;
  // A part is paid once: `ON CONFLICT` would be too late, as the never-negative trigger runs before it and would undo the
  // whole event.
  const unpaid = (job: string, at: string) => `NOT EXISTS (SELECT 1 FROM credit_ledger WHERE key = 'job:' || ${job} || ':charge:' || ${at})`;
  return [
    env.DB.prepare(
      `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
       SELECT j.user_id, ${amount}, 'release', j.id, 'job:' || j.id || ':release:' || ?3, ?4
       FROM jobs j WHERE j.id = ?1 AND ${only} AND ${unpaid("j.id", "?3")} AND ${amount} > 0`,
    ).bind(jobId, margin(env), part, now(), value, whole),
    // Exactly what was just taken out of the hold.
    env.DB.prepare(
      `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
       SELECT user_id, -delta, 'charge', job_id, 'job:' || job_id || ':charge:' || ?2, ?3
       FROM credit_ledger WHERE key = 'job:' || ?1 || ':release:' || ?2 AND ${unpaid("?1", "?2")}`,
    ).bind(jobId, part, now()),
  ];
}

/** Not charged though not "ours": a script our check dropped. It still counts towards what an account may cost unpaid. */
const NEVER_CHARGED = [...OURS_ALONE, "draft_dropped"];

/**
 * An AI edit, b-roll or a faceless video's script that failed, not through our own fault, after the model was paid for: it delivers nothing in parts,
 * so it is charged what it cost. `j` is the job.
 */
const PAID_AI_EDIT_SQL = `j.kind IN ('ai_edit', 'broll', 'hooks', 'faceless_script')
  AND COALESCE(json_extract(j.error_json, '$.code'), '') NOT IN (${NEVER_CHARGED.map((code) => `'${code}'`).join(", ")})
  AND EXISTS (SELECT 1 FROM job_events e, json_each(e.usage_json) AS line WHERE e.job_id = j.id
    AND json_extract(line.value, '$.kind') = 'ai' AND json_extract(line.value, '$.costUsd') > 0)`;

/**
 * A recording joined from several files that no video came of: its upload row (the job's id) goes with the job, so that it
 * takes no room, and what the engine wrote there, or still writes for a while, is purged (maintenance.ts). One whose video
 * was delivered before the job went wrong is kept: its edit is rendered from it.
 */
function dropJoined(env: Env, jobId: string, mark: string, at: number): D1PreparedStatement[] {
  const ended = `jobs WHERE id = ?1 AND finished_by = ?2 AND kind = 'edit_full' AND json_extract(source_json, '$.takes') IS NOT NULL
    AND NOT EXISTS (SELECT 1 FROM clips WHERE job_id = ?1)`;
  return [
    env.DB.prepare(`INSERT OR REPLACE INTO purges (prefix, until) SELECT 'u/' || user_id || '/uploads/' || id || '/', ?3 FROM ${ended}`).bind(jobId, mark, at + 24 * 60 * 60),
    env.DB.prepare(`DELETE FROM uploads WHERE id = ?1 AND EXISTS (SELECT 1 FROM ${ended})`).bind(jobId, mark),
  ];
}

/**
 * The statements that end a job, for one `batch`. Those after the first look for the random mark it writes, which only
 * succeeds while the job is still going (and, with `silentSince`, has said nothing since then). A job that ends badly pays
 * no more than for the clips it delivered, but for `PAID_AI_EDIT_SQL`.
 */
export function finishStatements(env: Env, jobId: string, ending: Ending, error: object | null = null, silentSince: number | null = null): D1PreparedStatement[] {
  const mark = randomHex(8);
  const at = now();
  const statements = [
    env.DB.prepare(
      `UPDATE jobs SET status = ?3, finished_by = ?2, finished_at = ?4, updated_at = ?4, error_json = ?5,
         stopping_until = CASE WHEN ?3 = 'cancelled' AND status IN ('starting', 'running') THEN ?4 + ${STOPPING_SECONDS} END
       WHERE id = ?1 AND status IN ${ACTIVE} AND (?6 IS NULL OR updated_at < ?6)`,
    ).bind(jobId, mark, ending, at, error && JSON.stringify(error), silentSince),
  ];
  if (ending !== "cancelled") {
    const only = ending === "done" ? "j.finished_by = ?5" : `j.finished_by = ?5 AND ${PAID_AI_EDIT_SQL}`;
    statements.push(...chargeStatements(env, jobId, "final", only, mark));
  }
  if (ending !== "done") statements.push(...dropJoined(env, jobId, mark, at));
  statements.push(
    env.DB.prepare(
      `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
       SELECT user_id, ${JOB_HELD_SQL}, 'release', id, 'job:' || id || ':release', ?3 FROM jobs
       WHERE id = ?1 AND finished_by = ?2 AND ${JOB_HELD_SQL} > 0
         AND NOT EXISTS (SELECT 1 FROM credit_ledger WHERE key = 'job:' || ?1 || ':release')`,
    ).bind(jobId, mark, at),
  );
  return statements;
}

/** Whether this call is the one that ended the job. */
export async function finishJob(env: Env, jobId: string, ending: Ending, error: object | null = null, silentSince: number | null = null): Promise<boolean> {
  const [ended] = await env.DB.batch(finishStatements(env, jobId, ending, error, silentSince));
  return ended!.meta.changes > 0;
}

/** A job that cost more than the person had is written to the log for the founder; it is never owed. */
export async function noteShortfall(env: Env, jobId: string): Promise<void> {
  const row = await env.DB.prepare(`SELECT ${priceSql(env)} AS price, ${CHARGED_SQL} AS charged`)
    .bind(jobId, margin(env))
    .first<{ price: number; charged: number }>();
  if (row && row.price > row.charged) console.warn("shortfall", JSON.stringify({ jobId, ...row }));
}
