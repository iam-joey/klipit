import { hashPassword, randomHex, sha256Hex, verifyPassword } from "./crypto";
import { signupGrant } from "./credits";
import { sendMail } from "./email";
import { now, type Env } from "./env";
import { badInput, clientIp, json, Problem, readJson, text, type Context } from "./http";
import { attempt, limit, tooMany } from "./ratelimit";
import { clearedCookie, currentUser, endSession, notSignedIn, requireUser, startSession, type User } from "./session";
import { deleteAccount } from "./deletion";
import { checkTurnstile } from "./turnstile";

export const MIN_PASSWORD = 10;
const MAX_PASSWORD = 200;
const VERIFY_SECONDS = 24 * 60 * 60;
const RESET_SECONDS = 60 * 60;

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

/** A new single-use link by email. Earlier links of the same kind stop working when this one is used. */
async function sendLink(env: Env, user: { id: string; email: string }, kind: "verify" | "reset"): Promise<void> {
  const token = randomHex(32);
  const hash = await sha256Hex(token);
  const at = now();
  await env.DB.prepare("INSERT INTO email_tokens (token_hash, user_id, kind, created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)")
    .bind(hash, user.id, kind, at, at + (kind === "verify" ? VERIFY_SECONDS : RESET_SECONDS))
    .run();
  const link = `${env.APP_URL.replace(/\/$/, "")}/${kind}?token=${token}`;
  const mail =
    kind === "verify"
      ? {
          subject: "Confirm your email for Clipkit",
          text: `Open this link to confirm your email address. It works for 24 hours.\n\n${link}\n\nIf you did not make a Clipkit account, ignore this email.`,
        }
      : {
          subject: "Set a new Clipkit password",
          text: `Open this link to choose a new password. It works for 1 hour.\n\n${link}\n\nIf you did not ask for this, ignore this email: your password stays as it is.`,
        };
  await sendMail(env, { to: user.email, key: `${kind}-${hash.slice(0, 32)}`, ...mail });
}

/** `POST /api/auth/signup {email,password,invite,turnstile}`: makes the account and signs in. No credits until confirmed. */
export async function signup({ request, env }: Context): Promise<Response> {
  const ip = clientIp(request);
  await limit(env.DB, `signup:ip:${ip}`, 20, 60 * 60);
  const form = await readJson(request);
  if (env.SIGNUPS === "closed") throw new Problem(403, "bad_input", "Sign-ups are closed.");
  const email = cleanEmail(text(form.email));
  if (!email) throw badInput("That does not look like an email address.");
  const password = text(form.password);
  checkPassword(password);

  const open = env.SIGNUPS === "open";
  const invite = text(form.invite).trim().slice(0, 100);
  const badInvite = new Problem(403, "invite_required", invite ? "That invite code is not right." : "Clipkit is invite-only for now. Enter your invite code.");
  const usable = "SELECT 1 FROM invites WHERE code = ?1 AND uses < max_uses AND (expires_at IS NULL OR expires_at > ?2)";
  if (!open && !(invite && (await env.DB.prepare(usable).bind(invite, now()).first()))) throw badInvite;

  await checkTurnstile(env, text(form.turnstile), ip);

  const taken = () => new Problem(409, "bad_input", "There is an account with that email already.", "Sign in, or use “Forgot password”.");
  if (await env.DB.prepare("SELECT 1 FROM users WHERE email = ?1").bind(email).first()) throw taken();

  const user = { id: randomHex(16), email, verified_at: null };
  const hash = await hashPassword(password);
  try {
    // One transaction: the invite is checked again where the account is written, so a code cannot be used twice at once.
    const [made] = await env.DB.batch([
      env.DB.prepare(
        `INSERT INTO users (id, email, password_hash, created_at, invite_code)
         SELECT ?3, ?4, ?5, ?2, ?6 WHERE ?7 = 1 OR EXISTS (${usable})`,
      ).bind(invite, now(), user.id, email, hash, open ? null : invite, open ? 1 : 0),
      env.DB.prepare("UPDATE invites SET uses = uses + 1 WHERE code = ?1 AND ?3 = 0 AND EXISTS (SELECT 1 FROM users WHERE id = ?2)").bind(
        invite,
        user.id,
        open ? 1 : 0,
      ),
    ]);
    if (made!.meta.changes === 0) throw badInvite;
  } catch (error) {
    if (String(error).includes("UNIQUE")) throw taken();
    throw error;
  }
  // The account exists even if the email fails; signing in later sends a new link.
  await sendLink(env, user, "verify").catch((error) => console.error("verification email", error));
  return json(who(user), 200, { "set-cookie": await startSession(env, user.id) });
}

const badLink = () => new Problem(400, "bad_input", "That link is old or already used.", "Ask for a new one.");

/** `POST /api/auth/verify {token}`: confirms the address and gives the welcome credits. It signs nobody in. */
export async function verify({ request, env }: Context): Promise<Response> {
  await limit(env.DB, `verify:ip:${clientIp(request)}`, 30, 60 * 60);
  const token = text((await readJson(request)).token);
  if (!token) throw badLink();
  const hash = await sha256Hex(token);
  const at = now();
  const whose = "(SELECT user_id FROM email_tokens WHERE token_hash = ?1 AND kind = 'verify' AND expires_at > unixepoch())";
  const results = await env.DB.batch<{ email: string }>([
    env.DB.prepare(`UPDATE users SET verified_at = COALESCE(verified_at, ?2) WHERE id = ${whose}`).bind(hash, at),
    signupGrant(env, whose, hash),
    env.DB.prepare("UPDATE email_tokens SET used_at = COALESCE(used_at, ?2) WHERE token_hash = ?1").bind(hash, at),
    env.DB.prepare(`SELECT email FROM users WHERE id = ${whose}`).bind(hash),
  ]);
  const found = results[3]!.results[0];
  // Asking twice with the same good link is fine: nothing happens the second time.
  if (!found) throw badLink();
  return json({ ok: true, email: found.email });
}

