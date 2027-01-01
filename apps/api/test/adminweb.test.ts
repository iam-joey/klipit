// The website's admin page: who gets it (an address in ADMIN_EMAILS, signed in, and nobody else), that another site
// cannot press its buttons, what it shows and what it does.
import { createExecutionContext } from "cloudflare:test";
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { WEB_GRANTS_A_DAY } from "../src/adminActions";
import { adminListSince } from "../src/adminWeb";
import type { Env } from "../src/env";
import worker from "../src/index";
import { account, call, cookieOf, fakeOutside, outside, PASSWORD, read, type Account, type Options } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.prepare("DELETE FROM rate_events").run();
});

/**
 * As if signed in just now, after ADMIN_EMAILS was last changed: these tests change it from one request to the next, and
 * a session begun before a change is not the admin page's (further down: that it is so).
 */
const signedInNow = (who: Account) => env.DB.prepare("UPDATE sessions SET created_at = unixepoch() + 600 WHERE user_id = ?1").bind(who.id).run();

let boss: Account;
let other: Account;
beforeAll(async () => {
  [boss, other] = [await account(), await account()];
  await signedInNow(boss);
});

/** The settings of a server whose admin is `boss` (written as a person would write it). */
const settings = (more: Partial<Env> = {}): Partial<Env> => ({ ADMIN_EMAILS: ` someone@else.com, ${boss.email.toUpperCase()} `, ...more });
const as = (who: Account | null, more: Options = {}): Options => ({ ...(who && { cookie: who.cookie }), env: settings(), ...more });
const count = async (sql: string, ...values: unknown[]) => (await env.DB.prepare(sql).bind(...values).first<{ n: number }>())!.n;
const balance = (id: string) => count("SELECT COALESCE(SUM(delta), 0) AS n FROM credit_ledger WHERE user_id = ?1", id);

const ROUTES: [method: string, path: string, body?: () => object][] = [
  ["GET", "/api/admin/overview"],
  ["POST", "/api/admin/lookup", () => ({ user: other.email })],
  ["POST", "/api/admin/grant", () => ({ user: other.id, credits: 500, reason: "no", ref: "nobody-1" })],
  ["POST", "/api/admin/unpaid", () => ({ user: other.id, reason: "no", ref: "nobody-2" })],
];

describe("who the admin page is for", () => {
  it("is nothing at all to anyone else: signed out, another account, no list, or the admin's password alone", async () => {
    const before = await balance(other.id);
    for (const [method, path, body] of ROUTES) {
      const tries = {
        "signed out": await call(method, path, body?.(), as(null)),
        "another account": await call(method, path, body?.(), as(other)),
        "nobody listed": await call(method, path, body?.(), { cookie: boss.cookie, env: { ADMIN_EMAILS: "" } }),
        "no setting": await call(method, path, body?.(), { cookie: boss.cookie }),
        "the admin secret": await call(method, path, body?.(), { headers: { authorization: "Bearer test-admin-secret-0123456789abcdef" }, env: settings({ ADMIN_SECRET: "test-admin-secret-0123456789abcdef" }) }),
        "a made-up cookie": await call(method, path, body?.(), { cookie: "__Host-clipkit_session=abc", env: settings() }),
      };
      for (const [who, response] of Object.entries(tries)) {
        expect(response.status, `${who}: ${path}`).toBe(404);
        expect(await read(response)).toMatchObject({ code: "not_found", message: "There is nothing here." });
      }
    }
    expect(await balance(other.id)).toBe(before);
    expect(await count("SELECT COUNT(*) AS n FROM audit WHERE action LIKE 'admin_%'")).toBe(0);
  });

  it("ends with the session and with the account being shut", async () => {
    const gone = await account();
    const theirs = { cookie: gone.cookie, env: { ADMIN_EMAILS: gone.email } };
    await signedInNow(gone);
    expect((await call("GET", "/api/admin/overview", undefined, theirs)).status).toBe(200);
    await env.DB.prepare("UPDATE users SET disabled = 1 WHERE id = ?1").bind(gone.id).run();
    expect((await call("GET", "/api/admin/overview", undefined, theirs)).status).toBe(404);
  });

  it("is also behind the front's secret where there is one", async () => {
    const FRONT_SECRET = "front-secret-0123456789abcdef012345";
    const ask = (headers: Record<string, string>) => call("GET", "/api/admin/overview", undefined, { cookie: boss.cookie, headers, env: settings({ FRONT_SECRET }) });
    expect((await ask({})).status).toBe(404);
    expect((await ask({ "x-clipkit-front": "wrong" })).status).toBe(404);
    expect((await ask({ "x-clipkit-front": FRONT_SECRET })).status).toBe(200);
    expect((await call("GET", "/api/admin/overview", undefined, { cookie: other.cookie, headers: { "x-clipkit-front": FRONT_SECRET }, env: settings({ FRONT_SECRET }) })).status).toBe(404);
  });

  it("cannot be worked by another site that has the admin's browser", async () => {
    const before = await balance(other.id);
    const body = JSON.stringify({ user: other.id, credits: 500, reason: "forged", ref: "forged-1" });
    for (const path of ["/api/admin/grant", "/api/admin/unpaid", "/api/admin/lookup"]) {
      expect((await call("POST", path, body, as(boss, { headers: { origin: "https://evil.test" } }))).status, path).toBe(403);
      expect((await call("POST", path, body, as(boss, { headers: { origin: "" } }))).status, path).toBe(403);
      // What a plain form on another page could send, if its origin were not looked at.
      const form = new Request(`https://api.test${path}`, { method: "POST", headers: { origin: "https://app.test", cookie: boss.cookie, "content-type": "text/plain" }, body });
      expect((await worker.fetch(form, { ...env, ...settings() }, createExecutionContext())).status, path).toBe(415);
      // A link or a picture on another page can only GET, which does nothing.
      expect((await call("GET", path, undefined, as(boss))).status, path).toBe(404);
    }
    expect(await balance(other.id)).toBe(before);
    expect(await count("SELECT COUNT(*) AS n FROM audit WHERE action LIKE 'admin_%'")).toBe(0);
  });
});

