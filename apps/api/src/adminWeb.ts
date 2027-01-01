// The website's admin page (/admin): numbers about the service, looking a person up, and the two things admin.mjs does
// most (granting credits, resetting the limit on cancelled jobs). Only for a signed-in account whose address is in
// ADMIN_EMAILS; to everybody else there is nothing here. Like all of /api it is also behind FRONT_SECRET where that is
// set (index.ts). Nothing it answers holds a secret, a key or a file's link.
import { grant, unpaid, user } from "./adminActions";
import { probesToday, spentToday } from "./costcap";
import { mailsToday } from "./email";
import { limits, now, type Env } from "./env";
import { blameWords, failureWords } from "./failures";
import { json, notFound, readJson, text, type Context } from "./http";
import { currentUser, type User } from "./session";

const DAY = 24 * 60 * 60;
/** How many of the newest sign-ups and failures are listed. */
const LISTED = 10;

/** The admin's account, or the answer any unknown address gets. Only a confirmed address has a session. */
async function requireAdminAccount({ env, request }: Context): Promise<User> {
  const admins = (env.ADMIN_EMAILS ?? "").split(",").map((email) => email.trim().toLowerCase()).filter(Boolean);
  const found = await currentUser(env, request);
  if (!found || found.verified_at === null || !admins.includes(found.email)) throw notFound();
  return found;
}

/** An address as lists show it: enough to tell one from another, not to write to. */
export const masked = (email: string): string => `${email.slice(0, 1)}***@${email.slice(email.lastIndexOf("@") + 1)}`;

/** A failure's code as ours: what else the engine writes there is its own text. */
const known = (code: string) => failureWords(code).code;

/** The numbers of the time since `since`. */
async function numbers(env: Env, since: number) {
  const all = async <T>(sql: string) => (await env.DB.prepare(sql).bind(since).all<T>()).results;
  const one = async <T>(sql: string) => (await all<T>(sql))[0]!;

  const people = await one<{ signups: number; confirmed: number; active: number }>(
    `SELECT (SELECT COUNT(*) FROM users WHERE created_at > ?1) AS signups,
       (SELECT COUNT(*) FROM users WHERE verified_at > ?1) AS confirmed,
       (SELECT COUNT(DISTINCT user_id) FROM jobs WHERE created_at > ?1) AS active`,
  );
  const jobs = await all<{ kind: string; made: number; done: number; failed: number }>(
    "SELECT kind, COUNT(*) AS made, SUM(status = 'done') AS done, SUM(status = 'failed') AS failed FROM jobs WHERE created_at > ?1 GROUP BY kind ORDER BY made DESC",
  );
  const failed = await all<{ code: string; n: number }>(
    "SELECT COALESCE(json_extract(error_json, '$.code'), '') AS code, COUNT(*) AS n FROM jobs WHERE status = 'failed' AND finished_at > ?1 GROUP BY 1",
  );
  const failures = new Map<string, number>();
  for (const { code, n } of failed) failures.set(known(code), (failures.get(known(code)) ?? 0) + n);
  const spend = await all<{ service: string | null; what: string | null; usd: number }>(
    `SELECT json_extract(line.value, '$.provider') AS service, json_extract(line.value, '$.kind') AS what,
       SUM(json_extract(line.value, '$.costUsd')) AS usd
     FROM job_events e, json_each(e.usage_json) AS line WHERE e.created_at > ?1 GROUP BY 1, 2 ORDER BY usd DESC`,
  );
  const credits = await one<{ sold: number; welcome: number; given: number; used: number; refunded: number; costMicroUsd: number }>(
    `SELECT (SELECT COALESCE(SUM(credits), 0) FROM payments WHERE created_at > ?1) AS sold,
       (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE kind = 'signup' AND created_at > ?1) AS welcome,
       (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE kind = 'grant' AND key LIKE 'admin:grant:%' AND created_at > ?1) AS given,
       (SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE kind = 'charge' AND created_at > ?1) AS used,
       (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE kind = 'grant' AND key LIKE 'admin:refund:%' AND created_at > ?1) AS refunded,
       (SELECT COALESCE(SUM(cost_microusd), 0) FROM job_events WHERE created_at > ?1) AS costMicroUsd`,
  );
  const received = await all<{ currency: string; cents: number; refundedCents: number }>(
    "SELECT currency, SUM(total_cents) AS cents, SUM(refunded_cents) AS refundedCents FROM payments WHERE created_at > ?1 GROUP BY currency ORDER BY currency",
  );
  const { costMicroUsd, ...moved } = credits;
  return {
    ...people,
    jobs,
    failures: [...failures].map(([code, n]) => ({ code, reason: failureWords(code).message, whose: blameWords(code), n })).sort((a, b) => b.n - a.n),
    spend: spend.map((line) => ({ service: line.service ?? "other", what: line.what ?? "other", usd: line.usd })),
    credits: { ...moved, received },
    // 1 credit is 1 US cent of what a person is charged.
    money: { usedUsd: moved.used / 100, costUsd: costMicroUsd / 1_000_000 },
  };
}

