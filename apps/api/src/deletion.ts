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
  // A job that is still running is cancelled first: its next event is told to stop.
  await env.DB.prepare("UPDATE jobs SET status = 'cancelled' WHERE user_id = ?1 AND status IN ('queued', 'starting', 'running')").bind(userId).run();

  const { results } = await env.DB.prepare("SELECT key, r2_upload_id FROM uploads WHERE user_id = ?1 AND status = 'pending'")
    .bind(userId)
    .all<{ key: string; r2_upload_id: string }>();
  for (const upload of results) {
    await env.FILES.resumeMultipartUpload(upload.key, upload.r2_upload_id)
      .abort()
      .catch((error) => console.error("abort upload", error));
  }
  const prefix = `u/${userId}/`;
  // Files before rows: if the bucket fails, the account is still there and the person can try again.
  await deletePrefix(env, prefix);

  const mine = "(SELECT id FROM jobs WHERE user_id = ?1)";
  await env.DB.batch(
    [
      `DELETE FROM job_events WHERE job_id IN ${mine}`,
      "DELETE FROM clips WHERE user_id = ?1",
      "DELETE FROM jobs WHERE user_id = ?1",
      "DELETE FROM uploads WHERE user_id = ?1",
      "DELETE FROM credit_ledger WHERE user_id = ?1",
      "DELETE FROM email_tokens WHERE user_id = ?1",
      "DELETE FROM sessions WHERE user_id = ?1",
      "DELETE FROM users WHERE id = ?1",
    ]
      .map((sql) => env.DB.prepare(sql).bind(userId))
      .concat(env.DB.prepare("INSERT OR REPLACE INTO purges (prefix, until) VALUES (?1, ?2)").bind(prefix, now() + 24 * 60 * 60)),
  );
}
