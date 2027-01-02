import { audit } from "./audit";
import { hashPassword, randomHex, sha256Hex, verifyPassword } from "./crypto";
import { signupGrant } from "./credits";
import { deleteAccount } from "./deletion";
import { isDisposable } from "./disposable";
import { sendMail } from "./email";
import { accountDeletedEmail, alreadyHaveAccountEmail, resetEmail, verifyEmail } from "./emails";
import { now, type Env } from "./env";
import { addressKey, badInput, clientIp, json, Problem, readJson, text, type Context } from "./http";
import { enabledPlatforms } from "./posting/accounts";
import { attempt, forget, limit, tooMany, unattempt } from "./ratelimit";
import { scrub } from "./scrub";
import { report } from "./sentry";
import { wasDeleted } from "./tombstones";
import { clearedCookie, currentUser, endSession, notSignedIn, requireUser, sessionAge, startSession, type User } from "./session";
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
  // No brackets, quotes or commas: a mail provider could read those as another address.
  const fine = clean.length <= 254 && /^[a-z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(clean);
  return fine ? clean : null;
}

function checkPassword(password: string): void {
  const length = [...password].length;
  if (length < MIN_PASSWORD) throw badInput(`Use a password of at least ${MIN_PASSWORD} characters.`);
  if (length > MAX_PASSWORD) throw badInput(`Use a password of at most ${MAX_PASSWORD} characters.`);
}

const who = (user: Pick<User, "id" | "email" | "verified_at">) => ({ id: user.id, email: user.email, emailVerified: user.verified_at !== null });

/**
 * A new single-use link by email. A new reset link ends the earlier ones. Confirmation links stay, each with the password
 * of its own sign-up, so that somebody else's sign-up cannot take the owner's link away.
 */