describe("what it shows", () => {
  it("counts the last day and the last week, with masked addresses, and no secret or link", async () => {
    const at = Math.floor(Date.now() / 1000);
    const usage = (kind: string, provider: string, costUsd: number) => JSON.stringify([{ kind, provider, units: 1, costUsd }]);
    const job = (id: string, status: string, ago: number, code: string | null) =>
      env.DB.prepare(
        `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, finished_at, estimate_credits, estimate_seconds, kind, error_json)
         VALUES (?1, ?2, '{"type":"upload","key":"u/x/uploads/secret.mp4","title":"holiday.mp4"}', '{}', ?3, 0, ?4, ?4, ?4, 10, 10, 'clips', ?5)`,
      ).bind(id, other.id, status, at - ago, code && JSON.stringify({ code }));
    const event = (job: string, seq: number, ago: number, json: string, micro: number) =>
      env.DB.prepare("INSERT INTO job_events (job_id, seq, type, step, usage_json, cost_microusd, created_at) VALUES (?1, ?2, 'step_done', 'pick', ?3, ?4, ?5)").bind(job, seq, json, micro, at - ago);
    await env.DB.batch([
      job("today-1", "done", 100, null),
      job("today-2", "failed", 200, "no_speech"),
      job("week-1", "failed", 3 * 86400, "key_refused"),
      job("week-2", "failed", 3 * 86400, "made up by the engine"),
      event("today-1", 1, 100, usage("ai", "openrouter", 0.25), 250_000),
      event("week-1", 1, 3 * 86400, usage("speech", "deepgram", 0.5), 500_000),
      env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at) VALUES (?1, 900, 'signup', NULL, 'sum-signup', ?2)").bind(other.id, at - 50),
      env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at) VALUES (?1, -200, 'charge', 'today-1', 'sum-charge', ?2)").bind(other.id, at - 50),
      env.DB.prepare("INSERT INTO payments (id, session_id, user_id, credits, total_cents, currency, created_at) VALUES ('sum-pay', 's', ?1, 500, 600, 'USD', ?2)").bind(other.id, at - 3 * 86400),
    ]);

    const response = await call("GET", "/api/admin/overview", undefined, as(boss));
    expect(response.status).toBe(200);
    expect(response.headers.get("cache-control")).toBe("no-store");
    const text = await response.text();
    const seen = JSON.parse(text);
    expect(seen.today).toMatchObject({
      jobs: [{ kind: "clips", made: 2, done: 1, failed: 1 }],
      failures: [{ code: "no_speech", reason: "No speech was found in this video.", whose: "The video", n: 1 }],
      spend: [{ service: "openrouter", what: "ai", usd: 0.25 }],
      credits: { sold: 0, used: 200, received: [] },
      money: { usedUsd: 2, costUsd: 0.25 },
    });
    expect(seen.today.credits.welcome).toBeGreaterThanOrEqual(900);
    expect(seen.week.jobs).toEqual([{ kind: "clips", made: 4, done: 1, failed: 3 }]);
    expect(seen.week.failures.map((found: any) => [found.code, found.whose])).toEqual(expect.arrayContaining([["no_speech", "The video"], ["key_refused", "Our side"], ["job_failed", "Either"]]));
    expect(seen.week.spend).toEqual([{ service: "deepgram", what: "speech", usd: 0.5 }, { service: "openrouter", what: "ai", usd: 0.25 }]);
    expect(seen.week.credits).toMatchObject({ sold: 500, received: [{ currency: "USD", cents: 600, refundedCents: 0 }] });
    // Both accounts signed up today.
    expect(seen.today.signups).toBeGreaterThanOrEqual(2);
    expect(seen.today.active).toBe(1);
    expect(seen.caps).toMatchObject({ capUsd: 100, mailCap: 500, welcomeCap: 5000 });
    expect(seen.caps.spentUsd).toBeCloseTo(0.25);
    expect(seen.failures[0]).toMatchObject({ userId: other.id, email: `p***@example.com`, kind: "clips", reason: "No speech was found in this video." });
    expect(seen.signups.length).toBeGreaterThan(0);
    for (const email of [boss.email, other.email]) expect(text).not.toContain(email);
    expect(text).not.toMatch(/made up by the engine|secret\.mp4|uploads|password|test-(secret|modal|events|signup|key)|test-resend|test-turnstile/);
  });

  it("shows one person in full when asked, and writes down that it was", async () => {
    await env.DB.prepare(
      `INSERT OR IGNORE INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, estimate_credits, estimate_seconds, kind, error_json)
       VALUES ('look-1', ?1, '{"type":"upload","key":"u/x/uploads/secret.mp4","title":"holiday.mp4"}', '{}', 'failed', 0, unixepoch() + 10, 0, 10, 10, 'edit_full', '{"code":"cut_short"}')`,
    ).bind(other.id).run();
    const response = await call("POST", "/api/admin/lookup", { user: ` ${other.email.toUpperCase()} ` }, as(boss));
    expect(response.status).toBe(200);
    const text = await response.text();
    const seen = JSON.parse(text);
    expect(seen.user).toMatchObject({ id: other.id, email: other.email, confirmed: true, disabled: false });
    expect(seen.credits.balance).toBe(await balance(other.id));
    expect(seen.jobs[0]).toMatchObject({ id: "look-1", kind: "edit_full", status: "failed", title: "holiday.mp4", problem: "That video has little or no picture for us to work with." });
    expect(text).not.toMatch(/secret\.mp4|password_hash|scrypt|id_hash|token/);
    expect(await count("SELECT COUNT(*) AS n FROM audit WHERE action = 'admin_lookup' AND user_id = ?1", other.id)).toBe(1);
    // By the id a list gives, too.
    expect(await read(await call("POST", "/api/admin/lookup", { user: other.id }, as(boss)))).toMatchObject({ user: { email: other.email } });
    const none = await call("POST", "/api/admin/lookup", { user: "nobody@example.com" }, as(boss));
    expect(none.status).toBe(404);
    expect(await read(none)).toMatchObject({ message: "There is no such account." });
  });
});

