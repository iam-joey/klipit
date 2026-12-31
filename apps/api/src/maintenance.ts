// Once a minute: what was left behind is put right.
import { admit } from "./admission";
import { raise } from "./alerts";
import { alertOnCost } from "./costcap";
import { deletePrefix } from "./deletion";
import { alertEmail } from "./emails";
import { now, watchLimits, type Env } from "./env";
import { ACTIVE, finishJob } from "./lifecycle";
import { PROBE_CACHE_SECONDS, PROBE_FAILURE_SECONDS } from "./probe";
import { removeUpload } from "./uploads";

/** `start_job` answers in seconds; after this the Worker that called it is gone. */
const STARTING_SECONDS = 2 * 60;
const DAY = 24 * 60 * 60;
/** How long files are kept: an upload, and what was made from it. */
const UPLOAD_DAYS = 7;
const RESULT_DAYS = 30;

export async function maintain(env: Env): Promise<void> {
  const at = now();
  await env.DB.prepare("UPDATE jobs SET status = 'queued' WHERE status = 'starting' AND admitted_at < ?1").bind(at - STARTING_SECONDS).run();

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
  await admit(env);
  await alertOnCost(env);

  const { results: purges } = await env.DB.prepare("SELECT prefix, until FROM purges LIMIT 100").all<{ prefix: string; until: number }>();
  for (const purge of purges) {
    await deletePrefix(env, purge.prefix);
    if (purge.until < at) await env.DB.prepare("DELETE FROM purges WHERE prefix = ?1").bind(purge.prefix).run();
  }

  // Unfinished uploads after a day; finished ones after a week, unless a job still needs them.
  const { results: stale } = await env.DB.prepare(
    `SELECT id, key, r2_upload_id, status FROM uploads u
     WHERE (status = 'pending' AND created_at < ?1)
       OR (status = 'complete' AND created_at < ?2 AND NOT EXISTS (
         SELECT 1 FROM jobs j WHERE j.user_id = u.user_id AND j.status IN ${ACTIVE} AND json_extract(j.source_json, '$.key') = u.key))
     LIMIT 100`,
  )
    .bind(at - DAY, at - UPLOAD_DAYS * DAY)
    .all<{ id: string; key: string; r2_upload_id: string; status: "pending" | "complete" }>();
  for (const upload of stale) await removeUpload(env, upload);

  const { results: old } = await env.DB.prepare("SELECT id, user_id FROM jobs WHERE finished_at < ?1 AND purged_at IS NULL LIMIT 20")
    .bind(at - RESULT_DAYS * DAY)
    .all<{ id: string; user_id: string }>();
  for (const job of old) {
    await deletePrefix(env, `u/${job.user_id}/j/${job.id}/`);
    await env.DB.batch([
      env.DB.prepare("DELETE FROM clips WHERE job_id = ?1").bind(job.id),
      env.DB.prepare("UPDATE jobs SET purged_at = ?2 WHERE id = ?1").bind(job.id, at),
    ]);
  }

  await env.DB.batch([
    env.DB.prepare("DELETE FROM sessions WHERE expires_at <= ?1").bind(at),
    env.DB.prepare("DELETE FROM email_tokens WHERE expires_at <= ?1").bind(at - DAY),
    env.DB.prepare("DELETE FROM rate_events WHERE at <= ?1").bind(at - DAY),
    env.DB.prepare("DELETE FROM probes WHERE at <= ?1").bind(at - PROBE_CACHE_SECONDS),
    env.DB.prepare("DELETE FROM probe_failures WHERE at <= ?1").bind(at - PROBE_FAILURE_SECONDS),
  ]);
}
