import { now, type Env } from "./env";

/** The record of sign-ins, resets and deletions: ids only, never an address, a password or a token. */
export async function audit(env: Env, action: string, userId: string | null): Promise<void> {
  await env.DB.prepare("INSERT INTO audit (at, action, user_id) VALUES (?1, ?2, ?3)").bind(now(), action, userId).run();
}
