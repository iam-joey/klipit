// Once a minute: what was left behind is put right.
import { admit } from "./admission";
import { deletePrefix } from "./deletion";
import { now, type Env } from "./env";
import { finishJob } from "./lifecycle";
import { removeUpload } from "./uploads";

/** A job that has said nothing for this long is lost. */
const SILENT_SECONDS = 30 * 60;
/** `start_job` answers in seconds; after this the Worker that called it is gone. */
const STARTING_SECONDS = 2 * 60;
const DAY = 24 * 60 * 60;

export async function maintain(env: Env): Promise<void> {
  const at = now();
  await env.DB.prepare("UPDATE jobs SET status = 'queued' WHERE status = 'starting' AND admitted_at < ?1").bind(at - STARTING_SECONDS).run();

  const { results: lost } = await env.DB.prepare("SELECT id FROM jobs WHERE status = 'running' AND updated_at < ?1 LIMIT 100")
    .bind(at - SILENT_SECONDS)
    .all<{ id: string }>();
  for (const job of lost) {
    console.warn("job lost", job.id);
    await finishJob(env, job.id, "failed", { code: "took_too_long" });
  }
  await admit(env);

  const { results: purges } = await env.DB.prepare("SELECT prefix, until FROM purges LIMIT 100").all<{ prefix: string; until: number }>();
  for (const purge of purges) {
    await deletePrefix(env, purge.prefix);
    if (purge.until < at) await env.DB.prepare("DELETE FROM purges WHERE prefix = ?1").bind(purge.prefix).run();
  }

  const { results: stale } = await env.DB.prepare("SELECT id, key, r2_upload_id, status FROM uploads WHERE status = 'pending' AND created_at < ?1 LIMIT 100")
    .bind(at - DAY)
    .all<{ id: string; key: string; r2_upload_id: string; status: "pending" }>();
  for (const upload of stale) await removeUpload(env, upload);

  await env.DB.batch([
    env.DB.prepare("DELETE FROM sessions WHERE expires_at <= ?1").bind(at),
    env.DB.prepare("DELETE FROM email_tokens WHERE expires_at <= ?1").bind(at - DAY),
    env.DB.prepare("DELETE FROM rate_events WHERE at <= ?1").bind(at - DAY),
  ]);
}
