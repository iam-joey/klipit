import { audit } from "./audit";
import { now, type Env } from "./env";
import { revoke, type AccountRow } from "./posting/accounts";
import { scrub } from "./scrub";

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
  // The connected accounts, to tell their platforms once the rows are gone.
  const { results: connected } = await env.DB.prepare("SELECT * FROM social_accounts WHERE user_id = ?1").bind(userId).all<AccountRow>();
  // The rows first, so that the account is gone at once; the folder is noted so that the cron finishes what fails here.
  // The ledger, the payments, the audit and the events (what was spent) stay: they hold ids and amounts, no address and no note. The rate limits'
  // rows are hashes and go within a day; what they limit must not be reset by deleting an account.
  await env.DB.batch(
    [
      "DELETE FROM edit_steps WHERE user_id = ?1",
      "DELETE FROM edits WHERE user_id = ?1",
      "DELETE FROM clips WHERE user_id = ?1",
      "DELETE FROM jobs WHERE user_id = ?1",
      "DELETE FROM uploads WHERE user_id = ?1",
      "DELETE FROM email_tokens WHERE user_id = ?1",
      "DELETE FROM sessions WHERE user_id = ?1",
      "DELETE FROM probe_failures WHERE user_id = ?1",
      "DELETE FROM templates WHERE user_id = ?1",
      "DELETE FROM social_posts WHERE user_id = ?1",
      "DELETE FROM social_uploads WHERE user_id = ?1",
      "DELETE FROM social_accounts WHERE user_id = ?1",
      "DELETE FROM social_states WHERE user_id = ?1",
      "DELETE FROM brand_kits WHERE user_id = ?1",
      "DELETE FROM broll_clips WHERE user_id = ?1",
      "DELETE FROM upload_links WHERE user_id = ?1",
      "DELETE FROM test_outbox WHERE email = (SELECT email FROM users WHERE id = ?1)",
      // What staff wrote about this person: on their credits, and on an invite that was theirs alone.
      "UPDATE credit_ledger SET detail_json = json_remove(detail_json, '$.reason') WHERE user_id = ?1 AND json_type(detail_json, '$.reason') IS NOT NULL",
      "UPDATE invites SET note = NULL WHERE max_uses = 1 AND code = (SELECT invite_code FROM users WHERE id = ?1)",
      "DELETE FROM users WHERE id = ?1",
    ]
      .map((sql) => env.DB.prepare(sql).bind(userId))
      .concat(env.DB.prepare("INSERT OR REPLACE INTO purges (prefix, until) VALUES (?1, ?2)").bind(prefix, now() + 24 * 60 * 60)),
  );
  await audit(env, "account_delete", userId);
  await revoke(env, connected);
  try {
    for (const upload of pending) await env.FILES.resumeMultipartUpload(upload.key, upload.r2_upload_id).abort();
    await deletePrefix(env, prefix);
  } catch (error) {
    console.error("files of a deleted account are left for the next sweep", userId, scrub(error, env));
  }
}