// A password nobody has, so that an unknown email costs the same time as a wrong password.
let dummy: Promise<string> | undefined;

/** `POST /api/auth/signin {email,password}` */
export async function signin({ request, env, ctx }: Context): Promise<Response> {
  const form = await readJson(request);
  const email = cleanEmail(text(form.email)) ?? "";
  const password = text(form.password).slice(0, MAX_PASSWORD * 2);
  const byIp = await attempt(env.DB, `signin:ip:${clientIp(request)}`, 30, 15 * 60);
  const emailKey = `signin:email:${email}`;
  if (byIp === null || (await attempt(env.DB, emailKey, 5, 15 * 60)) === null) throw tooMany();

  const user = email
    ? await env.DB.prepare("SELECT id, email, password_hash, verified_at FROM users WHERE email = ?1 AND disabled = 0").bind(email).first<User>()
    : null;
  dummy ??= hashPassword(randomHex(16));
  const matches = await verifyPassword(password, user?.password_hash ?? (await dummy));
  if (!user || !matches) throw new Problem(401, "not_signed_in", "The email or the password is not right.");

  // Only failures count.
  await env.DB.batch([
    env.DB.prepare("DELETE FROM rate_events WHERE key = ?1").bind(emailKey),
    env.DB.prepare("DELETE FROM rate_events WHERE id = ?1").bind(byIp),
  ]);
  if (!user.verified_at) {
    const recent = await env.DB.prepare("SELECT 1 FROM email_tokens WHERE user_id = ?1 AND kind = 'verify' AND created_at > ?2")
      .bind(user.id, now() - 10 * 60)
      .first();
    if (!recent) ctx.waitUntil(sendLink(env, user, "verify").catch((error) => console.error("verification email", error)));
  }
  return json(who(user), 200, { "set-cookie": await startSession(env, user.id) });
}

export async function signout({ request, env }: Context): Promise<Response> {
  await endSession(env, request);
  return json({ ok: true }, 200, { "set-cookie": clearedCookie() });
}

/** `POST /api/auth/forgot {email}`: the answer never says whether there is such an account. */
export async function forgot({ request, env, ctx }: Context): Promise<Response> {
  await limit(env.DB, `forgot:ip:${clientIp(request)}`, 10, 60 * 60);
  const email = cleanEmail(text((await readJson(request)).email));
  if (!email) throw badInput("That does not look like an email address.");
  ctx.waitUntil(
    (async () => {
      if ((await attempt(env.DB, `forgot:email:${email}`, 3, 60 * 60)) === null) return;
      const user = await env.DB.prepare("SELECT id, email FROM users WHERE email = ?1 AND disabled = 0").bind(email).first<{ id: string; email: string }>();
      if (user) await sendLink(env, user, "reset");
    })().catch((error) => console.error("reset email", error)),
  );
  return json({ ok: true });
}

/** `POST /api/auth/reset {token,password}`: every session ends. The link proves the address, so it also confirms it. */
export async function reset({ request, env }: Context): Promise<Response> {
  await limit(env.DB, `reset:ip:${clientIp(request)}`, 20, 60 * 60);
  const form = await readJson(request);
  const password = text(form.password);
  checkPassword(password);
  const token = text(form.token);
  const hash = await sha256Hex(token);
  const whose = "(SELECT user_id FROM email_tokens WHERE token_hash = ?1 AND kind = 'reset' AND used_at IS NULL AND expires_at > unixepoch())";
  if (!token || !(await env.DB.prepare(`SELECT 1 WHERE ${whose} IS NOT NULL`).bind(hash).first())) throw badLink();
  const stored = await hashPassword(password);
  const at = now();
  const [changed] = await env.DB.batch([
    env.DB.prepare(`UPDATE users SET password_hash = ?2, verified_at = COALESCE(verified_at, ?3) WHERE id = ${whose}`).bind(hash, stored, at),
    signupGrant(env, whose, hash),
    env.DB.prepare(`DELETE FROM sessions WHERE user_id = ${whose}`).bind(hash),
    // Last, because the statements above find the account through the unused link.
    env.DB.prepare(`UPDATE email_tokens SET used_at = ?2 WHERE kind = 'reset' AND used_at IS NULL AND user_id = ${whose}`).bind(hash, at),
  ]);
  if (changed!.meta.changes === 0) throw badLink();
  return json({ ok: true });
}

export async function getMe({ request, env }: Context): Promise<Response> {
  const user = await currentUser(env, request);
  if (!user) throw notSignedIn(env);
  return json(who(user));
}

/** `DELETE /api/me`: the account, its rows and its files. */
export async function deleteMe(context: Context): Promise<Response> {
  const user = await requireUser(context);
  await deleteAccount(context.env, user.id);
  return json({ ok: true }, 200, { "set-cookie": clearedCookie() });
}
