// For whoever runs the service: `GET /api/admin/metrics` with `Authorization: Bearer <ADMIN_SECRET>`. Counts and money
// only: no address, id, title or link. Without the right secret there is nothing here, like any other unknown path.
import { spentToday } from "./costcap";
import { sameSecret } from "./crypto";
import { limits, now, secretIsGood } from "./env";
import { json, notFound, type Context } from "./http";

/** "Today" is the last 24 hours, as the daily cost cap counts it. */
const DAY = 24 * 60 * 60;

export async function metrics({ env, request }: Context): Promise<Response> {
  const given = /^Bearer (.+)$/.exec(request.headers.get("authorization") ?? "")?.[1] ?? "";
  if (!secretIsGood(env.ADMIN_SECRET) || !(await sameSecret(given, env.ADMIN_SECRET))) throw notFound();
  const jobs = await env.DB.prepare(
    `SELECT
       (SELECT COUNT(*) FROM jobs WHERE created_at > ?1) AS jobsToday,
       (SELECT COUNT(*) FROM jobs WHERE status IN ('starting', 'running')) AS running,
       (SELECT COUNT(*) FROM jobs WHERE status = 'queued') AS queued,
       (SELECT COUNT(*) FROM jobs WHERE status = 'failed' AND finished_at > ?1) AS failedToday`,
  )
    .bind(now() - DAY)
    .first<{ jobsToday: number; running: number; queued: number; failedToday: number }>();
  return json({ ...jobs!, spendTodayUsd: Math.round((await spentToday(env)) * 100) / 100, capUsd: limits(env).dailyCostCapUsd });
}