describe("what it does", () => {
  it("grants credits once, with a reason, and keeps who did it", async () => {
    const who = await account();
    const before = await balance(who.id);
    const give = (more: object = {}) => call("POST", "/api/admin/grant", { user: who.id, credits: 500, reason: "sorry for the trouble", ref: "web-1", ...more }, as(boss));
    expect((await give({ reason: " " })).status).toBe(400);
    expect((await give({ credits: 0 })).status).toBe(400);
    expect((await give({ credits: 2.5 })).status).toBe(400);
    expect((await give({ ref: "" })).status).toBe(400);
    expect(await balance(who.id)).toBe(before);
    expect(await read(await give())).toMatchObject({ already: false, balance: before + 500 });
    expect(await read(await give())).toMatchObject({ already: true, balance: before + 500 });
    expect((await give({ credits: 900 })).status).toBe(409);
    expect(await count("SELECT COUNT(*) AS n FROM audit WHERE action = 'admin_grant' AND user_id = ?1", who.id)).toBe(1);
    const row = await env.DB.prepare("SELECT detail_json FROM credit_ledger WHERE key = 'admin:grant:web-1'").first<{ detail_json: string }>();
    expect(JSON.parse(row!.detail_json)).toEqual({ by: "admin", account: boss.id, reason: "sorry for the trouble" });
    // The person's own copy of their data has the reason, and nothing of who gave it.
    expect(JSON.stringify(await read(await call("POST", "/api/me/export", undefined, { cookie: who.cookie })))).not.toContain(boss.id);
  });

  it("resets the limit on cancelled jobs once, with a reason", async () => {
    const who = await account();
    const reset = (more: object = {}) => call("POST", "/api/admin/unpaid", { user: who.id, reason: "a fault of ours", ref: "web-2", ...more }, as(boss));
    expect((await reset({ reason: "" })).status).toBe(400);
    expect(await read(await reset())).toMatchObject({ already: false });
    expect(await read(await reset())).toMatchObject({ already: true });
    expect(await count("SELECT COUNT(*) AS n FROM credit_ledger WHERE user_id = ?1 AND json_extract(detail_json, '$.unpaidReset')", who.id)).toBe(1);
    expect(await count("SELECT COUNT(*) AS n FROM audit WHERE action = 'admin_unpaid' AND user_id = ?1", who.id)).toBe(1);
  });
});

