// The money. 1 credit = 1 US cent of what the person is charged. The ledger is the only record: what can be spent is
// SUM(delta), a job's hold is a negative row that its release cancels out, and a trigger keeps the sum from going below zero.
import { hmacHex, sha256Hex } from "./crypto";
import { limits, now, type Env } from "./env";
import { json, Problem, type Context } from "./http";
import { requireUser } from "./session";

/** Held for jobs that have not ended. `?1` is the user. */
export const HELD_SQL = `(SELECT COALESCE(-SUM(h.delta), 0) FROM credit_ledger h WHERE h.user_id = ?1 AND h.kind = 'hold'
  AND NOT EXISTS (SELECT 1 FROM credit_ledger r WHERE r.job_id = h.job_id AND r.kind = 'release'))`;

/** What can be spent now. `?1` is the user. */
export const FREE_SQL = "(SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE user_id = ?1)";

export async function balances(env: Env, userId: string): Promise<{ free: number; held: number }> {
  const row = await env.DB.prepare(`SELECT ${FREE_SQL} AS free, ${HELD_SQL} AS held`).bind(userId).first<{ free: number; held: number }>();
  return row!;
}

/** `GET /api/credits`: `balance` includes what is held, as the self-hosted gateway has always answered. */
export async function getCredits(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env } = context;
  const { free, held } = await balances(env, user.id);
  const { results } = await env.DB.prepare(
    `SELECT id, delta, kind, job_id, detail_json, created_at FROM credit_ledger
     WHERE user_id = ?1 AND kind NOT IN ('hold', 'release') ORDER BY id DESC LIMIT 50`,
  )
    .bind(user.id)
    .all<{ id: number; delta: number; kind: string; job_id: string | null; detail_json: string; created_at: number }>();
  const history = results.map(({ detail_json, ...row }) => ({ ...row, detail: JSON.parse(detail_json) as unknown }));
  return json({ balance: free + held, held, daily_cap: limits(env).dailyCap, history });
}

export const outOfCredits = (balance: number, needed: number) =>
  new Problem(402, "out_of_credits", "Out of credits.", `This video needs about ${needed} credits; you have ${balance}.`, { balance, needed });

/**
 * The welcome credits of a confirmed account, once ever for an address: the ledger row outlives a deleted account, and
 * its key is a hash of the address. To be put in the same batch as the statement that confirms the address.
 */
export async function signupGrant(env: Env, user: { id: string; email: string }): Promise<D1PreparedStatement> {
  const address = env.SIGNUP_HASH_SECRET ? await hmacHex(env.SIGNUP_HASH_SECRET, user.email) : await sha256Hex(user.email);
  return env.DB.prepare(
    `INSERT INTO credit_ledger (user_id, delta, kind, key, created_at)
     SELECT id, ?2, 'signup', ?3, ?4 FROM users WHERE id = ?1 AND verified_at IS NOT NULL AND CAST(?2 AS INTEGER) > 0
     ON CONFLICT(key) DO NOTHING`,
  ).bind(user.id, limits(env).signupCredits, `signup:${address}`, now());
}