/** `GET /api/admin/overview`: the last 24 hours (as the daily caps count) and the last 7 days. No address in full. */
export async function adminOverview(context: Context): Promise<Response> {
  await requireAdminAccount(context);
  const { env } = context;
  const at = now();
  const today = await numbers(env, at - DAY);
  const week = await numbers(env, at - 7 * DAY);
  const { dailyCostCapUsd, userDailyCostCapUsd, newUserDailyCostCapUsd, mailDailyCap, signupCreditsDailyCap, margin } = limits(env);
  const current = await env.DB.prepare(
    "SELECT (SELECT COUNT(*) FROM jobs WHERE status IN ('starting', 'running')) AS running, (SELECT COUNT(*) FROM jobs WHERE status = 'queued') AS waiting",
  ).first<{ running: number; waiting: number }>();
  const { results: signups } = await env.DB.prepare(`SELECT id, email, created_at, verified_at FROM users ORDER BY created_at DESC, rowid DESC LIMIT ${LISTED}`).all<{
    id: string;
    email: string;
    created_at: number;
    verified_at: number | null;
  }>();
  const { results: failures } = await env.DB.prepare(
    `SELECT u.id, u.email, j.kind, j.finished_at, COALESCE(json_extract(j.error_json, '$.code'), '') AS code
     FROM jobs j JOIN users u ON u.id = j.user_id WHERE j.status = 'failed' ORDER BY j.finished_at DESC, j.rowid DESC LIMIT ${LISTED}`,
  ).all<{ id: string; email: string; kind: string; finished_at: number; code: string }>();
  return json({
    today,
    week,
    now: current,
    caps: {
      // What the cap counts: also what jobs still running are expected to cost.
      spentUsd: await spentToday(env),
      capUsd: dailyCostCapUsd,
      userCapUsd: userDailyCostCapUsd,
      newUserCapUsd: newUserDailyCostCapUsd,
      mails: await mailsToday(env),
      mailCap: mailDailyCap,
      linkLooks: await probesToday(env),
      welcomeCap: signupCreditsDailyCap,
    },
    margin,
    signups: signups.map((person) => ({ userId: person.id, email: masked(person.email), at: person.created_at, confirmed: person.verified_at !== null })),
    failures: failures.map((job) => ({ userId: job.id, email: masked(job.email), at: job.finished_at, kind: job.kind, reason: failureWords(job.code).message })),
  });
}

/** `POST /api/admin/lookup {user}` (an email address, or the id a list gave): everything about one person. Leaves an audit row. */
export async function adminLookup(context: Context): Promise<Response> {
  await requireAdminAccount(context);
  const { env, request } = context;
  const found = await user(env, { user: text((await readJson(request)).user) });
  const reason = (detail: string) => {
    const said = (JSON.parse(detail) as { reason?: unknown }).reason;
    return typeof said === "string" ? said : null;
  };
  return json({
    user: { id: found.user.id, email: found.user.email, createdAt: found.user.created_at, confirmed: found.user.verified_at !== null, disabled: found.user.disabled !== 0 },
    credits: { balance: found.balance, held: found.held, owed: found.owed },
    jobs: found.jobs.map((job) => ({
      id: job.id,
      kind: job.kind,
      status: job.status,
      createdAt: job.created_at,
      title: job.title,
      problem: job.status === "failed" ? failureWords(job.error ?? "").message : null,
      charged: job.charged,
      refunded: job.refunded,
      costUsd: job.cost_usd,
    })),
    history: found.ledger.map((row) => ({ at: row.created_at, credits: row.delta, kind: row.kind, why: reason(row.detail_json) })),
    payments: found.payments.map((payment) => ({ at: payment.created_at, credits: payment.credits, cents: payment.total_cents, refundedCents: payment.refunded_cents, currency: payment.currency })),
  });
}

/** `POST /api/admin/grant {user, credits, reason, ref}`: as `admin.mjs credits grant`. */
export async function adminGrant(context: Context): Promise<Response> {
  const admin = await requireAdminAccount(context);
  return json(await grant(context.env, await readJson(context.request), admin.id));
}

/** `POST /api/admin/unpaid {user, reason, ref}`: as `admin.mjs unpaid reset`. */
export async function adminUnpaid(context: Context): Promise<Response> {
  const admin = await requireAdminAccount(context);
  return json(await unpaid(context.env, await readJson(context.request), admin.id));
}