// Security review (M1): the page that creates credits must ask for more than a session that can be a month old, as
// deleting an account already does (accounts.ts). It fails until fixed.
describe("changing money asks for a recent sign-in", () => {
  it("is refused on a session that is days old", async () => {
    const admin = await account();
    const who = await account();
    await env.DB.prepare("UPDATE sessions SET created_at = unixepoch() - 3 * 86400 WHERE user_id = ?1").bind(admin.id).run();
    const theirs: Options = { cookie: admin.cookie, env: { ADMIN_EMAILS: admin.email } };
    const before = await balance(who.id);
    const grant = await call("POST", "/api/admin/grant", { user: who.id, credits: 500, reason: "r", ref: "stale-1" }, theirs);
    const reset = await call("POST", "/api/admin/unpaid", { user: who.id, reason: "r", ref: "stale-2" }, theirs);
    expect([grant.status, reset.status]).not.toContain(200);
    expect(await balance(who.id)).toBe(before);
  });
});

describe("a session is not enough by itself", () => {
  /** An admin whose list was noted an hour ago. */
  async function settled() {
    const admin = await account();
    const theirs: Options = { cookie: admin.cookie, env: { ADMIN_EMAILS: admin.email } };
    await adminListSince({ ...env, ADMIN_EMAILS: admin.email });
    await env.DB.prepare("UPDATE admin_list SET since = unixepoch() - 3600").run();
    const aged = (seconds: number) => env.DB.prepare("UPDATE sessions SET created_at = unixepoch() - ?2 WHERE user_id = ?1").bind(admin.id, seconds).run();
    return { admin, theirs, aged };
  }

  it("asks for the password again after 15 minutes before anyone is looked up or anything changed", async () => {
    const { theirs, aged } = await settled();
    const who = await account();
    const tries = () =>
      Promise.all([
        call("POST", "/api/admin/lookup", { user: who.id }, theirs),
        call("POST", "/api/admin/grant", { user: who.id, credits: 5, reason: "r", ref: "age-1" }, theirs),
        call("POST", "/api/admin/unpaid", { user: who.id, reason: "r", ref: "age-2" }, theirs),
      ]);
    const before = await balance(who.id);
    await aged(16 * 60);
    for (const response of await tries()) {
      expect(response.status).toBe(403);
      expect(await read(response)).toMatchObject({ code: "password_needed" });
    }
    expect(await balance(who.id)).toBe(before);
    // The numbers, with their masked addresses, are still shown.
    expect((await call("GET", "/api/admin/overview", undefined, theirs)).status).toBe(200);
    await aged(14 * 60);
    expect((await tries()).map((response) => response.status)).toEqual([200, 200, 200]);
    expect(await balance(who.id)).toBe(before + 5);
  });

  it("takes no session begun before ADMIN_EMAILS last changed, until they sign in again", async () => {
    const { admin, theirs, aged } = await settled();
    await aged(60);
    const overview = (cookie: string, list: string) => call("GET", "/api/admin/overview", undefined, { cookie, env: { ADMIN_EMAILS: list } });
    expect((await overview(admin.cookie, admin.email)).status).toBe(200);
    // Written differently is not a change.
    expect((await overview(admin.cookie, ` ${admin.email.toUpperCase()},, ${admin.email}`)).status).toBe(200);
    const wider = `${admin.email},new@example.com`;
    expect((await overview(admin.cookie, wider)).status).toBe(403);
    const again = cookieOf(await call("POST", "/api/auth/signin", { email: admin.email, password: PASSWORD }, { ip: admin.ip }));
    expect((await overview(again, wider)).status).toBe(200);

    // Taken out and put back, with nothing asked in between: the minute's cron has noted it.
    await env.DB.prepare("UPDATE sessions SET created_at = unixepoch() - 60 WHERE user_id = ?1").bind(admin.id).run();
    await env.DB.prepare("UPDATE admin_list SET since = unixepoch() - 3600").run();
    expect((await overview(again, wider)).status).toBe(200);
    await adminListSince({ ...env, ADMIN_EMAILS: "" });
    expect((await overview(again, wider)).status).toBe(403);
    expect((await call("POST", "/api/admin/grant", { user: other.id, credits: 5, reason: "r", ref: "age-3" }, theirs)).status).not.toBe(200);
  });
});

