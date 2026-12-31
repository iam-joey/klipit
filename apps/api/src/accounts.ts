import { audit } from "./audit";
import { hashPassword, randomHex, sha256Hex, verifyPassword } from "./crypto";
import { signupGrant } from "./credits";
import { deleteAccount } from "./deletion";
import { sendMail } from "./email";
import { now, type Env } from "./env";
import { badInput, clientIp, json, Problem, readJson, text, type Context } from "./http";
import { attempt, forget, limit, tooMany } from "./ratelimit";
import { clearedCookie, currentUser, endSession, notSignedIn, notVerified, requireUser, sessionAge, startSession, type User } from "./session";
import { isLoadTestIp } from "./testhooks";
import { checkTurnstile } from "./turnstile";

export const MIN_PASSWORD = 10;
export const MAX_PASSWORD = 128;
const VERIFY_SECONDS = 24 * 60 * 60;
const RESET_SECONDS = 30 * 60;
/** How young a session must be to delete the account without the password. */
const FRESH_SESSION_SECONDS = 10 * 60;

/** Lower case, no spaces, and the shape of an address; null when it is not one. */
export function cleanEmail(email: string): string | null {
  const clean = email.trim().toLowerCase();
  const fine = clean.length <= 254 && /^[^\s@\x00-\x1f\x7f]+@[^\s@.\x00-\x1f\x7f][^\s@\x00-\x1f\x7f]*\.[^\s@.\x00-\x1f\x7f]+$/.test(clean);
  return fine ? clean : null;
}

function checkPassword(password: string): void {
  const length = [...password].length;
  if (length < MIN_PASSWORD) throw badInput(`Use a password of at least ${MIN_PASSWORD} characters.`);
  if (length > MAX_PASSWORD) throw badInput(`Use a password of at most ${MAX_PASSWORD} characters.`);
}

const who = (user: Pick<User, "id" | "email" | "verified_at">) => ({ id: user.id, email: user.email, emailVerified: user.verified_at !== null });

const appUrl = (env: Env) => env.APP_URL.replace(/\/$/, "");

/** A new single-use link by email; earlier links of the same kind stop working. */
async function sendLink(env: Env, user: { id: string; email: string }, kind: "verify" | "reset", passwordHash: string | null = null): Promise<void> {
  const token = randomHex(32);
  const hash = await sha256Hex(token);
  const at = now();
  await env.DB.batch([
    env.DB.prepare("DELETE FROM email_tokens WHERE user_id = ?1 AND kind = ?2").bind(user.id, kind),
    env.DB.prepare("INSERT INTO email_tokens (token_hash, user_id, kind, created_at, expires_at, password_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6)").bind(
      hash,
      user.id,
      kind,
      at,
      at + (kind === "verify" ? VERIFY_SECONDS : RESET_SECONDS),
      passwordHash,
    ),
  ]);
  if (env.TEST_HOOKS === "1") {
    await env.DB.prepare("INSERT INTO test_outbox (email, kind, token) VALUES (?1, ?2, ?3)").bind(user.email, kind, token).run();
  }
  const link = `${appUrl(env)}/${kind}?token=${token}`;
  const mail =
    kind === "verify"
      ? {
          subject: "Confirm your email for Clipkit",
          text: `Open this link to confirm your email address. It works for 24 hours.\n\n${link}\n\nIf you did not make a Clipkit account, ignore this email.`,
        }
      : {
          subject: "Set a new Clipkit password",
          text: `Open this link to choose a new password. It works for 30 minutes.\n\n${link}\n\nIf you did not ask for this, ignore this email: your password stays as it is.`,
        };
  await sendMail(env, { to: user.email, key: `${kind}-${hash.slice(0, 32)}`, ...mail });
}

const logged = (what: string) => (error: unknown) => console.error(what, (error as Error).message);

/**
 * `POST /api/auth/signup {email,password,invite,turnstile}`. The answer is the same whether the address has an account
 * or not, so nobody can find out who has one. No session yet: that comes with signing in after the address is confirmed.
 */
