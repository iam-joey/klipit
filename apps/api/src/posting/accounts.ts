// Connecting and disconnecting the accounts clips are posted to (docs/phase6-posting.md). Their tokens are kept sealed
// (crypto.ts) and are opened only to call the platform they are of.
import { audit } from "../audit";
import { randomHex, seal, sha256Hex, unseal } from "../crypto";
import { now, type Env } from "../env";
import { json, notFound, Problem, type Context } from "../http";
import { limit } from "../ratelimit";
import { scrub } from "../scrub";
import { currentUser, requireUser } from "../session";
import { facebook } from "./facebook";
import { Later, PLATFORMS, Reconnect, Rejected, type Found, type Platform, type PlatformName, type Tokens } from "./platform";
import { creator, tiktok } from "./tiktok";
import { youtube } from "./youtube";

export const CONNECTORS: Record<PlatformName, Platform> = { youtube, tiktok, facebook };
const MOST_ACCOUNTS = 20;
const STATE_SECONDS = 10 * 60;
/** A new access token is fetched this long before the old one ends. */
const EARLY_SECONDS = 2 * 60;

export interface AccountRow {
  id: string;
  user_id: string;
  platform: PlatformName;
  external_id: string;
  name: string;
  sealed: string;
  broken: number;
}

export const enabledPlatforms = (env: Env): PlatformName[] => PLATFORMS.filter((name) => CONNECTORS[name].enabled(env));

export const notOpen = () => new Problem(503, "not_yet", "Posting there is not open yet.");

export function connector(env: Env, name: string): Platform {
  if (!(PLATFORMS as readonly string[]).includes(name)) throw notFound();
  const platform = CONNECTORS[name as PlatformName];
  if (!platform.enabled(env)) throw notOpen();
  return platform;
}

const redirectOf = (env: Env, platform: string) => `${env.API_URL.replace(/\/$/, "")}/api/social/${platform}/callback`;

const bound = (id: string) => `account:${id}`;

const sealTokens = (env: Env, id: string, tokens: Tokens) => seal(env.POSTING_TOKEN_KEY!, bound(id), JSON.stringify(tokens));

async function openTokens(env: Env, account: Pick<AccountRow, "id" | "sealed">): Promise<Tokens> {
  const opened = env.POSTING_TOKEN_KEY ? await unseal(env.POSTING_TOKEN_KEY, bound(account.id), account.sealed) : null;
  if (!opened) throw new Reconnect("The saved login cannot be read.");
  return JSON.parse(opened) as Tokens;
}

/** Only while the login is still the one that failed: another request may just have renewed it. */
export const markBroken = (env: Env, account: Pick<AccountRow, "id" | "sealed">) =>
  env.DB.prepare("UPDATE social_accounts SET broken = 1, checked_at = ?2 WHERE id = ?1 AND sealed = ?3").bind(account.id, now(), account.sealed).run();

/** An access token that works for a while yet, renewed when it is about to end. `account.sealed` is kept up to date. */
export async function accessToken(env: Env, account: AccountRow): Promise<string> {
  const platform = CONNECTORS[account.platform];
  const tokens = await openTokens(env, account);
  if (!platform.refresh || !tokens.expires || tokens.expires > now() + EARLY_SECONDS) return tokens.access;
  try {
    const fresh = await platform.refresh(env, tokens);
    // Only over what was read: another request may have renewed it first.
    const sealed = await sealTokens(env, account.id, fresh);
    await env.DB.prepare("UPDATE social_accounts SET sealed = ?3, broken = 0 WHERE id = ?1 AND sealed = ?2").bind(account.id, account.sealed, sealed).run();
    account.sealed = sealed;
    return fresh.access;
  } catch (error) {
    // A refresh token that works once may just have been used by another request, which saved the next one.
    if (!(error instanceof Reconnect)) throw error;
    const again = await env.DB.prepare("SELECT id, sealed FROM social_accounts WHERE id = ?1").bind(account.id).first<AccountRow>();
    if (!again || again.sealed === account.sealed) throw error;
    account.sealed = again.sealed;
    return (await openTokens(env, again)).access;
  }
}

export async function ownAccount(env: Env, userId: string, id: string): Promise<AccountRow> {
  const account = await env.DB.prepare("SELECT * FROM social_accounts WHERE id = ?1 AND user_id = ?2").bind(id, userId).first<AccountRow>();
  if (!account) throw notFound();
  return account;
}

/** `GET /api/social`: where posting is open, and what this person connected. */
export async function listAccounts(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env } = context;
  const { results } = await env.DB.prepare("SELECT id, platform, name, broken FROM social_accounts WHERE user_id = ?1 ORDER BY platform, created_at, rowid")
    .bind(user.id)
    .all<{ id: string; platform: PlatformName; name: string; broken: number }>();
  return json({
    platforms: enabledPlatforms(env),
    accounts: results.map((row) => ({ id: row.id, platform: row.platform, name: row.name, reconnect: row.broken === 1 })),
  });
}

/** `POST /api/social/:platform/connect` → `{url}`: the platform's login, to go to in this tab. */
export async function connect(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, params } = context;
  const platform = connector(env, params.platform!);
  await limit(env.DB, `social:connect:${user.id}`, 20, 60 * 60);
  const state = randomHex(32);
  const verifier = randomHex(32);
  await env.DB.prepare("INSERT INTO social_states (hash, user_id, platform, verifier, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)")
    .bind(await sha256Hex(state), user.id, params.platform!, verifier, now() + STATE_SECONDS)
    .run();
  return json({ url: await platform.authorizeUrl(env, redirectOf(env, params.platform!), state, verifier) });
}

