import { randomHex, sha256Hex } from "./crypto";
import { now, type Env } from "./env";
import { Problem, type Context } from "./http";
import { wasDeleted } from "./tombstones";

/** `__Host-`: the browser takes it only from this very host, over https, so no other host of the zone can plant one. */
export const COOKIE = "__Host-clipkit_session";
const SESSION_SECONDS = 30 * 24 * 60 * 60;

export interface User {
  id: string;
  email: string;
  password_hash: string;
  verified_at: number | null;
}

export function cookieValue(request: Request): string | null {
  for (const pair of (request.headers.get("cookie") ?? "").split(";")) {
    const [key, ...value] = pair.trim().split("=");
    if (key === COOKIE) return value.join("=") || null;
  }
  return null;
}

const cookie = (value: string, maxAge: number) => `${COOKIE}=${value}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=${maxAge}`;

export const clearedCookie = () => cookie("", 0);

/**
 * Makes a session and gives the `set-cookie` header for it; null when the password that was checked is no longer the
 * account's (a reset went through meanwhile, which ends every session), or the account was deleted and a restore
 * brought it back.
 */
export async function startSession(env: Env, userId: string, passwordHash: string): Promise<string | null> {
  if (await wasDeleted(env, userId)) return null;
  const token = randomHex(32);
  const at = now();
  const added = await env.DB.prepare(
    `INSERT INTO sessions (id_hash, user_id, created_at, expires_at)
     SELECT ?1, id, ?3, ?4 FROM users WHERE id = ?2 AND password_hash = ?5 AND disabled = 0`,
  )
    .bind(await sha256Hex(token), userId, at, at + SESSION_SECONDS, passwordHash)
    .run();
  return added.meta.changes ? cookie(token, SESSION_SECONDS) : null;
}

export async function endSession(env: Env, request: Request): Promise<void> {
  const token = cookieValue(request);
  if (token) await env.DB.prepare("DELETE FROM sessions WHERE id_hash = ?1").bind(await sha256Hex(token)).run();
}

export async function currentUser(env: Env, request: Request): Promise<User | null> {
  const token = cookieValue(request);
  if (!token) return null;
  return env.DB.prepare(
    `SELECT u.id, u.email, u.password_hash, u.verified_at FROM sessions s JOIN users u ON u.id = s.user_id
     WHERE s.id_hash = ?1 AND s.expires_at > ?2 AND u.disabled = 0`,
  )
    .bind(await sha256Hex(token), now())
    .first<User>();
}

/** How long ago the request's session began, in seconds. */
export async function sessionAge(env: Env, request: Request): Promise<number> {
  const token = cookieValue(request);
  if (!token) return Infinity;
  const row = await env.DB.prepare("SELECT created_at FROM sessions WHERE id_hash = ?1").bind(await sha256Hex(token)).first<{ created_at: number }>();
  return row ? now() - row.created_at : Infinity;
}

export const notSignedIn = (env: Env) =>
  new Problem(401, "not_signed_in", "Sign in to use Clipkit.", null, env.SIGNUPS === "invite" ? { invite_required: true } : {});

/**
 * The signed-in user; everything they then read or change is filtered by `user.id`. Only a confirmed address gets a
 * session, so there is no second check for that.
 */
export async function requireUser({ env, request }: Context): Promise<User> {
  const user = await currentUser(env, request);
  if (!user) throw notSignedIn(env);
  return user;
}