export async function signup({ request, env, ctx }: Context): Promise<Response> {
  const ip = clientIp(request, env);
  if (!isLoadTestIp(env, ip)) await limit(env.DB, `signup:ip:${ip}`, 5, 60 * 60);
  const form = await readJson(request);
  if (env.SIGNUPS === "closed") throw new Problem(403, "bad_input", "Sign-ups are closed.");
  const email = cleanEmail(text(form.email));
  if (!email) throw badInput("That does not look like an email address.");
  const password = text(form.password);
  checkPassword(password);

  const open = env.SIGNUPS === "open" ? 1 : 0;
  const invite = text(form.invite).trim().slice(0, 100);
  const badInvite = new Problem(403, "invite_required", invite ? "That invite code is not right." : "Clipkit is invite-only for now. Enter your invite code.");
  const usable = "SELECT 1 FROM invites WHERE code = ?1 AND uses < max_uses AND (expires_at IS NULL OR expires_at > ?2)";
  if (!open && !(invite && (await env.DB.prepare(usable).bind(invite, now()).first()))) throw badInvite;

  await checkTurnstile(env, text(form.turnstile), ip);
  const hash = await hashPassword(password);
  const id = randomHex(16);
  // One transaction: the invite is checked again where it is used. It is used up for a taken address too, otherwise the
  // code would still work afterwards and so tell that the address has an account.
  const [made] = await env.DB.batch([
    env.DB.prepare(
      `INSERT INTO users (id, email, password_hash, created_at, invite_code)
       SELECT ?3, ?4, ?5, ?2, ?6 WHERE ?7 = 1 OR EXISTS (${usable})
       ON CONFLICT(email) DO NOTHING`,
    ).bind(invite, now(), id, email, hash, open ? null : invite, open),
    env.DB.prepare(`UPDATE invites SET uses = uses + 1 WHERE code = ?1 AND ?3 = 0 AND EXISTS (${usable})`).bind(invite, now(), open),
  ]);
  if (made!.meta.changes === 1) {
    ctx.waitUntil(sendLink(env, { id, email }, "verify", hash).catch(logged("verification email")));
    ctx.waitUntil(audit(env, "signup", id));
  } else {
    ctx.waitUntil(signupAgain(env, email, hash).catch(logged("second sign-up email")));
  }
  return json({ ok: true });
}

/** The address is already known: only its owner, by email, learns that. */
async function signupAgain(env: Env, email: string, passwordHash: string): Promise<void> {
  if ((await attempt(env.DB, `signup:again:${email}`, 3, 60 * 60)) === null) return;
  const user = await env.DB.prepare("SELECT id, email, verified_at FROM users WHERE email = ?1").bind(email).first<User>();
  if (!user) return;
  // Not confirmed yet: a new link, which carries the password typed this time.
  if (!user.verified_at) return sendLink(env, user, "verify", passwordHash);
  await sendMail(env, {
    to: email,
    subject: "You already have a Clipkit account",
    text: `Somebody, probably you, tried to sign up with this address. You already have an account.\n\nSign in: ${appUrl(env)}/signin\nForgot your password: ${appUrl(env)}/forgot`,
    key: `again-${randomHex(16)}`,
  });
}

const badLink = () => new Problem(400, "bad_token", "That link is old or already used.", "Ask for a new one.");

/** `POST /api/auth/verify {token}`: confirms the address and gives the welcome credits. It signs nobody in. */
export async function verify({ request, env }: Context): Promise<Response> {
  await limit(env.DB, `token:ip:${clientIp(request, env)}`, 10, 10 * 60);
  const token = text((await readJson(request)).token);
  if (!token) throw badLink();
  const hash = await sha256Hex(token);
  const at = now();
  const whose = "(SELECT user_id FROM email_tokens WHERE token_hash = ?1 AND kind = 'verify' AND expires_at > unixepoch())";
  const results = await env.DB.batch<{ id: string; email: string }>([
    env.DB.prepare(
      `UPDATE users SET verified_at = ?2, password_hash = COALESCE((SELECT password_hash FROM email_tokens WHERE token_hash = ?1), password_hash)
       WHERE id = ${whose} AND verified_at IS NULL`,
    ).bind(hash, at),
    signupGrant(env, whose, hash),
    env.DB.prepare("UPDATE email_tokens SET used_at = COALESCE(used_at, ?2) WHERE token_hash = ?1").bind(hash, at),
    env.DB.prepare(`SELECT id, email FROM users WHERE id = ${whose}`).bind(hash),
  ]);
  const found = results[3]!.results[0];
  // Asking twice with the same good link is fine: nothing happens the second time.
  if (!found) throw badLink();
  if (results[0]!.meta.changes) await audit(env, "verify", found.id);
  return json({ ok: true, email: found.email });
}

// A password nobody has, so that an unknown email costs the same time as a wrong password.
let dummy: Promise<string> | undefined;

