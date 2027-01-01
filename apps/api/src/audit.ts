import { now, type Env } from "./env";

/** The record of sign-ins, resets and deletions: ids only, never an address, a password or a token. */
export async function audit(env: Env, action: string, userId: string | null, /** The admin, where one did it from the website. */ by: string | null = null): Promise<void> {
  await env.DB.prepare("INSERT INTO audit (at, action, user_id, by_account) VALUES (?1, ?2, ?3, ?4)").bind(now(), action, userId, by).run();
}
