import { audit } from "./audit";
import { now, type Env } from "./env";

/** Deletes every object under a folder of the bucket. */
export async function deletePrefix(env: Env, prefix: string): Promise<void> {
  let cursor: string | undefined;
  do {
    const page = await env.FILES.list({ prefix, cursor });
    if (page.objects.length) await env.FILES.delete(page.objects.map((object) => object.key));
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
}

export async function deleteAccount(env: Env, userId: string): Promise<void> {
  const { results: pending } = await env.DB.prepare("SELECT key, r2_upload_id FROM uploads WHERE user_id = ?1 AND status = 'pending'")
    .bind(userId)
    .all<{ key: string; r2_upload_id: string }>();
  const prefix = `u/${userId}/`;
  const mine = "(SELECT id FROM jobs WHERE user_id = ?1)";
  // The rows first, so that the account is gone at once; the folder is noted so that the cron finishes what fails here.
  // The ledger and the audit stay: they hold ids and amounts, no address.
  await env.DB.batch(
    [
      `DELETE FROM job_events WHERE job_id IN ${mine}`,
      "DELETE FROM clips WHERE user_id = ?1",
      "DELETE FROM jobs WHERE user_id = ?1",
      "DELETE FROM uploads WHERE user_id = ?1",
      "DELETE FROM email_tokens WHERE user_id = ?1",
      "DELETE FROM sessions WHERE user_id = ?1",
      "DELETE FROM test_outbox WHERE email = (SELECT email FROM users WHERE id = ?1)",
      "DELETE FROM users WHERE id = ?1",
    ]
      .map((sql) => env.DB.prepare(sql).bind(userId))
      .concat(env.DB.prepare("INSERT OR REPLACE INTO purges (prefix, until) VALUES (?1, ?2)").bind(prefix, now() + 24 * 60 * 60)),
  );
  await audit(env, "account_delete", userId);
  try {
    for (const upload of pending) await env.FILES.resumeMultipartUpload(upload.key, upload.r2_upload_id).abort();
    await deletePrefix(env, prefix);
  } catch (error) {
    console.error("files of a deleted account are left for the next sweep", userId, (error as Error).message);
  }
}
