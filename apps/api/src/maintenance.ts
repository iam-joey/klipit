// Once a minute: what was left behind is put right.
import { adminListSince } from "./adminWeb";
import { admit } from "./admission";
import { raise } from "./alerts";
import { sweepLogoUploads } from "./brand";
import { sweepBroll } from "./broll";
import { alertOnCost } from "./costcap";
import { signupGivenSql } from "./credits";
import { deleteAgain, deletePrefix } from "./deletion";
import { mailsToday } from "./email";
import { alertEmail, mailAlertEmail, signupCreditsAlertEmail } from "./emails";
import { limits, now, watchLimits, type Env } from "./env";
import { ACTIVE, finishJob } from "./lifecycle";
import { collectOwed, sendNotices } from "./payments";
import { PROBE_CACHE_SECONDS, PROBE_FAILURE_SECONDS } from "./probe";
import { sendReadyMails } from "./ready";
import { scrub } from "./scrub";
import { readsUpload, removeUpload } from "./uploads";

/** `start_job` answers in seconds; after this the Worker that called it is gone. */
const STARTING_SECONDS = 2 * 60;
const DAY = 24 * 60 * 60;
/** How long files are kept: an upload, and what was made from it. */
const UPLOAD_DAYS = 7;
const RESULT_DAYS = 30;
/** How long an account never confirmed, and a failed sign-in in the audit, are kept. */
const UNCONFIRMED_DAYS = 30;
/** How long a checkout nobody paid, and the ids of payment messages, are kept. */
const PAYMENT_NOISE_DAYS = 30;
const FAILED_SIGNIN_DAYS = 365;
/** How long a finished post stays in the list, and a connected account the platform no longer takes. */
const POST_DAYS = 30;
const BROKEN_ACCOUNT_DAYS = 14;

/** The founder is told when a daily limit of the whole service is near (emails) or reached (welcome credits). */
async function alertOnLimits(env: Env): Promise<void> {
  const { mailDailyCap, signupCredits, signupCreditsDailyCap } = limits(env);
  const mails = await mailsToday(env);
  if (mails >= mailDailyCap * 0.8) {
    await raise(env, "daily_mail", DAY, { sent: mails, cap: mailDailyCap }, () => mailAlertEmail(env.APP_URL, mails, mailDailyCap));
  }
  const { given } = (await env.DB.prepare(`SELECT ${signupGivenSql("?1")} AS given`).bind(now() - DAY).first<{ given: number }>())!;
  if (signupCredits > 0 && given + signupCredits > signupCreditsDailyCap) {
    await raise(env, "daily_signup_credits", DAY, { given, cap: signupCreditsDailyCap }, () =>
      signupCreditsAlertEmail(env.APP_URL, given, signupCreditsDailyCap),
    );
  }
}

/**
 * Accounts whose address was never confirmed, perhaps somebody else's address, with no link left that works. Such an
 * account cannot have jobs or uploads; should one have them after all, it stays, rather than stopping the others.
 */
const NEVER_CONFIRMED = `SELECT id FROM users u WHERE verified_at IS NULL AND disabled = 0 AND created_at < ?1
  AND NOT EXISTS (SELECT 1 FROM email_tokens t WHERE t.user_id = u.id AND t.expires_at > ?2)
  AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.user_id = u.id)
  AND NOT EXISTS (SELECT 1 FROM uploads f WHERE f.user_id = u.id)`;

