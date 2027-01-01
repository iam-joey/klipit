// The founder's tools (tools/admin): invite codes, granting and refunding credits, looking a person up, disabling and
// deleting an account. `POST /internal/admin/:action` with `Authorization: Bearer <ADMIN_SECRET>`, behind the same door
// as the metrics (`requireAdmin`, admin.ts). Every action leaves an audit row.
import { requireAdmin } from "./admin";
import { admit } from "./admission";
import { audit } from "./audit";
import { balances } from "./credits";
import { randomHex } from "./crypto";
import { deleteAccount, deleteAgain } from "./deletion";
import { now, type Env } from "./env";
import { badInput, json, notFound, Problem, readJson, text, type Context } from "./http";
import { ACTIVE, finishJob } from "./lifecycle";
import { owedCredits } from "./payments";
import { scrub } from "./scrub";

/** The most one grant or correction moves: 1,000 USD. A larger number is a slip of the finger. */
const MOST_CREDITS = 100_000;

type Body = Record<string, unknown>;

const conflict = (message: string) => new Problem(409, "bad_input", message);

interface Person {
  id: string;
  email: string;
  created_at: number;
  verified_at: number | null;
  disabled: number;
  invite_code: string | null;
}

/** By `user`: an address or an id. */
export async function person(env: Env, body: Body): Promise<Person> {
  const who = text(body.user).trim().toLowerCase();
  const found = who
    ? await env.DB.prepare("SELECT id, email, created_at, verified_at, disabled, invite_code FROM users WHERE id = ?1 OR email = ?1").bind(who).first<Person>()
    : null;
  if (!found) throw new Problem(404, "not_found", "There is no such account.");
  return found;
}

/** Why, kept with the money; and a reference of the caller's, so that asking twice moves it once. */
function reasonAndRef(body: Body): { reason: string; ref: string } {
  const reason = text(body.reason).trim();
  const ref = text(body.ref);
  if (!reason || reason.length > 200) throw badInput("Say why, in at most 200 characters (reason).");
  if (!/^[A-Za-z0-9._:-]{1,80}$/.test(ref)) throw badInput("Give a reference of letters, digits, . _ : - (ref).");
  // A note is kept and shown for years: an address or a file's name typed into it is blanked.
  return { reason: scrub(reason), ref };
}

function whole(value: unknown, fallback: number, most: number, name: string): number {
  if (value === undefined) return fallback;
  if (!Number.isInteger(value) || (value as number) < 1 || (value as number) > most) throw badInput(`${name} is a whole number from 1 to ${most}.`);
  return value as number;
}

async function invite(env: Env, body: Body) {
  const code = body.code === undefined ? `clip-${randomHex(8)}` : text(body.code);
  if (!/^[A-Za-z0-9_-]{4,100}$/.test(code)) throw badInput("A code is 4 to 100 letters, digits, _ or -.");
  const maxUses = whole(body.maxUses, 1, 10_000, "maxUses");
  const expiresAt = body.days === undefined ? null : now() + whole(body.days, 0, 365, "days") * 86400;
  const made = await env.DB.prepare("INSERT INTO invites (code, max_uses, expires_at, created_at, note) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(code) DO NOTHING")
    .bind(code, maxUses, expiresAt, now(), scrub(text(body.note).slice(0, 200)) || null)
    .run();
  if (!made.meta.changes) throw conflict("That code exists already.");
  await audit(env, "admin_invite", null);
  return { code, maxUses, expiresAt };
}

async function invites(env: Env) {
  const { results } = await env.DB.prepare("SELECT code, uses, max_uses, expires_at, created_at, note FROM invites ORDER BY created_at DESC, rowid DESC LIMIT 100").all();
  // These codes open sign-up: who read them is kept too.
  await audit(env, "admin_invites", null);
  return { invites: results };
}

interface JobSeen {
  id: string;
  kind: string;
  status: string;
  created_at: number;
  finished_at: number | null;
  source: string | null;
  title: string | null;
  error: string | null;
  charged: number;
  refunded: number;
  cost_usd: number;
  clips: number;
}

/** What a job was charged and what of that was given back. `j` is the job. */
const CHARGED = "(SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE job_id = j.id AND kind = 'charge')";
const REFUNDED = "(SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE job_id = j.id AND kind = 'grant')";

