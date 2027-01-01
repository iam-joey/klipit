// What was deleted stays deleted, restores included. D1 can be put back to an earlier moment
// (deploy/cloudflare/RESTORE.md) and then has its deleted accounts again; the files bucket is not put back. So a deletion
// leaves a note there, and nothing is done for an account that has one: no sign-in, no job, no post, no email. The cron
// (and `admin.mjs deletions apply`) delete it again.
import { hmacHex, hmacMatches } from "./crypto";
import type { Env } from "./env";

/** Outside `u/` and `cache/`: no lifecycle rule takes these away (deploy/cloudflare/r2-lifecycle.json). */
export const DELETED = "deleted/";

// Signed with a key that never changes, so that whoever else can write to the bucket cannot delete accounts with it.
const words = (userId: string) => `deleted:${userId}`;

export async function noteDeleted(env: Env, userId: string): Promise<void> {
  await env.FILES.put(DELETED + userId, await hmacHex(env.SIGNUP_HASH_SECRET, words(userId)));
}

export async function wasDeleted(env: Env, userId: string): Promise<boolean> {
  const note = await env.FILES.get(DELETED + userId);
  return note !== null && hmacMatches(env.SIGNUP_HASH_SECRET, new TextEncoder().encode(words(userId)), await note.text());
}
