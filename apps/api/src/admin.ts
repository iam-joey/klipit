// For whoever runs the service: `GET /api/admin/metrics` with `Authorization: Bearer <ADMIN_SECRET>`. Counts and money
// only: no address, id, title or link. `requireAdmin` is the one door, also for the actions of adminActions.ts: without
// the right secret there is nothing there, like any other unknown path.
import { audit } from "./audit";
import { probesToday, spentToday } from "./costcap";
import { sameSecret } from "./crypto";
import { mailsToday } from "./email";
import { limits, now, secretIsGood } from "./env";
import { addressKey, clientIp, json, notFound, type Context } from "./http";
import { attempt, unattempt } from "./ratelimit";

/** "Today" is the last 24 hours, as the daily cost cap counts it. */
const DAY = 24 * 60 * 60;
/** Wrong secrets one address may send before even the right one is not looked at. */
const WRONG_SECRETS = 10;
const WRONG_WINDOW = 15 * 60;

/** One spelling for each address: an IPv6 one can be written several ways. */
function canonical(address: string): string {
  const plain = address.trim().toLowerCase();
  return plain.includes(":") && URL.canParse(`http://[${plain}]`) ? new URL(`http://[${plain}]`).hostname : plain;
}

/** `ADMIN_ALLOWED_IPS`, comma-separated: the only addresses that may ask. Empty: any address with the secret. */
function mayAsk(list: string | undefined, ip: string): boolean {
  const addresses = (list ?? "").split(",").map(canonical).filter(Boolean);
  return addresses.length === 0 || addresses.includes(canonical(ip));
}

const bearer = (request: Request) => /^Bearer (.+)$/.exec(request.headers.get("authorization") ?? "")?.[1];

/** The secret and the address alone, for when the database cannot count the wrong ones (health.ts). */
export async function isAdmin({ env, request }: Context): Promise<boolean> {
  const given = bearer(request);
  return Boolean(given) && secretIsGood(env.ADMIN_SECRET) && (await sameSecret(given!, env.ADMIN_SECRET)) && mayAsk(env.ADMIN_ALLOWED_IPS, clientIp(request, env));
}

/**
 * Lets the founder through, and nobody else. A request without a secret is not counted, so that no one else (a web page
 * open in the founder's browser) can use up his tries. A secret that is refused leaves an audit row.
 */
export async function requireAdmin({ env, request }: Context): Promise<void> {
  const given = bearer(request);
  if (!given || !secretIsGood(env.ADMIN_SECRET)) throw notFound();
  // Counted before it is looked at, so that guesses sent at once cannot all get through; a right one is taken back.
  // The log gets neither what was sent nor the address.
  const ip = clientIp(request, env);
  const tried = await attempt(env.DB, `admin:ip:${addressKey(ip)}`, WRONG_SECRETS, WRONG_WINDOW);
  if (!tried) {
    console.warn("admin: refused, too many wrong secrets from one address");
    throw notFound();
  }
  if (!(await sameSecret(given, env.ADMIN_SECRET))) {
    console.warn("admin: a wrong secret was sent");
    await audit(env, "admin_denied", null);
    throw notFound();
  }
  await unattempt(env.DB, tried.id);
  if (!mayAsk(env.ADMIN_ALLOWED_IPS, ip)) {
    console.warn("admin: the right secret from an address that is not in ADMIN_ALLOWED_IPS");
    await audit(env, "admin_denied", null);
    throw notFound();
  }
}

export async function metrics(context: Context): Promise<Response> {
  await requireAdmin(context);
  const { env } = context;
  const jobs = await env.DB.prepare(
    `SELECT
       (SELECT COUNT(*) FROM jobs WHERE created_at > ?1) AS jobsToday,
       (SELECT COUNT(*) FROM jobs WHERE status IN ('starting', 'running')) AS running,
       (SELECT COUNT(*) FROM jobs WHERE status = 'queued') AS queued,
       (SELECT COUNT(*) FROM jobs WHERE status = 'failed' AND finished_at > ?1) AS failedToday`,
  )
    .bind(now() - DAY)
    .first<{ jobsToday: number; running: number; queued: number; failedToday: number }>();
  return json({
    ...jobs!,
    spendTodayUsd: Math.round((await spentToday(env)) * 100) / 100,
    capUsd: limits(env).dailyCostCapUsd,
    probesToday: await probesToday(env),
    mailsToday: await mailsToday(env),
  });
}