export async function user(env: Env, body: Body, account?: string) {
  const found = await person(env, body);
  const { free, held } = await balances(env, found.id);
  const { results: jobs } = await env.DB.prepare(
    `SELECT j.id, j.kind, j.status, j.created_at, j.finished_at, json_extract(j.source_json, '$.type') AS source,
       json_extract(j.source_json, '$.title') AS title, json_extract(j.error_json, '$.code') AS error,
       ${CHARGED} AS charged, ${REFUNDED} AS refunded,
       (SELECT COALESCE(SUM(cost_microusd), 0) / 1000000.0 FROM job_events e WHERE e.job_id = j.id) AS cost_usd,
       (SELECT COUNT(*) FROM clips c WHERE c.job_id = j.id) AS clips
     FROM jobs j WHERE j.user_id = ?1 ORDER BY j.created_at DESC, j.rowid DESC LIMIT 50`,
  )
    .bind(found.id)
    .all<JobSeen>();
  const { results: ledger } = await env.DB.prepare(
    "SELECT delta, kind, job_id, detail_json, created_at FROM credit_ledger WHERE user_id = ?1 AND kind NOT IN ('hold', 'release') ORDER BY id DESC LIMIT 20",
  )
    .bind(found.id)
    .all<{ delta: number; kind: string; job_id: string | null; detail_json: string; created_at: number }>();
  const { results: payments } = await env.DB.prepare(
    "SELECT id, credits, total_cents, refunded_cents, currency, created_at FROM payments WHERE user_id = ?1 ORDER BY created_at DESC LIMIT 20",
  )
    .bind(found.id)
    .all<{ id: string; credits: number; total_cents: number; refunded_cents: number; currency: string; created_at: number }>();
  await audit(env, "admin_lookup", found.id, account);
  return { user: found, balance: free + held, held, owed: await owedCredits(env, found.id), jobs, ledger, payments };
}

/** The most credits the website's admin page adds in 24 hours, all admins together. The tool has no such limit. */
export const WEB_GRANTS_A_DAY = 20_000;

/** A row of the ledger under this key has already been written: the same request, sent twice at once. */
const sameAtOnce = (error: unknown) => String(error).includes("ledger_is_append_only");

/**
 * Adds credits, or with a negative number takes back free ones (a correction: the ledger is only added to). `account`:
 * the admin's own account, where it was done from the website (adminWeb.ts).
 */
export async function grant(env: Env, body: Body, account?: string) {
  const found = await person(env, body);
  const { reason, ref } = reasonAndRef(body);
  const credits = body.credits;
  if (!Number.isInteger(credits) || credits === 0 || Math.abs(credits as number) > MOST_CREDITS) {
    throw badInput(`credits is a whole number, not 0, of at most ${MOST_CREDITS} (1 credit = 1 US cent).`);
  }
  const key = `admin:grant:${ref}`;
  /** Whether it has been done already; throws when the reference was used for something else. */
  const done = async () => {
    const row = await env.DB.prepare("SELECT user_id, delta FROM credit_ledger WHERE key = ?1").bind(key).first<{ user_id: string; delta: number }>();
    if (row && (row.user_id !== found.id || row.delta !== credits)) throw conflict("That reference was used for something else.");
    return Boolean(row);
  };
  let added = false;
  if (!(await done())) {
    try {
      // The day's total is in the statement itself, so that many at once cannot pass it.
      const made = await env.DB.prepare(
        `INSERT INTO credit_ledger (user_id, delta, kind, key, detail_json, created_at)
         SELECT ?1, ?2, 'grant', ?3, ?4, ?5 WHERE ?2 < 0 OR ?6 = 0 OR ?2 + (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger
           WHERE kind = 'grant' AND key LIKE 'admin:grant:%' AND delta > 0 AND created_at > ?5 - 86400 AND json_extract(detail_json, '$.account') IS NOT NULL) <= ?7`,
      )
        .bind(found.id, credits, key, JSON.stringify({ by: "admin", ...(account && { account }), reason }), now(), account ? 1 : 0, WEB_GRANTS_A_DAY)
        .run();
      added = made.meta.changes > 0;
    } catch (error) {
      if (String(error).includes("insufficient_credits")) throw conflict(`They have only ${(await balances(env, found.id)).free} free credits.`);
      if (!sameAtOnce(error)) throw error;
    }
    if (added) await audit(env, "admin_grant", found.id, account);
    else if (!(await done())) throw conflict(`The admin page adds at most ${WEB_GRANTS_A_DAY} credits in 24 hours, and this would pass that.`);
  }
  const { free, held } = await balances(env, found.id);
  return { userId: found.id, credits: credits as number, already: !added, balance: free + held };
}

/** Gives back what a job was charged, all or part, never more in all than was charged. */
async function refund(env: Env, body: Body) {
  const { reason, ref } = reasonAndRef(body);
  const jobId = text(body.jobId);
  const job = await env.DB.prepare(`SELECT j.user_id, ${CHARGED} - ${REFUNDED} AS refundable FROM jobs j WHERE j.id = ?1`)
    .bind(jobId)
    .first<{ user_id: string; refundable: number }>();
  if (!job) throw new Problem(404, "not_found", "There is no such job.");
  const key = `admin:refund:${ref}`;
  const before = await env.DB.prepare("SELECT job_id, delta FROM credit_ledger WHERE key = ?1").bind(key).first<{ job_id: string; delta: number }>();
  if (before) {
    if (before.job_id !== jobId || (body.credits !== undefined && body.credits !== before.delta)) throw conflict("That reference was used for something else.");
    return { userId: job.user_id, jobId, credits: before.delta, already: true };
  }
  const credits = whole(body.credits, job.refundable, MOST_CREDITS, "credits");
  // The limit is in the statement itself, so that two refunds at once cannot give back more than was charged.
  const made = await env.DB.prepare(
    `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, detail_json, created_at)
     SELECT j.user_id, ?2, 'grant', j.id, ?3, ?4, ?5 FROM jobs j WHERE j.id = ?1 AND ?2 > 0 AND ?2 <= ${CHARGED} - ${REFUNDED}`,
  )
    .bind(jobId, credits, key, JSON.stringify({ by: "admin", refund: true, reason }), now())
    .run();
  if (!made.meta.changes) throw conflict(`At most ${Math.max(0, job.refundable)} credits can be given back for this job.`);
  await audit(env, "admin_refund", job.user_id);
  return { userId: job.user_id, jobId, credits, already: false };
}

