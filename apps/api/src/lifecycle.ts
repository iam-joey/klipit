// How a job ends. The end, the release of its hold and the charge are one transaction, so each happens once or not at all.
import { randomHex } from "./crypto";
import { FREE_SQL } from "./credits";
import { limits, now, type Env } from "./env";
import { MAX_JOB_MICRO_USD } from "./pricing";

export const ACTIVE = "('queued', 'starting', 'running')";

export type Ending = "done" | "failed" | "cancelled";

/**
 * The statements that end a job, for one `batch`. All of them look for the random mark written by the first one, which
 * only succeeds while the job is still going.
 */
export function finishStatements(env: Env, jobId: string, ending: Ending, error: object | null = null): D1PreparedStatement[] {
  const mark = randomHex(8);
  const at = now();
  const ended = "EXISTS (SELECT 1 FROM jobs WHERE id = ?1 AND finished_by = ?2)";
  const statements = [
    env.DB.prepare(
      `UPDATE jobs SET status = ?3, finished_by = ?2, finished_at = ?4, updated_at = ?4, error_json = ?5
       WHERE id = ?1 AND status IN ${ACTIVE}`,
    ).bind(jobId, mark, ending, at, error && JSON.stringify(error)),
    env.DB.prepare(
      `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
       SELECT user_id, -delta, 'release', job_id, 'job:' || job_id || ':release', ?3 FROM credit_ledger
       WHERE key = 'job:' || ?1 || ':hold' AND ${ended}
       ON CONFLICT(key) DO NOTHING`,
    ).bind(jobId, mark, at),
  ];

  // A finished job pays what it used. With CHARGE_DELIVERED_ON_FAILURE, so does a failed or cancelled one that already
  // delivered a clip, but never more than its hold.
  const deliveredOnly = ending !== "done";
  if (!deliveredOnly || env.CHARGE_DELIVERED_ON_FAILURE === "1") {
    const margin = Math.round(limits(env).margin * 100);
    // Whole numbers only: cost in millionths of a dollar x margin in hundredths / 1,000,000 = credits, rounded up.
    const price = `(SELECT (MIN(COALESCE(SUM(cost_microusd), 0), ${MAX_JOB_MICRO_USD}) * CAST(?3 AS INTEGER) + 999999) / 1000000 FROM job_events WHERE job_id = ?1)`;
    const free = FREE_SQL.replaceAll("?1", "j.user_id");
    const cap = deliveredOnly ? "j.estimate_credits" : price;
    const amount = `MIN(${price}, ${free}, ${cap})`;
    statements.push(
      env.DB.prepare(
        `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, detail_json, created_at)
         SELECT j.user_id, -${amount}, 'charge', j.id, 'job:' || j.id || ':charge',
           json_object('cost_usd', (SELECT SUM(cost_microusd) FROM job_events WHERE job_id = ?1) / 1000000.0, 'credits', ${price}), ?4
         FROM jobs j
         WHERE j.id = ?1 AND j.finished_by = ?2 AND ${amount} > 0
           ${deliveredOnly ? "AND EXISTS (SELECT 1 FROM clips WHERE job_id = j.id)" : ""}
         ON CONFLICT(key) DO NOTHING`,
      ).bind(jobId, mark, margin, at),
    );
  }
  return statements;
}

export async function finishJob(env: Env, jobId: string, ending: Ending, error: object | null = null): Promise<void> {
  await env.DB.batch(finishStatements(env, jobId, ending, error));
  await noteShortfall(env, jobId);
}

/** A job that cost more than the person had is written to the log for the founder; it is never owed. */
export async function noteShortfall(env: Env, jobId: string): Promise<void> {
  const row = await env.DB.prepare(
    `SELECT -delta AS charged, json_extract(detail_json, '$.credits') AS price FROM credit_ledger WHERE key = 'job:' || ?1 || ':charge'`,
  )
    .bind(jobId)
    .first<{ charged: number; price: number }>();
  if (row && row.price > row.charged) console.warn("shortfall", JSON.stringify({ jobId, price: row.price, charged: row.charged }));
}
