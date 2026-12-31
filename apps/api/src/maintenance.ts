// Once a minute: what was left behind is put right.
import { admit } from "./admission";
import { raise } from "./alerts";
import { alertOnCost } from "./costcap";
import { signupGivenSql } from "./credits";
import { deletePrefix } from "./deletion";
import { mailsToday } from "./email";
import { mailAlertEmail, signupCreditsAlertEmail } from "./emails";
import { limits, now, type Env } from "./env";
import { ACTIVE, finishJob } from "./lifecycle";
import { PROBE_CACHE_SECONDS } from "./probe";
import { removeUpload } from "./uploads";

/**
 * A job that has said nothing for this long is lost. The longest step (a long fetch or transcript, first try and then the
 * big machine) may say nothing for 60 minutes.
 */
const SILENT_SECONDS = 65 * 60;
/** `start_job` answers in seconds; after this the Worker that called it is gone. */
const STARTING_SECONDS = 2 * 60;
const DAY = 24 * 60 * 60;
/** How long files are kept: an upload, and what was made from it. */
const UPLOAD_DAYS = 7;
const RESULT_DAYS = 30;
/** How long an account never confirmed, and a failed sign-in in the audit, are kept. */
const UNCONFIRMED_DAYS = 30;
const FAILED_SIGNIN_DAYS = 365;

/** One step that fails is logged and does not stop the ones after it; it is tried again the next minute. */
async function step(what: string, work: () => Promise<unknown>): Promise<void> {
  try {
    await work();
  } catch (error) {
    console.error("maintenance", what, (error as Error).message);
  }
}

/** The founder is told when a daily limit of the whole service is near (emails) or reached (welcome credits). */
async function alertOnLimits(env: Env): Promise<void> {
  const { mailDailyCap, signupCredits, signupCreditsDailyCap } = limits(env);
  const mails = await mailsToday(env);
  if (mails >= mailDailyCap * 0.8) {
    await raise(env, "daily_mail", { alert: "daily_mail", sent: mails, cap: mailDailyCap }, mailAlertEmail(env.APP_URL, mails, mailDailyCap));
  }
  const { given } = (await env.DB.prepare(`SELECT ${signupGivenSql("?1")} AS given`).bind(now() - DAY).first<{ given: number }>())!;
  if (signupCredits > 0 && given + signupCredits > signupCreditsDailyCap) {
    const line = { alert: "daily_signup_credits", given, cap: signupCreditsDailyCap };
    await raise(env, "daily_signup_credits", line, signupCreditsAlertEmail(env.APP_URL, given, signupCreditsDailyCap));
  }
}

/** Accounts whose address was never confirmed, perhaps somebody else's address, with no link left that works. */
const NEVER_CONFIRMED = `SELECT id FROM users u WHERE verified_at IS NULL AND disabled = 0 AND created_at < ?1
  AND NOT EXISTS (SELECT 1 FROM email_tokens t WHERE t.user_id = u.id AND t.expires_at > ?2)`;

export async function maintain(env: Env): Promise<void> {
  const at = now();
  await step("requeue", () =>
    env.DB.prepare("UPDATE jobs SET status = 'queued' WHERE status = 'starting' AND admitted_at < ?1").bind(at - STARTING_SECONDS).run(),
  );

  await step("lost jobs", async () => {
    const { results: lost } = await env.DB.prepare("SELECT id FROM jobs WHERE status = 'running' AND updated_at < ?1 LIMIT 100")
      .bind(at - SILENT_SECONDS)
      .all<{ id: string }>();
    for (const job of lost) {
      console.warn("job lost", job.id);
      await finishJob(env, job.id, "failed", { code: "took_too_long" });
    }
  });
  await step("admit", () => admit(env));
  await step("cost alert", () => alertOnCost(env));
  await step("limit alerts", () => alertOnLimits(env));

  await step("purges", async () => {
    const { results: purges } = await env.DB.prepare("SELECT prefix, until FROM purges LIMIT 100").all<{ prefix: string; until: number }>();
    for (const purge of purges) {
      await step(`purge ${purge.prefix}`, async () => {
        await deletePrefix(env, purge.prefix);
        if (purge.until < at) await env.DB.prepare("DELETE FROM purges WHERE prefix = ?1").bind(purge.prefix).run();
      });
    }
  });

  // Unfinished uploads after a day; finished ones after a week, unless a job still needs them.
  await step("uploads", async () => {
    const { results: stale } = await env.DB.prepare(
      `SELECT id, key, r2_upload_id, status FROM uploads u
       WHERE (status = 'pending' AND created_at < ?1)
         OR (status = 'complete' AND created_at < ?2 AND NOT EXISTS (
           SELECT 1 FROM jobs j WHERE j.user_id = u.user_id AND j.status IN ${ACTIVE} AND json_extract(j.source_json, '$.key') = u.key))
       LIMIT 100`,
    )
      .bind(at - DAY, at - UPLOAD_DAYS * DAY)
      .all<{ id: string; key: string; r2_upload_id: string; status: "pending" | "complete" }>();
    for (const upload of stale) await step(`upload ${upload.id}`, () => removeUpload(env, upload));
  });

  await step("old results", async () => {
    const { results: old } = await env.DB.prepare("SELECT id, user_id FROM jobs WHERE finished_at < ?1 AND purged_at IS NULL LIMIT 20")
      .bind(at - RESULT_DAYS * DAY)
      .all<{ id: string; user_id: string }>();
    for (const job of old) {
      await step(`results of ${job.id}`, async () => {
        await deletePrefix(env, `u/${job.user_id}/j/${job.id}/`);
        await env.DB.batch([
          env.DB.prepare("DELETE FROM clips WHERE job_id = ?1").bind(job.id),
          env.DB.prepare("UPDATE jobs SET purged_at = ?2 WHERE id = ?1").bind(job.id, at),
        ]);
      });
    }
  });

  await step("never confirmed", () => {
    const bound = (sql: string) => env.DB.prepare(sql).bind(at - UNCONFIRMED_DAYS * DAY, at);
    return env.DB.batch([
      bound(`DELETE FROM test_outbox WHERE email IN (SELECT email FROM users WHERE id IN (${NEVER_CONFIRMED}))`),
      // Each statement picks the same accounts: only links that no longer work are deleted before the last one.
      bound(`DELETE FROM email_tokens WHERE user_id IN (${NEVER_CONFIRMED})`),
      bound(`DELETE FROM users WHERE id IN (${NEVER_CONFIRMED})`),
    ]);
  });

  await step("old rows", () =>
    env.DB.batch([
      env.DB.prepare("DELETE FROM sessions WHERE expires_at <= ?1").bind(at),
      env.DB.prepare("DELETE FROM email_tokens WHERE expires_at <= ?1").bind(at - DAY),
      env.DB.prepare("DELETE FROM rate_events WHERE at <= ?1").bind(at - DAY),
      env.DB.prepare("DELETE FROM probes WHERE at <= ?1").bind(at - PROBE_CACHE_SECONDS),
      env.DB.prepare("DELETE FROM audit WHERE action = 'signin_failed' AND at <= ?1").bind(at - FAILED_SIGNIN_DAYS * DAY),
    ]),
  );
}
