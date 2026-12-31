// The money. 1 credit = 1 US cent of what the person is charged. The ledger is the only record: what can be spent is
// SUM(delta), a job's hold is a negative row that its release cancels out, and a trigger keeps the sum from going below zero.
import { hmacHex } from "./crypto";
import { isDisposable, mailbox } from "./disposable";
import { limits, now, secretIsGood, type Env } from "./env";
import { json, Problem, type Context } from "./http";
import { offers, owedCredits } from "./payments";
import { requireUser } from "./session";

/** Held for jobs that have not ended. `?1` is the user. */
export const HELD_SQL = "(SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE user_id = ?1 AND kind IN ('hold', 'release'))";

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
  // Not `detail_json`: what a job cost us is ours to know.
  const { results: history } = await env.DB.prepare(
    `SELECT id, delta, kind, job_id, created_at FROM credit_ledger
     WHERE user_id = ?1 AND kind NOT IN ('hold', 'release') AND delta <> 0 ORDER BY id DESC LIMIT 50`,
  )
    .bind(user.id)
    .all();
  // `packs` is empty while nothing is sold.
  return json({ balance: free + held, held, daily_cap: limits(env).dailyCap, history, packs: offers(env), owed: await owedCredits(env, user.id) });
}

export const outOfCredits = (balance: number, needed: number) =>
  new Problem(402, "out_of_credits", "Out of credits.", `This video needs about ${needed} credits; you have ${balance}.`, { balance, needed });

/** For what costs us before any hold is taken (a look at a link, an upload): refused to an account with nothing to spend. */
export async function needsCredits(env: Env, userId: string): Promise<void> {
  const { free } = await balances(env, userId);
  if (free <= 0) throw new Problem(402, "out_of_credits", "Out of credits.", "Add credits to go on.", { balance: free, needed: 1 });
}

/** Welcome credits handed out to everybody in the day since `since` (SQL). */
export const signupGivenSql = (since: string) =>
  `(SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE kind = 'signup' AND created_at > ${since})`;

/**
 * The welcome credits of a confirmed account, once ever for a mailbox: the ledger row outlives a deleted account, and
 * its key is a hash of the address. None for a throwaway address, or once the day's total for everybody is handed out.
 * To be put in the same batch as the statement that confirms the address.
 */
export async function signupGrant(env: Env, user: { id: string; email: string }): Promise<D1PreparedStatement> {
  if (!secretIsGood(env.SIGNUP_HASH_SECRET)) {
    console.error("SIGNUP_HASH_SECRET is missing or shorter than 32 characters: no address can be confirmed");
    throw new Problem(503, "service_down", "Clipkit cannot confirm addresses right now.", "Try again later.");
  }
  const address = await hmacHex(env.SIGNUP_HASH_SECRET, mailbox(user.email));
  const { signupCredits, signupCreditsDailyCap } = limits(env);
  return env.DB.prepare(
    `INSERT INTO credit_ledger (user_id, delta, kind, key, created_at)
     SELECT id, ?2, 'signup', ?3, ?4 FROM users WHERE id = ?1 AND verified_at IS NOT NULL AND CAST(?2 AS INTEGER) > 0
       AND ${signupGivenSql("?4 - 86400")} + ?2 <= ?5 AND NOT EXISTS (SELECT 1 FROM credit_ledger WHERE key = ?3)`,
  ).bind(user.id, isDisposable(user.email) ? 0 : signupCredits, `signup:${address}`, now(), signupCreditsDailyCap);
}
