// The daily limits, per account and in all, changing a key, and the cleanup (docs/security/system-review-2027-01-01.md).
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { hmacHex } from "../src/crypto";
import { mailbox, isDisposable } from "../src/disposable";
import type { Env } from "../src/env";
import { maintain } from "../src/maintenance";
import { waitingTooLong } from "../src/watch";
import { account, call, fakeOutside, grant, invite, mailToken, outside, PASSWORD, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["clips", "job_events", "jobs", "probes", "rate_events", "alerts"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

const FOUNDER = "founder@example.com";
const link = (id = "dQw4w9WgXcQ") => ({ source: { type: "youtube", url: `https://youtu.be/${id}` }, options: {} });
const create = (who: Account, over: Partial<Env> = {}) => call("POST", "/api/jobs", link(), { cookie: who.cookie, env: over });
const made = async (who: Account, over: Partial<Env> = {}) => (await read(await create(who, over))).jobId as string;
const job = async (id: string) => (await env.DB.prepare("SELECT status, start_attempts FROM jobs WHERE id = ?1").bind(id).first<{ status: string }>())!;
const run = (over: Partial<Env>) => maintain({ ...env, ...over });

async function fail(jobId: string, costUsd: number, over: Partial<Env> = {}): Promise<void> {
  const body = JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), seq: 1, type: "failed", error: { code: "no_picks" }, usage: [{ costUsd }] });
  const headers = { "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, body) };
  await call("POST", `/internal/jobs/${jobId}/events`, body, { headers, env: over });
}

async function signup(email: string, over: Partial<Env> = {}): Promise<number> {
  const code = `code-${crypto.randomUUID()}`;
  const ip = `198.51.100.${Math.floor(Math.random() * 250)}`;
  await invite(code);
  await call("POST", "/api/auth/signup", { email, password: PASSWORD, invite: code, turnstile: "token" }, { ip, env: over });
  if (outside.mails.some((mail) => mail.to === email)) await call("POST", "/api/auth/verify", { token: mailToken(email, "verify"), password: PASSWORD }, { ip, env: over });
  const row = await env.DB.prepare(
    "SELECT COALESCE(SUM(l.delta), 0) AS n FROM users u JOIN credit_ledger l ON l.user_id = u.id WHERE u.email = ?1 AND l.kind = 'signup'",
  )
    .bind(email)
    .first<{ n: number }>();
  return row!.n;
}