async function keep(env: Env, userId: string, platform: string, found: Found[]): Promise<number> {
  let kept = 0;
  for (const one of found) {
    const at = now();
    const had = await env.DB.prepare("SELECT id FROM social_accounts WHERE user_id = ?1 AND platform = ?2 AND external_id = ?3")
      .bind(userId, platform, one.externalId)
      .first<{ id: string }>();
    const id = had?.id ?? randomHex(16);
    const sealed = await sealTokens(env, id, one.tokens);
    // Counted inside the statement, so that logins at once cannot pass the limit together.
    const added = await env.DB.prepare(
      `INSERT INTO social_accounts (id, user_id, platform, external_id, name, sealed, created_at, checked_at)
       SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7 WHERE ?8 = 1 OR (SELECT COUNT(*) FROM social_accounts WHERE user_id = ?2) < ${MOST_ACCOUNTS}
       ON CONFLICT(user_id, platform, external_id) DO UPDATE SET name = excluded.name, sealed = excluded.sealed, broken = 0, checked_at = excluded.checked_at`,
    )
      .bind(id, userId, platform, one.externalId, one.name, sealed, at, had ? 1 : 0)
      .run();
    kept += added.meta.changes ? 1 : 0;
  }
  return kept;
}

/**
 * `GET /api/social/:platform/callback?code&state`: where the platform sends the browser back. It goes on to the website
 * with one word about how it went, and nothing else. The `state` must be one this signed-in person began, so that nobody
 * can put their account into another's, or get another's into theirs.
 */
export async function callback(context: Context): Promise<Response> {
  const { env, url, request, params, ctx } = context;
  const back = (result: string) =>
    new Response(null, { status: 302, headers: { location: `${env.APP_URL.replace(/\/$/, "")}/account?social=${result}`, "cache-control": "no-store", "referrer-policy": "no-referrer" } });
  const name = params.platform!;
  const platform = connector(env, name);
  const user = await currentUser(env, request);
  if (!user) return back("signin");
  const state = url.searchParams.get("state") ?? "";
  // Used once.
  const begun = await env.DB.prepare("DELETE FROM social_states WHERE hash = ?1 AND user_id = ?2 AND platform = ?3 AND expires_at > ?4 RETURNING verifier")
    .bind(await sha256Hex(state), user.id, name, now())
    .first<{ verifier: string }>();
  if (!begun) return back("failed");
  const code = url.searchParams.get("code");
  if (!code) return back("refused");
  try {
    const found = await platform.connect(env, redirectOf(env, name), code, begun.verifier);
    if (!(await keep(env, user.id, name, found))) return back("full");
  } catch (error) {
    console.warn("connect", name, scrub(error instanceof Error ? error.message : error, env));
    if (error instanceof Rejected) return back("permission");
    if (error instanceof Reconnect || error instanceof Later) return back("failed");
    throw error;
  }
  ctx.waitUntil(audit(env, "social_connect", user.id));
  return back("connected");
}

/** Tells the platform to forget a login. What fails here is the platform's to forget: our copy goes either way. */
export async function revoke(env: Env, accounts: AccountRow[]): Promise<void> {
  for (const account of accounts) {
    try {
      await CONNECTORS[account.platform].revoke?.(env, await openTokens(env, account));
    } catch (error) {
      console.warn("revoke", account.platform, scrub(error instanceof Error ? error.message : error, env));
    }
  }
}

/** `DELETE /api/social/accounts/:id`: the tokens and every post of this account go. What was posted stays on the platform. */
export async function disconnect(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, ctx, params } = context;
  const account = await ownAccount(env, user.id, params.id!);
  await env.DB.batch([
    env.DB.prepare("DELETE FROM social_posts WHERE account_id = ?1").bind(account.id),
    env.DB.prepare("DELETE FROM social_accounts WHERE id = ?1").bind(account.id),
  ]);
  ctx.waitUntil(revoke(env, [account]));
  ctx.waitUntil(audit(env, "social_disconnect", user.id));
  return json({ ok: true });
}

/** `GET /api/social/accounts/:id/options`: what the account allows now, for the posting screen. */
export async function accountOptions(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, params } = context;
  const account = await ownAccount(env, user.id, params.id!);
  connector(env, account.platform);
  if (account.platform !== "tiktok") {
    const youtubes = account.platform === "youtube";
    // `cover`: whether the clip's cover picture can be set there.
    return json({ privacy: youtubes ? ["public", "unlisted", "private"] : ["public"], cover: youtubes || env.FACEBOOK_COVER_ENABLED === "true" });
  }
  await limit(env.DB, `social:options:${user.id}`, 60, 60 * 60);
  const may = await reach(env, account, async () => creator(await accessToken(env, account)));
  return json({ nickname: may.nickname, privacy: may.privacy, commentOff: may.commentOff, duetOff: may.duetOff, stitchOff: may.stitchOff, maxSeconds: may.maxSeconds });
}

/** A call to a platform made while the person waits: what goes wrong is said in our words. */
export async function reach<T>(env: Env, account: AccountRow, work: () => Promise<T>): Promise<T> {
  try {
    return await work();
  } catch (error) {
    if (error instanceof Reconnect) {
      await markBroken(env, account);
      throw new Problem(409, "reconnect", `${CONNECTORS[account.platform].label} no longer takes this login.`, "Connect the account again on your Account page.");
    }
    if (error instanceof Rejected) throw new Problem(409, "refused", error.message);
    if (error instanceof Later) throw new Problem(502, "busy", error.message, "Try again in a little while.");
    throw error;
  }
}
