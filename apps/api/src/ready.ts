// The email that says "Your video is ready", or that the clips are, or that they could not be made and the credits are back.
// The cron sends it a little after the end: a page that was open has asked once more by then, and its person needs none.
import { hmacHex, hmacMatches } from "./crypto";
import { mailsToday, sendMail } from "./email";
import { readyEmail } from "./emails";
import { limits, now, type Env } from "./env";
import { addressKey, clientIp, json, Problem, readJson, text, type Context } from "./http";
import { attempt, limit, unattempt } from "./ratelimit";
import { scrub } from "./scrub";
import { wasDeleted } from "./tombstones";

/** Only a job somebody had to wait for is written about, in seconds from the asking to the end. */
const LONG_SECONDS = 2 * 60;
/** How long after the end: over a minute, which is also as long as a browser makes a tab behind others wait between asks. */
const SETTLE_SECONDS = 75;
const DAY = 24 * 60 * 60;
/** To one account in a day. */
const EACH_A_DAY = 20;
/** At one run of the cron. */
const AT_ONCE = 20;
/** These stop at this share of the day's emails: what is left is for confirming addresses and resetting passwords. */
const SHARE_OF_MAIL = 0.8;

interface Ended {
  id: string;
  user_id: string;
  kind: string;
  status: string;
  email: string;
  clips: number;
  refunded: number;
}

const signed = (userId: string) => `unsubscribe-ready:${userId}`;

/** What the email's link carries: which account, signed so that nobody can turn off another's. It does not run out. */
export const unsubscribeToken = async (env: Env, userId: string): Promise<string> => `${userId}.${await hmacHex(env.SIGNUP_HASH_SECRET, signed(userId))}`;

export async function sendReadyMails(env: Env): Promise<void> {
  const at = now();
  // A job whose end was seen, or that took no time, simply never matches; after a day none does.
  const { results } = await env.DB.prepare(
    `SELECT j.id, j.user_id, j.kind, j.status, u.email,
       (SELECT COUNT(*) FROM clips c WHERE c.job_id = j.id) AS clips,
       (SELECT COALESCE(SUM(l.delta), 0) FROM credit_ledger l WHERE l.key = 'job:' || j.id || ':release') AS refunded
     FROM jobs j JOIN users u ON u.id = j.user_id
     WHERE j.told_at IS NULL AND j.finished_at <= ?1 AND j.finished_at > ?2 AND j.finished_at - j.created_at > ?3
       AND j.kind IN ('clips', 'edit_full') AND (j.seen_at IS NULL OR j.seen_at < j.finished_at)
       AND (j.status = 'done' OR (j.status = 'failed' AND refunded > 0))
       AND u.email_ready = 1 AND u.disabled = 0
     ORDER BY j.finished_at LIMIT ${AT_ONCE}`,
  )
    .bind(at - SETTLE_SECONDS, at - DAY, LONG_SECONDS)
    .all<Ended>();
  let failure: unknown;
  for (const job of results) {
    if ((await mailsToday(env)) >= limits(env).mailDailyCap * SHARE_OF_MAIL) break;
    // Taken first, so that two runs of the cron cannot both send it.
    const taken = await env.DB.prepare("UPDATE jobs SET told_at = ?2 WHERE id = ?1 AND told_at IS NULL").bind(job.id, at).run();
    if (!taken.meta.changes || (await wasDeleted(env, job.user_id))) continue;
    const mine = await attempt(env.DB, `mail:ready:${job.user_id}`, EACH_A_DAY, DAY);
    if (!mine) continue;
    const mail = readyEmail(env.APP_URL, {
      jobId: job.id,
      whole: job.kind === "edit_full",
      clips: job.clips,
      failed: job.status === "failed",
      refunded: job.refunded,
      unsubscribe: await unsubscribeToken(env, job.user_id),
    });
    try {
      await sendMail(env, { to: job.email, key: `ready-${job.id}`, ...mail });
    } catch (error) {
      console.error("ready email", job.id, scrub(error, env));
      failure ??= error;
      // A refusal of this mail is for good. Anything else (no answer, too many at once, their fault) passes: it is given
      // back for a later run, and the rest wait for it too.
      if (/answered 4(?!29)/.test((error as Error).message)) continue;
      await env.DB.prepare("UPDATE jobs SET told_at = NULL WHERE id = ?1").bind(job.id).run();
      await unattempt(env.DB, mine.id);
      break;
    }
  }
  if (failure) throw failure;
}

/** `POST /api/unsubscribe {token}`: the link at the foot of the email, which works without signing in. */
export async function unsubscribe({ request, env }: Context): Promise<Response> {
  await limit(env.DB, `unsubscribe:ip:${addressKey(clientIp(request, env))}`, 20, 10 * 60);
  const [userId = "", mac = ""] = text((await readJson(request)).token).split(".");
  if (!userId || !(await hmacMatches(env.SIGNUP_HASH_SECRET, new TextEncoder().encode(signed(userId)), mac))) {
    throw new Problem(400, "bad_token", "That link is not right.", "Sign in and switch the emails off on your Account page.");
  }
  await env.DB.prepare("UPDATE users SET email_ready = 0 WHERE id = ?1").bind(userId).run();
  return json({ ok: true });
}
