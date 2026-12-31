// What the security and load tests need from a local server (docs/security/phase1-requirements.md, section 13).
// Everything here requires TEST_HOOKS=1 *and* a request to localhost: `handle` removes the variable from any other request.
import { balances } from "./credits";
import { now, type Env } from "./env";
import { badInput, json, notFound, readJson, text, type Context } from "./http";
import { randomHex } from "./crypto";

export const DUMMY_TURNSTILE = "XXXX.DUMMY.TOKEN.XXXX";

/** A request to this machine. */
export const isLocal = (url: URL): boolean => ["127.0.0.1", "localhost", "[::1]"].includes(url.hostname);

export function hooksAllowed(env: Env, url: URL): boolean {
  return env.TEST_HOOKS === "1" && isLocal(url);
}

/** An address of 198.18.0.0/15 (reserved for benchmarks): no per-address sign-up and sign-in limits with the hooks on. */
export const isLoadTestIp = (env: Env, ip: string) => env.TEST_HOOKS === "1" && /^198\.(18|19)\./.test(ip);

export async function outbox({ env, url }: Context): Promise<Response> {
  if (env.TEST_HOOKS !== "1") throw notFound();
  const { results } = await env.DB.prepare("SELECT kind, token FROM test_outbox WHERE email = ?1 ORDER BY id")
    .bind((url.searchParams.get("to") ?? "").toLowerCase())
    .all();
  return json({ messages: results });
}

export async function setCredits({ env, request }: Context): Promise<Response> {
  if (env.TEST_HOOKS !== "1") throw notFound();
  const form = await readJson(request);
  const user = await env.DB.prepare("SELECT id FROM users WHERE email = ?1").bind(text(form.email).toLowerCase()).first<{ id: string }>();
  const wanted = Number(form.balance);
  if (!user || !Number.isInteger(wanted) || wanted < 0) throw badInput("Send a known email and a whole balance.");
  const { free, held } = await balances(env, user.id);
  const delta = wanted - (free + held);
  if (delta !== 0) {
    await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, ?2, 'grant', ?3, ?4)")
      .bind(user.id, delta, `test:${randomHex(16)}`, now())
      .run();
  }
  return json({ ok: true });
}
