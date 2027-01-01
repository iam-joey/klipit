// What was deleted stays deleted, restores included. D1 can be put back to an earlier moment
// (deploy/cloudflare/RESTORE.md) and then has its deleted accounts again; the files bucket is not put back. So a deletion
// leaves a note there, and nothing is done for an account that has one: no sign-in, no job, no post, no email. The cron
// (and `admin.mjs deletions apply`) delete it again.
import { hmacHex, hmacMatches } from "./crypto";
import { secretIsGood, type Env } from "./env";

/** Outside `u/` and `cache/`: no lifecycle rule takes these away (deploy/cloudflare/r2-lifecycle.json). */
export const DELETED = "deleted/";

// Signed, so that whoever else can write to the bucket cannot delete accounts with it. The key is for this alone
// (DELETION_NOTE_KEY): one changed after a leak stays listed in DELETION_NOTE_KEY_PREVIOUS, or the notes made with it
// would stop counting and a restore would bring those accounts back.
const words = (userId: string) => `deleted:${userId}`;

/** Throws without a key: an account is not deleted with no note of it. */
export async function noteDeleted(env: Env, userId: string): Promise<void> {
  if (!secretIsGood(env.DELETION_NOTE_KEY)) throw new Error("DELETION_NOTE_KEY is missing or shorter than 32 characters: no account can be deleted");
  await env.FILES.put(DELETED + userId, await hmacHex(env.DELETION_NOTE_KEY, words(userId)));
}

export async function wasDeleted(env: Env, userId: string): Promise<boolean> {
  const note = await env.FILES.get(DELETED + userId);
  if (!note) return false;
  const signature = await note.text();
  const keys = [env.DELETION_NOTE_KEY, ...(env.DELETION_NOTE_KEY_PREVIOUS ?? "").split(",")].map((key) => key?.trim()).filter(secretIsGood);
  for (const key of keys) {
    if (await hmacMatches(key!, new TextEncoder().encode(words(userId)), signature)) return true;
  }
  return false;
}