describe("the daily cost caps", () => {
  it("count what a running job may still cost", async () => {
    const [first, second] = [await account(), await account()];
    const over = { DAILY_COST_CAP_USD: "0.2" };
    await made(first, over);
    expect((await create(second, over)).status).toBe(503);
  });

  it("hold back one account's waiting job at its own cap, and nobody else's", async () => {
    const [who, other] = [await account(), await account()];
    outside.probeAnswer = { durationSeconds: 120 };
    const over = { MAX_RUNNING_PER_USER: "1" };
    const [first, second] = [await made(who, over), await made(who, over)];
    await fail(first, 1.5, over);
    expect((await job(second)).status).toBe("queued");
    expect((await create(who)).status).toBe(429);
    expect((await job(await made(other))).status).toBe("running");
    // More credits from the founder lift the cap.
    await grant(who.id, 100);
    await run(over);
    expect((await job(second)).status).toBe("running");
  });

  it("stop counting a cancelled job once the engine has been heard, and go back to small when a grant is taken back", async () => {
    const who = await account();
    // Two minutes of video: about 0.037 USD still to come, over this cap.
    outside.probeAnswer = { durationSeconds: 120 };
    const over = { NEW_USER_DAILY_COST_CAP_USD: "0.02" };
    const id = await made(who, over);
    await call("DELETE", `/api/jobs/${id}`, undefined, { cookie: who.cookie, env: over });
    expect((await create(who, over)).status).toBe(429);
    await grant(who.id, 100);
    expect((await create(who, over)).status).toBe(200);
    await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, -100, 'grant', ?1 || ':back', 0)").bind(who.id).run();
    await env.DB.prepare("DELETE FROM jobs WHERE id <> ?1").bind(id).run();
    expect((await create(who, over)).status).toBe(429);
    await fail(id, 0.01, over);
    expect((await create(who, over)).status).toBe(200);
  });

  it("is no reason for the watchdog to say that videos wait too long", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 120 };
    const over = { MAX_RUNNING_PER_USER: "1" };
    const [first, second] = [await made(who, over), await made(who, over)];
    await fail(first, 1.5, over);
    await env.DB.prepare("UPDATE jobs SET created_at = created_at - 3600 WHERE id = ?1").bind(second).run();
    expect((await waitingTooLong(env)).waiting).toBe(0);
    await grant(who.id, 100);
    expect((await waitingTooLong(env)).waiting).toBe(1);
  });

  it("see the probes, which are counted and shown", async () => {
    const who = await account();
    await call("POST", "/api/jobs/estimate", link(), { cookie: who.cookie });
    const admin = { ADMIN_SECRET: "test-admin-secret-0123456789abcdef" };
    const metrics = await read(await call("GET", "/api/admin/metrics", undefined, { headers: { authorization: `Bearer ${admin.ADMIN_SECRET}` }, env: admin }));
    expect(metrics.probesToday).toBe(1);
    const capped = await call("POST", "/api/jobs/estimate", link("aaaaaaaaaaa"), { cookie: who.cookie, env: { DAILY_COST_CAP_USD: "0.002" } });
    expect(capped.status).toBe(503);
    expect(outside.probed).toHaveLength(1);
  });
});

describe("changing the start token", () => {
  const NEW = "new-modal-token-0123456789abcdefghij";

  it("tries the one before when the engine does not know the new one", async () => {
    const who = await account();
    outside.modalStatus = 401;
    const id = await made(who, { MODAL_START_TOKEN: NEW, MODAL_START_TOKEN_PREVIOUS: env.MODAL_START_TOKEN });
    expect(outside.started.map((start) => start.authorization)).toEqual([`Bearer ${NEW}`, `Bearer ${env.MODAL_START_TOKEN}`]);
    expect((await job(id)).status).toBe("queued");
  });

  it("gives a job up only after the engine has not known it for half an hour", async () => {
    const who = await account();
    outside.modalStatus = 401;
    const id = await made(who);
    await env.DB.prepare("UPDATE jobs SET start_attempts = 29, retry_at = 0 WHERE id = ?1").bind(id).run();
    await run({});
    expect((await job(id)).status).toBe("failed");
  });
});

describe("welcome credits and emails", () => {
  it("are one to a mailbox, none for a throwaway domain, and limited in a day", async () => {
    expect(mailbox("a.b+news@example.com")).toBe("a.b@example.com");
    expect(mailbox("+odd@example.com")).toBe("+odd@example.com");
    expect(isDisposable("x@eu.mailinator.com")).toBe(true);
    expect(isDisposable("x@notmailinator.com")).toBe(false);
    const tag = crypto.randomUUID().slice(0, 8);
    expect(await signup(`p${tag}+1@example.com`)).toBe(100);
    expect(await signup(`p${tag}+2@example.com`)).toBe(0);
    expect(await signup(`q${tag}@example.com`, { SIGNUP_CREDITS_DAILY_CAP: "1" })).toBe(0);
  });

  it("stop at the day's total of emails, and the founder is told", async () => {
    const over = { MAIL_DAILY_CAP: "1", ALERT_EMAIL: FOUNDER };
    await signup(`one-${crypto.randomUUID()}@example.com`, over);
    const late = `two-${crypto.randomUUID()}@example.com`;
    await signup(late, over);
    expect(outside.mails.some((mail) => mail.to === late)).toBe(false);
    await run(over);
    expect(outside.mails.filter((mail) => mail.to === FOUNDER).map((mail) => mail.subject)).toContain("Clipkit: the daily limit of emails is nearly used");
  });

  it("sends an alert again when the first try failed", async () => {
    const who = await account();
    const id = await made(who);
    await fail(id, 0.9);
    const over = { DAILY_COST_CAP_USD: "1", ALERT_EMAIL: FOUNDER };
    await run({ ...over, RESEND_API_KEY: undefined });
    await run(over);
    await run(over);
    expect(outside.mails.filter((mail) => mail.to === FOUNDER)).toHaveLength(1);
  });
});