/**
 * Starts an account's limit on unpaid cost again (jobs.ts, `lostTooMuch`): a grant of nothing, which marks the place in
 * the ledger that the count begins at.
 */
export async function unpaid(env: Env, body: Body, account?: string) {
  const found = await person(env, body);
  const { reason, ref } = reasonAndRef(body);
  const key = `admin:unpaid:${ref}`;
  const done = async () => {
    const row = await env.DB.prepare("SELECT user_id FROM credit_ledger WHERE key = ?1").bind(key).first<{ user_id: string }>();
    if (row && row.user_id !== found.id) throw conflict("That reference was used for something else.");
    return Boolean(row);
  };
  let added = false;
  if (!(await done())) {
    try {
      await env.DB.prepare(
        `INSERT INTO credit_ledger (user_id, delta, kind, key, detail_json, created_at)
         VALUES (?1, 0, 'grant', ?2, ?3, ?4)`,
      )
        .bind(found.id, key, JSON.stringify({ by: "admin", ...(account && { account }), unpaidReset: true, reason }), now())
        .run();
      added = true;
    } catch (error) {
      if (!sameAtOnce(error) || !(await done())) throw error;
    }
    if (added) await audit(env, "admin_unpaid", found.id, account);
  }
  return { userId: found.id, already: !added };
}

/** Shuts an account out: sessions and emailed links end, jobs are cancelled (their holds released). */
async function disable(env: Env, body: Body, ctx: ExecutionContext) {
  const found = await person(env, body);
  await env.DB.batch(
    ["UPDATE users SET disabled = 1 WHERE id = ?1", "DELETE FROM sessions WHERE user_id = ?1", "DELETE FROM email_tokens WHERE user_id = ?1"].map((sql) =>
      env.DB.prepare(sql).bind(found.id),
    ),
  );
  const { results } = await env.DB.prepare(`SELECT id FROM jobs WHERE user_id = ?1 AND status IN ${ACTIVE}`).bind(found.id).all<{ id: string }>();
  for (const job of results) await finishJob(env, job.id, "cancelled");
  await audit(env, "admin_disable", found.id);
  // Why is in the log, with ids only.
  console.warn("account disabled", JSON.stringify({ userId: found.id, reason: scrub(text(body.reason).slice(0, 200)) }));
  ctx.waitUntil(admit(env));
  return { userId: found.id, cancelled: results.length };
}

/** For a request by mail, or a disabled person: the account, its rows and its files, as `DELETE /api/me` does. */
async function remove(env: Env, body: Body, ctx: ExecutionContext) {
  const found = await person(env, body);
  // Said twice, so that a slip of the finger deletes nobody.
  if (text(body.confirm).trim().toLowerCase() !== found.email) throw badInput("Say the account's address again (confirm).");
  await deleteAccount(env, found.id);
  await audit(env, "admin_delete", found.id);
  ctx.waitUntil(admit(env));
  return { userId: found.id, deleted: true };
}

async function enable(env: Env, body: Body) {
  const found = await person(env, body);
  await env.DB.prepare("UPDATE users SET disabled = 0 WHERE id = ?1").bind(found.id).run();
  await audit(env, "admin_enable", found.id);
  return { userId: found.id };
}

/** After a restore: the accounts deleted since are deleted again, now and not at the next minute (tombstones.ts). */
async function deletions(env: Env) {
  return { deleted: await deleteAgain(env) };
}

const ACTIONS: Record<string, (env: Env, body: Body, ctx: ExecutionContext) => Promise<object>> = {
  invite,
  invites,
  user: (env, body) => user(env, body),
  grant: (env, body) => grant(env, body),
  refund,
  unpaid: (env, body) => unpaid(env, body),
  disable,
  enable,
  delete: remove,
  deletions,
};

export async function adminAction(context: Context): Promise<Response> {
  await requireAdmin(context);
  const { env, request, ctx, params } = context;
  const action = Object.hasOwn(ACTIONS, params.action!) ? ACTIONS[params.action!] : undefined;
  if (!action) throw notFound();
  return json(await action(env, await readJson(request), ctx));
}