async function sendLink(env: Env, user: { id: string; email: string }, kind: "verify" | "reset", passwordHash: string | null = null): Promise<void> {
  const token = randomHex(32);
  const hash = await sha256Hex(token);
  const at = now();
  await env.DB.batch([
    env.DB.prepare("DELETE FROM email_tokens WHERE user_id = ?1 AND kind = 'reset' AND ?2 = 'reset'").bind(user.id, kind),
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
  const mail = (kind === "verify" ? verifyEmail : resetEmail)(env.APP_URL, token);
  await sendMail(env, { to: user.email, key: `${kind}-${hash.slice(0, 32)}`, ...mail });
}

/** An email that could not be sent: the person is not told, so we have to be. */
const logged = (env: Env, what: string) => async (error: unknown) => {
  console.error(what, scrub(error, env));
  await report(env, error, { where: "request" });
};

/**
 * `POST /api/auth/signup {email,password,invite,turnstile}`. The answer is the same whether the address has an account
 * or not, so nobody can find out who has one. No session yet: that comes with signing in after the address is confirmed.
 */
export async function signup({ request, env, ctx }: Context): Promise<Response> {
  const ip = clientIp(request, env);
  if (!isLoadTestIp(env, ip)) await limit(env.DB, `signup:ip:${addressKey(ip)}`, 5, 60 * 60);
  const form = await readJson(request);
  if (env.SIGNUPS === "closed") throw new Problem(403, "bad_input", "Sign-ups are closed.");
  const email = cleanEmail(text(form.email));
  if (!email) throw badInput("That does not look like an email address.");
  if (isDisposable(email)) throw badInput("Clipkit does not take throwaway email addresses.", "Use an address you keep.");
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
  // The account has no password until the one typed here is typed again with the emailed link (see `verify`).
  // One transaction: the invite is checked again where it is used. It is used up for a taken address too, otherwise the
  // code would still work afterwards and so tell that the address has an account.
  const [made] = await env.DB.batch([
    env.DB.prepare(
      `INSERT INTO users (id, email, password_hash, created_at, invite_code)
       SELECT ?3, ?4, '!', ?2, ?5 WHERE ?6 = 1 OR EXISTS (${usable})
       ON CONFLICT(email) DO NOTHING`,
    ).bind(invite, now(), id, email, open ? null : invite, open),
    env.DB.prepare(`UPDATE invites SET uses = uses + 1 WHERE code = ?1 AND ?3 = 0 AND EXISTS (${usable})`).bind(invite, now(), open),
  ]);
  if (made!.meta.changes === 1) {
    ctx.waitUntil(sendLink(env, { id, email }, "verify", hash).catch(logged(env, "verification email")));
    ctx.waitUntil(audit(env, "signup", id));
  } else {
    ctx.waitUntil(signupAgain(env, email, hash).catch(logged(env, "second sign-up email")));
  }
  return json({ ok: true });
}

/** The address is already known: only its owner, by email, learns that. */
async function signupAgain(env: Env, email: string, passwordHash: string): Promise<void> {
  if ((await attempt(env.DB, `signup:again:${email}`, 3, 60 * 60)) === null) return;
  const user = await env.DB.prepare("SELECT id, email, verified_at FROM users WHERE email = ?1").bind(email).first<User>();
  if (!user) return;
  // Not confirmed yet: one more link, which goes with the password typed this time.
  if (!user.verified_at) return sendLink(env, user, "verify", passwordHash);
  await sendMail(env, { to: email, key: `again-${randomHex(16)}`, ...alreadyHaveAccountEmail(env.APP_URL) });
}

const badLink = () => new Problem(400, "bad_token", "That link is old or already used.", "Ask for a new one.");

/**
 * `POST /api/auth/verify {token,password}`: the link proves the address, the password that whoever signed up is the one
 * at the address. Both together confirm it and give the welcome credits. It signs nobody in.
 */
export async function verify({ request, env }: Context): Promise<Response> {
  await limit(env.DB, `token:ip:${addressKey(clientIp(request, env))}`, 10, 10 * 60);
  const form = await readJson(request);
  const token = text(form.token);
  if (!token) throw badLink();
  const hash = await sha256Hex(token);
  const at = now();
  const owner = await env.DB.prepare(
    `SELECT u.id, u.email, u.verified_at FROM email_tokens t JOIN users u ON u.id = t.user_id
     WHERE t.token_hash = ?1 AND t.kind = 'verify' AND t.expires_at > ?2`,
  )
    .bind(hash, at)
    .first<{ id: string; email: string; verified_at: number | null }>();
  if (!owner) throw badLink();
  // Asking again with a good link is fine: nothing happens.
  if (owner.verified_at) return json({ ok: true, email: owner.email });

  const password = text(form.password).slice(0, MAX_PASSWORD * 2);
  if (!password) throw new Problem(400, "password_needed", "Type the password you chose when you signed up.");
  // This link's password first, then those of the other sign-ups: any link proves the same address.
  const { results } = await env.DB.prepare(
    `SELECT password_hash FROM email_tokens WHERE user_id = ?1 AND kind = 'verify' AND expires_at > ?2
     ORDER BY token_hash = ?3 DESC, created_at DESC LIMIT 5`,
  )
    .bind(owner.id, at, hash)
    .all<{ password_hash: string }>();
  let chosen: string | null = null;
  for (const row of results) {
    if (await verifyPassword(password, row.password_hash)) {
      chosen = row.password_hash;
      break;
    }
  }
  if (!chosen) {
    throw new Problem(403, "bad_input", "That is not the password chosen at sign-up.", 'Try again, or set a new one with "Forgot your password".');
  }
  const [confirmed] = await env.DB.batch([
    env.DB.prepare("UPDATE users SET verified_at = ?2, password_hash = ?3 WHERE id = ?1 AND verified_at IS NULL").bind(owner.id, at, chosen),
    await signupGrant(env, owner),
    env.DB.prepare("UPDATE email_tokens SET used_at = COALESCE(used_at, ?2) WHERE token_hash = ?1").bind(hash, at),
  ]);
  if (confirmed!.meta.changes) await audit(env, "verify", owner.id);
  return json({ ok: true, email: owner.email });
}

// The hash of a password nobody has, so that an unknown email costs the same time as a wrong password.
const NOBODY = "scrypt$16384$8$5$QkTTpAP3TZZcLc_6O5TGHQ$3G4iG55-OkwDCcAYnBx9ASCvfF5wWc9l2U9KCqBLKi0";

/**
 * `POST /api/auth/signin {email,password,turnstile?}`. After three failures for an address the bot check is needed too.
 * An unconfirmed account answers like a wrong password, so that signing up and then in tells nothing about an address.
 */
export async function signin({ request, env }: Context): Promise<Response> {
  const form = await readJson(request);
  const email = cleanEmail(text(form.email)) ?? "";
  const password = text(form.password).slice(0, MAX_PASSWORD * 2);
  const ip = clientIp(request, env);
  const byIp = isLoadTestIp(env, ip) ? undefined : await attempt(env.DB, `signin:ip:${addressKey(ip)}`, 30, 15 * 60);
  const emailName = `signin:email:${email}`;
  const byEmail = byIp === null ? null : await attempt(env.DB, emailName, 10, 15 * 60);
  if (!byEmail) throw tooMany();
  if (byEmail.count > 3) {
    try {
      await checkTurnstile(env, text(form.turnstile), ip);
    } catch (error) {
      // No password was tried: it must not count towards locking the account.
      await unattempt(env.DB, byEmail.id);
      throw error;
    }
  }

  const user = email
    ? await env.DB.prepare("SELECT id, email, password_hash, verified_at FROM users WHERE email = ?1 AND verified_at IS NOT NULL AND disabled = 0")
        .bind(email)
        .first<User>()
    : null;
  const matches = await verifyPassword(password, user?.password_hash ?? NOBODY);
  const wrong = new Problem(401, "not_signed_in", "The email or the password is not right.", "If you have just signed up, open the link we emailed you first.");
  const cookie = user && matches ? await startSession(env, user.id, user.password_hash) : null;
  if (!user || !cookie) {
    await audit(env, "signin_failed", user?.id ?? null);
    throw wrong;
  }

  // Only failures count.
  await (await forget(env.DB, emailName)).run();
  if (byIp) await unattempt(env.DB, byIp.id);
  await audit(env, "signin", user.id);
  return json(who(user), 200, { "set-cookie": cookie });
}

export async function signout({ request, env }: Context): Promise<Response> {
  await endSession(env, request);
  return json({ ok: true }, 200, { "set-cookie": clearedCookie() });
}

/** `POST /api/auth/forgot {email}`: the answer never says whether there is such an account. */
export async function forgot({ request, env, ctx }: Context): Promise<Response> {
  const ip = clientIp(request, env);
  await limit(env.DB, `forgot:ip:${addressKey(ip)}`, 10, 60 * 60);
  const form = await readJson(request);
  const email = cleanEmail(text(form.email));
  if (!email) throw badInput("That does not look like an email address.");
  await checkTurnstile(env, text(form.turnstile), ip);
  ctx.waitUntil(
    (async () => {
      if ((await attempt(env.DB, `forgot:email:${email}`, 3, 60 * 60)) === null) return;
      const user = await env.DB.prepare("SELECT id, email FROM users WHERE email = ?1 AND disabled = 0").bind(email).first<{ id: string; email: string }>();
      if (user && !(await wasDeleted(env, user.id))) await sendLink(env, user, "reset");
    })().catch(logged(env, "reset email")),
  );
  return json({ ok: true });
}

/** `POST /api/auth/reset {token,password}`: every session ends. The link proves the address, so it also confirms it. */
export async function reset({ request, env }: Context): Promise<Response> {
  await limit(env.DB, `token:ip:${addressKey(clientIp(request, env))}`, 10, 10 * 60);
  const form = await readJson(request);
  const password = text(form.password);
  checkPassword(password);
  const token = text(form.token);
  const hash = await sha256Hex(token);
  const whose = "(SELECT user_id FROM email_tokens WHERE token_hash = ?1 AND kind = 'reset' AND used_at IS NULL AND expires_at > unixepoch())";
  const owner = token ? await env.DB.prepare(`SELECT id, email FROM users WHERE id = ${whose}`).bind(hash).first<{ id: string; email: string }>() : null;
  if (!owner) throw badLink();
  const stored = await hashPassword(password);
  const at = now();
  const [changed] = await env.DB.batch([
    env.DB.prepare(`UPDATE users SET password_hash = ?2, verified_at = COALESCE(verified_at, ?3) WHERE id = ${whose}`).bind(hash, stored, at),
    await signupGrant(env, owner),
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
  // `posting`: where clips can be posted to. `editor`: whether the website shows the editor's pages (the brand kit and templates). `faceless`: the page for videos
  // from an idea. `motion`: whether "Edit my video" offers motion graphics. `clean`: whether it offers the clean look.
  const wants = await env.DB.prepare("SELECT email_ready FROM users WHERE id = ?1").bind(user.id).first<{ email_ready: number }>();
  return json({ ...who(user), emailReady: wants?.email_ready === 1, editor: env.EDITOR_ENABLED === "true", faceless: env.FACELESS_ENABLED === "true", motion: env.MOTION_ENABLED === "true", clean: env.CLEAN_ENABLED === "true", broll: env.BROLL_ENABLED === "true", posting: enabledPlatforms(env) });
}

/** `PATCH /api/me {emailReady}`: whether to be emailed when a video is ready. */
export async function patchMe(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { emailReady } = await readJson(context.request);
  if (typeof emailReady !== "boolean") throw badInput("Say true or false for emailReady.");
  await context.env.DB.prepare("UPDATE users SET email_ready = ?2 WHERE id = ?1").bind(user.id, emailReady ? 1 : 0).run();
  return json({ ok: true, emailReady });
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
  const goodbye = { to: user.email, key: `deleted-${user.id}`, ...accountDeletedEmail(env.APP_URL) };
  context.ctx.waitUntil(sendMail(env, goodbye).catch(logged(env, "account deleted email")));
  return json({ ok: true }, 200, { "set-cookie": clearedCookie() });
}