describe("cleanup", () => {
  it("goes on past a folder that cannot be purged", async () => {
    await env.DB.prepare("INSERT OR REPLACE INTO purges (prefix, until) VALUES ('u/broken/', 0)").run();
    await env.DB.prepare("INSERT INTO probes (video_id, duration_seconds, title, width, height, at) VALUES ('v', 1, 't', 1, 1, 0)").run();
    const files = {
      list: async () => {
        throw new Error("R2 is away");
      },
    } as unknown as R2Bucket;
    const log = vi.spyOn(console, "error").mockImplementation(() => {});
    await expect(run({ FILES: files })).rejects.toThrow("R2 is away");
    log.mockRestore();
    expect(await env.DB.prepare("SELECT 1 FROM probes").first()).toBeNull();
    await env.DB.prepare("DELETE FROM purges").run();
  });

  it("forgets accounts never confirmed and old failed sign-ins", async () => {
    const at = Math.floor(Date.now() / 1000);
    const user = (id: string, created: number) =>
      env.DB.prepare("INSERT INTO users (id, email, password_hash, created_at) VALUES (?1, ?1 || '@example.com', '!', ?2)").bind(id, created);
    await env.DB.batch([
      user("old-one", at - 31 * 86400),
      user("old-with-a-link", at - 31 * 86400),
      user("new-one", at - 86400),
      env.DB.prepare("INSERT INTO email_tokens (token_hash, user_id, kind, created_at, expires_at) VALUES ('h1', 'old-one', 'verify', 0, 1)"),
      env.DB.prepare("INSERT INTO email_tokens (token_hash, user_id, kind, created_at, expires_at) VALUES ('h2', 'old-with-a-link', 'verify', ?1, ?1 + 60)").bind(at),
      env.DB.prepare("INSERT INTO audit (at, action) VALUES (?1, 'signin_failed'), (?2, 'signin_failed'), (?1, 'signup')").bind(at - 366 * 86400, at),
    ]);
    await run({});
    const left = await env.DB.prepare("SELECT id FROM users WHERE id IN ('old-one', 'old-with-a-link', 'new-one') ORDER BY id").all<{ id: string }>();
    expect(left.results.map((row) => row.id)).toEqual(["new-one", "old-with-a-link"]);
    const old = await env.DB.prepare("SELECT action FROM audit WHERE at < ?1").bind(at - 365 * 86400).all<{ action: string }>();
    expect(old.results.map((row) => row.action)).toEqual(["signup"]);
  });

  it("lets the founder delete an account, saying its address twice", async () => {
    const who = await account();
    const secret = "test-admin-secret-0123456789abcdef";
    const remove = (body: object) =>
      call("POST", "/internal/admin/delete", body, { headers: { authorization: `Bearer ${secret}` }, env: { ADMIN_SECRET: secret } });
    expect((await remove({ user: who.id, confirm: "someone@else.example" })).status).toBe(400);
    expect((await remove({ user: who.id, confirm: who.email })).status).toBe(200);
    expect((await call("GET", "/api/me", undefined, { cookie: who.cookie })).status).toBe(401);
    expect(await env.DB.prepare("SELECT 1 FROM users WHERE id = ?1").bind(who.id).first()).toBeNull();
  });
});
