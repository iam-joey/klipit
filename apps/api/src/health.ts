// `GET /api/health`: whether Clipkit can do its work. Anybody gets one word, for the website and the uptime monitor; with
// the admin secret, what each check found. `down` (503): the database or the file store does not answer. `degraded`: the
// site works, but new videos may wait or be refused.
import { isAdmin, requireAdmin } from "./admin";
import { readChecks } from "./checks";
import { spentToday } from "./costcap";
import { limits, now, type Env } from "./env";
import { json, notFound, Problem, type Context } from "./http";
import { scrub } from "./scrub";
import { engineTrouble, waitingTooLong } from "./watch";

/** A public answer is worked out at most this often, so that asking costs next to nothing. */
const KEEP_MS = 30 * 1000;
/** The cron runs every minute; this long without it and it has stopped. */
const CRON_SILENT_SECONDS = 5 * 60;

export type Status = "ok" | "degraded" | "down";

/** The promise is kept, not its result, so that all who ask while it is being worked out share the one look. */
let kept: { at: number; status: Promise<Status> } | null = null;
export const forgetHealth = () => void (kept = null);

async function answers(env: Env, name: string, look: () => Promise<unknown>): Promise<boolean> {
  try {
    await look();
    return true;
  } catch (error) {
    console.error("health", name, scrub(error, env));
    return false;
  }
}

async function queueAndEngine(env: Env) {
  const counts = await env.DB.prepare(
    `SELECT COALESCE(SUM(status = 'queued'), 0) AS queued, COALESCE(SUM(status IN ('starting', 'running')), 0) AS running
     FROM jobs WHERE status IN ('queued', 'starting', 'running')`,
  ).first<{ queued: number; running: number }>();
  const { waiting, oldestSeconds } = await waitingTooLong(env);
  const checks = await readChecks(env);
  const trouble = await engineTrouble(env, checks);
  const cronSilent = checks.cron ? now() - checks.cron.at : null;
  const paused = env.ADMISSION_PAUSED === "1";
  const capReached = (await spentToday(env)) >= limits(env).dailyCostCapUsd;
  return {
    queue: { ok: waiting === 0, ...counts!, waitingTooLong: waiting, oldestWaitSeconds: oldestSeconds },
    engine: { ok: !trouble.engine && !trouble.probes, fails: checks.engine?.fails ?? 0, probeFails: trouble.probeFails },
    // Not known before the first run.
    cron: { ok: cronSilent === null || cronSilent < CRON_SILENT_SECONDS, secondsAgo: cronSilent },
    admission: { ok: !paused && !capReached, paused, capReached },
  };
}

export async function deepCheck(env: Env) {
  const [d1, r2] = await Promise.all([
    answers(env, "d1", () => env.DB.prepare("SELECT 1").first()),
    answers(env, "r2", () => env.FILES.head("health")),
  ]);
  let rest: Awaited<ReturnType<typeof queueAndEngine>> | null = null;
  const read = d1 && (await answers(env, "checks", async () => (rest = await queueAndEngine(env))));
  const found = rest as Awaited<ReturnType<typeof queueAndEngine>> | null;
  const status: Status = !d1 || !r2 || !read ? "down" : Object.values(found!).every((check) => check.ok) ? "ok" : "degraded";
  return { status, checks: { d1: { ok: d1 }, r2: { ok: r2 }, ...found } };
}

export async function health(context: Context): Promise<Response> {
  const { env, request } = context;
  const answer = (status: Status, checks?: object) => json({ ok: status !== "down", status, ...(checks && { checks }) }, status === "down" ? 503 : 200);
  if (request.headers.has("authorization")) {
    try {
      await requireAdmin(context);
    } catch (error) {
      if (error instanceof Problem) throw error;
      // The database is down, and with it the count of wrong secrets. This is when the answer is wanted: the secret alone
      // (32 characters or more, not to be guessed) lets in.
      if (!(await isAdmin(context))) throw notFound();
    }
    const { status, checks } = await deepCheck(env);
    return answer(status, checks);
  }
  if (!kept || Date.now() - kept.at >= KEEP_MS) {
    kept = { at: Date.now(), status: deepCheck(env).then((found) => found.status) };
    // Others wait for it: it is finished even if the one who asked first goes away.
    context.ctx.waitUntil(kept.status);
  }
  return answer(await kept.status);
}