export async function maintain(env: Env): Promise<void> {
  const at = now();
  // A step that fails does not stop the ones after it, and is tried again the next minute; the first failure is thrown
  // at the end, to be reported.
  const failures: unknown[] = [];
  const step = async (what: string, work: () => Promise<unknown>): Promise<void> => {
    try {
      await work();
    } catch (error) {
      console.error("maintenance", what, scrub(error, env));
      failures.push(error);
    }
  };
  // First: accounts a restore brought back are deleted again (tombstones.ts).
  await step("deleted accounts", () => deleteAgain(env));

  // Who is an admin is noted when it changes (adminWeb.ts).
  await step("admin list", () => adminListSince(env));

  await step("requeue", () =>
    env.DB.prepare("UPDATE jobs SET status = 'queued' WHERE status = 'starting' AND admitted_at < ?1").bind(at - STARTING_SECONDS).run(),
  );

  await step("lost jobs", async () => {
    // A job that has said nothing for this long is lost.
    const { stuckMinutes } = watchLimits(env);
    const { results: lost } = await env.DB.prepare("SELECT id FROM jobs WHERE status = 'running' AND updated_at < ?1 LIMIT 100")
      .bind(at - stuckMinutes * 60)
      .all<{ id: string }>();
    let stuck = 0;
    for (const job of lost) {
      // Only if it is still silent: it may have spoken since the list was made.
      if (!(await finishJob(env, job.id, "failed", { code: "took_too_long" }, at - stuckMinutes * 60))) continue;
      console.warn("job lost", job.id);
      stuck++;
    }
    if (stuck) {
      await raise(env, "stuck_jobs", 60 * 60, { jobs: stuck }, () =>
        alertEmail(env.APP_URL, "jobs stopped answering", [
          `${stuck} job(s) said nothing for ${stuckMinutes} minutes. They are marked failed and their held credits are given back.`,
        ]),
      );
    }
  });
  // Credits a finished job gave back pay what a refunded or disputed payment left owing.
  await step("owed credits", () => collectOwed(env));
  await step("payment notices", () => sendNotices(env));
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
           SELECT 1 FROM jobs j WHERE j.user_id = u.user_id AND j.status IN ${ACTIVE} AND ${readsUpload("j.source_json", "u.key")}))
       LIMIT 100`,
    )
      .bind(at - DAY, at - UPLOAD_DAYS * DAY)
      .all<{ id: string; key: string; r2_upload_id: string; status: "pending" | "complete" }>();
    for (const upload of stale) await step(`upload ${upload.id}`, () => removeUpload(env, upload));
  });

  // The files a recording was joined from are freed a day after its video was made: the editor and every later render read
  // the joined one. Not one that a job still has to read, or that is the video of a job of its own.
  await step("takes", async () => {
    const { results: joined } = await env.DB.prepare(
      `SELECT DISTINCT u.id, u.key, u.r2_upload_id, u.status FROM jobs j, json_each(j.source_json, '$.takes') t
       JOIN uploads u ON u.key = t.value AND u.user_id = j.user_id
       WHERE j.status = 'done' AND j.kind = 'edit_full' AND j.finished_at < ?1 AND j.finished_at > ?2
         AND NOT EXISTS (SELECT 1 FROM jobs k WHERE k.user_id = u.user_id AND
           ((k.status IN ${ACTIVE} AND ${readsUpload("k.source_json", "u.key")}) OR (k.status = 'done' AND json_extract(k.source_json, '$.key') = u.key)))
       LIMIT 100`,
    )
      // (After UPLOAD_DAYS the step above has taken them anyway.)
      .bind(at - DAY, at - (UPLOAD_DAYS + 1) * DAY)
      .all<{ id: string; key: string; r2_upload_id: string; status: "pending" | "complete" }>();
    for (const upload of joined) await step(`take ${upload.id}`, () => removeUpload(env, upload));
  });

  await step("logo uploads", () => sweepLogoUploads(env));
  await step("b-roll", () => sweepBroll(env));

  await step("old results", async () => {
    const { results: old } = await env.DB.prepare("SELECT id, user_id FROM jobs WHERE finished_at < ?1 AND purged_at IS NULL LIMIT 20")
      .bind(at - RESULT_DAYS * DAY)
      .all<{ id: string; user_id: string }>();
    for (const job of old) {
      await step(`results of ${job.id}`, async () => {
        await deletePrefix(env, `u/${job.user_id}/j/${job.id}/`);
        await env.DB.batch([
          // An edit cannot be rendered without its clip's files.
          env.DB.prepare("DELETE FROM edit_steps WHERE edit_id IN (SELECT id FROM edits WHERE job_id = ?1)").bind(job.id),
          env.DB.prepare("DELETE FROM edits WHERE job_id = ?1").bind(job.id),
          env.DB.prepare("DELETE FROM clips WHERE job_id = ?1").bind(job.id),
          // What the person asked the AI to change, and the idea of a faceless video, go with the files.
          env.DB.prepare("UPDATE jobs SET purged_at = ?2, source_json = json_remove(source_json, '$.ai.instruction', '$.faceless.idea') WHERE id = ?1").bind(job.id, at),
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
      env.DB.prepare("DELETE FROM probe_failures WHERE at <= ?1").bind(at - PROBE_FAILURE_SECONDS),
      env.DB.prepare("DELETE FROM audit WHERE action = 'signin_failed' AND at <= ?1").bind(at - FAILED_SIGNIN_DAYS * DAY),
      env.DB.prepare("DELETE FROM social_states WHERE expires_at <= ?1").bind(at),
      env.DB.prepare("DELETE FROM social_uploads WHERE at <= ?1").bind(at - DAY),
      env.DB.prepare("DELETE FROM social_posts WHERE finished_at <= ?1").bind(at - POST_DAYS * DAY),
      env.DB.prepare("DELETE FROM social_posts WHERE account_id IN (SELECT id FROM social_accounts WHERE broken = 1 AND checked_at <= ?1)").bind(
        at - BROKEN_ACCOUNT_DAYS * DAY,
      ),
      env.DB.prepare("DELETE FROM social_accounts WHERE broken = 1 AND checked_at <= ?1").bind(at - BROKEN_ACCOUNT_DAYS * DAY),
      env.DB.prepare("DELETE FROM payment_events WHERE at <= ?1").bind(at - PAYMENT_NOISE_DAYS * DAY),
      // Checkouts nobody paid: a session is open for a day, and a payment begun in it may take some more.
      env.DB.prepare("DELETE FROM checkouts WHERE created_at <= ?1 AND session_id NOT IN (SELECT session_id FROM payments)").bind(
        at - PAYMENT_NOISE_DAYS * DAY,
      ),
    ]),
  );

  // Last: a mail provider that is slow holds up nothing else.
  await step("ready emails", () => sendReadyMails(env));

  if (failures.length) throw failures[0];
}