/** `POST /api/auth/signin {email,password}` */
export async function signin({ request, env, ctx }: Context): Promise<Response> {
  const form = await readJson(request);
  const email = cleanEmail(text(form.email)) ?? "";
  const password = text(form.password).slice(0, MAX_PASSWORD * 2);
  const ip = clientIp(request, env);
  const ipName = `signin:ip:${ip}`;
  const byIp = isLoadTestIp(env, ip) ? 0 : await attempt(env.DB, ipName, 30, 15 * 60);
  const emailName = `signin:email:${email}`;
  if (byIp === null || (await attempt(env.DB, emailName, 10, 15 * 60)) === null) throw tooMany();

  const user = email
    ? await env.DB.prepare("SELECT id, email, password_hash, verified_at FROM users WHERE email = ?1 AND disabled = 0").bind(email).first<User>()
    : null;
  dummy ??= hashPassword(randomHex(16));
  const matches = await verifyPassword(password, user?.password_hash ?? (await dummy));
  if (!user || !matches) {
    await audit(env, "signin_failed", user?.id ?? null);
    throw new Problem(401, "not_signed_in", "The email or the password is not right.");
  }

  // Only failures count.
  await env.DB.batch([await forget(env.DB, emailName), env.DB.prepare("DELETE FROM rate_events WHERE id = ?1").bind(byIp)]);
  if (!user.verified_at) {
    const recent = await env.DB.prepare("SELECT 1 FROM email_tokens WHERE user_id = ?1 AND kind = 'verify' AND created_at > ?2")
      .bind(user.id, now() - 10 * 60)
      .first();
    if (!recent) ctx.waitUntil(sendLink(env, user, "verify", user.password_hash).catch(logged("verification email")));
    throw notVerified();
  }
  await audit(env, "signin", user.id);
  return json(who(user), 200, { "set-cookie": await startSession(env, user.id) });
}

export async function signout({ request, env }: Context): Promise<Response> {
  await endSession(env, request);
  return json({ ok: true }, 200, { "set-cookie": clearedCookie() });
}

/** `POST /api/auth/forgot {email}`: the answer never says whether there is such an account. */
export async function forgot({ request, env, ctx }: Context): Promise<Response> {
  const ip = clientIp(request, env);
  await limit(env.DB, `forgot:ip:${ip}`, 10, 60 * 60);
  const form = await readJson(request);
  const email = cleanEmail(text(form.email));
  if (!email) throw badInput("That does not look like an email address.");
  if (env.TURNSTILE_ON_FORGOT === "1") await checkTurnstile(env, text(form.turnstile), ip);
  ctx.waitUntil(
    (async () => {
      if ((await attempt(env.DB, `forgot:email:${email}`, 3, 60 * 60)) === null) return;
      const user = await env.DB.prepare("SELECT id, email FROM users WHERE email = ?1 AND disabled = 0").bind(email).first<{ id: string; email: string }>();
      if (user) await sendLink(env, user, "reset");
    })().catch(logged("reset email")),
  );
  return json({ ok: true });
}

/** `POST /api/auth/reset {token,password}`: every session ends. The link proves the address, so it also confirms it. */
export async function reset({ request, env }: Context): Promise<Response> {
  await limit(env.DB, `token:ip:${clientIp(request, env)}`, 10, 10 * 60);
  const form = await readJson(request);
  const password = text(form.password);
  checkPassword(password);
  const token = text(form.token);
  const hash = await sha256Hex(token);
  const whose = "(SELECT user_id FROM email_tokens WHERE token_hash = ?1 AND kind = 'reset' AND used_at IS NULL AND expires_at > unixepoch())";
  const owner = token ? await env.DB.prepare(`SELECT ${whose} AS id`).bind(hash).first<{ id: string | null }>() : null;
  if (!owner?.id) throw badLink();
  const stored = await hashPassword(password);
  const at = now();
  const [changed] = await env.DB.batch([
    env.DB.prepare(`UPDATE users SET password_hash = ?2, verified_at = COALESCE(verified_at, ?3) WHERE id = ${whose}`).bind(hash, stored, at),
    signupGrant(env, whose, hash),
    env.DB.prepare(`DELETE FROM sessions WHERE user_id = ${whose}`).bind(hash),
    // Last, because the statements above find the account through the unused link.
    env.DB.prepare("UPDATE email_tokens SET used_at = ?2 WHERE token_hash = ?1 AND used_at IS NULL").bind(hash, at),
  ]);
  if (changed!.meta.changes === 0) throw badLink();
  await audit(env, "password_reset", owner.id);
  return json({ ok: true });
}

export async function getMe({ request, env }: Context): Promise<Response> {
  const user = await currentUser(env, request);
  if (!user) throw notSignedIn(env);
  return json(who(user));
}

/** `DELETE /api/me {password?}`: the account, its rows and its files. An old session must give the password. */
export async function deleteMe(context: Context): Promise<Response> {
  const { env, request } = context;
  const user = await requireUser(context);
  const password = request.body ? text((await readJson(request)).password) : "";
  if (password) {
    await limit(env.DB, `delete:user:${user.id}`, 10, 15 * 60);
    if (!(await verifyPassword(password.slice(0, MAX_PASSWORD * 2), user.password_hash))) throw new Problem(403, "bad_input", "The password is not right.");
  } else if ((await sessionAge(env, request)) > FRESH_SESSION_SECONDS) {
    throw new Problem(403, "password_needed", "Confirm it is you first.", "Sign out, sign in again, and delete the account within 10 minutes.");
  }
  await deleteAccount(env, user.id);
  return json({ ok: true }, 200, { "set-cookie": clearedCookie() });
}