describe("limits and the record", () => {
  beforeAll(() => signedInNow(boss));

  it("does one thing once when it is sent several times at the same moment", async () => {
    const who = await account();
    const before = await balance(who.id);
    const four = (path: string, body: object) => Promise.all([0, 1, 2, 3].map(() => call("POST", path, body, as(boss))));
    for (const response of await four("/api/admin/grant", { user: who.id, credits: 50, reason: "r", ref: "twice-1" })) expect(response.status).toBe(200);
    for (const response of await four("/api/admin/unpaid", { user: who.id, reason: "r", ref: "twice-2" })) expect(response.status).toBe(200);
    expect(await balance(who.id)).toBe(before + 50);
    expect(await count("SELECT COUNT(*) AS n FROM audit WHERE action LIKE 'admin_%' AND user_id = ?1", who.id)).toBe(2);
  });

  it("emails the founder about added credits, and stops at the day's total", async () => {
    await signedInNow(boss);
    const who = await account();
    const owner = { ALERT_EMAIL: "founder@example.com" };
    const give = (credits: number, ref: string) => call("POST", "/api/admin/grant", { user: who.id, credits, reason: "a note with priya@example.com", ref }, { cookie: boss.cookie, env: settings(owner) });
    const mails = () => outside.mails.filter((mail) => mail.to === owner.ALERT_EMAIL);
    const given = await count("SELECT COALESCE(SUM(delta), 0) AS n FROM credit_ledger WHERE key LIKE 'admin:grant:%' AND delta > 0 AND json_extract(detail_json, '$.account') IS NOT NULL");
    expect((await give(WEB_GRANTS_A_DAY - given, "day-1")).status).toBe(200);
    expect((await give(WEB_GRANTS_A_DAY - given, "day-1")).status).toBe(200);
    expect(mails()).toHaveLength(1);
    expect(mails()[0]!.text).toContain(who.id);
    expect(mails()[0]!.text).not.toMatch(/example\.com/);
    const over = await give(1, "day-2");
    expect(over.status).toBe(409);
    expect(await read(over)).toMatchObject({ message: expect.stringContaining("24 hours") });
    // Taking back is not held, and does not make room.
    expect((await give(-10, "day-3")).status).toBe(200);
    expect((await give(1, "day-4")).status).toBe(409);
    // The tool on the founder's computer has no such limit.
    const tool = await call("POST", "/internal/admin/grant", { user: who.id, credits: 100, reason: "r", ref: "tool-1" }, { headers: { authorization: "Bearer test-admin-secret-0123456789abcdef" }, env: { ADMIN_SECRET: "test-admin-secret-0123456789abcdef" } });
    expect(tool.status).toBe(200);
  });

  it("writes down which admin looked, and the record of admins cannot be rewritten or removed", async () => {
    await signedInNow(boss);
    const who = await account();
    await call("POST", "/api/admin/lookup", { user: who.id }, as(boss));
    const row = await env.DB.prepare("SELECT id, by_account FROM audit WHERE action = 'admin_lookup' AND user_id = ?1").bind(who.id).first<{ id: number; by_account: string }>();
    expect(row!.by_account).toBe(boss.id);
    await expect(env.DB.prepare("UPDATE audit SET by_account = NULL WHERE id = ?1").bind(row!.id).run()).rejects.toThrow("append_only");
    await expect(env.DB.prepare("DELETE FROM audit WHERE id = ?1").bind(row!.id).run()).rejects.toThrow("append_only");
    await expect(env.DB.prepare("INSERT OR REPLACE INTO audit (id, at, action) VALUES (?1, 0, 'x')").bind(row!.id).run()).rejects.toThrow("append_only");
    // Failed sign-ins are still cleared out after their time.
    await env.DB.prepare("INSERT INTO audit (at, action) VALUES (1, 'signin_failed')").run();
    expect((await env.DB.prepare("DELETE FROM audit WHERE action = 'signin_failed' AND at = 1").run()).meta.changes).toBeGreaterThan(0);
  });
});
