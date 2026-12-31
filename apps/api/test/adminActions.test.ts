import { env } from "cloudflare:workers";
import { beforeEach, describe, expect, it } from "vitest";
import type { Env } from "../src/env";
import { account, call, fakeOutside, grant, outside, PASSWORD, read, type Account } from "./helpers";

const SECRET = "test-admin-secret-0123456789abcdef";
const ON: Partial<Env> = { ADMIN_SECRET: SECRET };

let caller = 0;
/** Each from an address of its own, so that one test's refusals do not limit another's. */
const admin = (action: string, body: object = {}, options: { secret?: string | null; ip?: string; env?: Partial<Env> } = {}) =>
  call("POST", `/internal/admin/${action}`, body, {
    ip: options.ip ?? `198.51.100.${++caller % 250}`,
    headers: options.secret === null ? {} : { authorization: `Bearer ${options.secret ?? SECRET}` },
    env: options.env ?? ON,
  });

const audited = async (action: string) => (await env.DB.prepare("SELECT COUNT(*) AS n FROM audit WHERE action = ?1").bind(action).first<{ n: number }>())!.n;
const balance = async (who: Account) => (await read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }))).balance as number;

/** A job that was made through the API and then charged `charged` credits out of its hold. */
async function chargedJob(who: Account, charged: number): Promise<string> {
  const made = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ", durationSeconds: 1800 }, options: {} }, { cookie: who.cookie, ip: who.ip });
  const { jobId } = await read(made);
  const row = (delta: number, kind: string, key: string) =>
    env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at) VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())").bind(who.id, delta, kind, jobId, key);
  await env.DB.batch([row(charged, "release", `job:${jobId}:release:1`), row(-charged, "charge", `job:${jobId}:charge:1`)]);
  return jobId;
}

describe("the admin routes", () => {
  beforeEach(() => {
    outside.reset();
    fakeOutside();
  });

  it("are not there without a secret, or from an address not allowed", async () => {
    expect((await admin("invites", {}, { env: {} })).status).toBe(404);
    expect((await admin("invites", {}, { env: { ADMIN_SECRET: "short" }, secret: "short" })).status).toBe(404);
    const limited = { ADMIN_SECRET: SECRET, ADMIN_ALLOWED_IPS: "192.0.2.7, 2001:DB8:1:2:0:0:0:1" };
    expect((await admin("invites", {}, { env: limited, ip: "192.0.2.8" })).status).toBe(404);
    expect((await admin("invites", {}, { env: limited, ip: "192.0.2.7" })).status).toBe(200);
    expect((await admin("invites", {}, { env: limited, ip: "2001:db8:1:2::1" })).status).toBe(200);
    expect((await admin("invites", {}, { env: limited, ip: "2001:db8:1:2::99" })).status).toBe(404);
    expect((await admin("nothing")).status).toBe(404);
    expect((await admin("constructor")).status).toBe(404);
  });

  // The door is the one of the metrics (admin.test.ts): everything refused is a 404.
  it("record a wrong secret, and stop listening after ten", async () => {
    const ip = "192.0.2.50";
    const before = await audited("admin_denied");
    for (let i = 0; i < 12; i++) expect((await admin("invites", {}, { ip, secret: null })).status).toBe(404);
    expect((await admin("invites", {}, { ip })).status).toBe(200);
    for (let i = 0; i < 10; i++) expect((await admin("invites", {}, { ip, secret: "wrong" })).status).toBe(404);
    expect((await admin("invites", {}, { ip })).status).toBe(404);
    expect(await audited("admin_denied")).toBe(before + 10);
    // A session cookie gives no right here.
    const who = await account();
    expect((await call("POST", "/internal/admin/invites", {}, { cookie: who.cookie, ip: "192.0.2.51", env: ON })).status).toBe(404);
  });

  it("record the right secret sent from an address that is not allowed", async () => {
    const before = await audited("admin_denied");
    expect((await admin("invites", {}, { env: { ADMIN_SECRET: SECRET, ADMIN_ALLOWED_IPS: "192.0.2.7" }, ip: "192.0.2.52" })).status).toBe(404);
    expect(await audited("admin_denied")).toBe(before + 1);
  });

  it("make invite codes that work", async () => {
    const made = await read(await admin("invite", { maxUses: 2, days: 3, note: "friends" }));
    expect(made.code).toMatch(/^clip-[0-9a-f]{16}$/);
    const signup = await call("POST", "/api/auth/signup", { email: "invited@example.com", password: PASSWORD, invite: made.code, turnstile: "t" }, { ip: "192.0.2.60" });
    expect(signup.status).toBe(200);
    const listed = await read(await admin("invites"));
    expect(listed.invites).toContainEqual(expect.objectContaining({ code: made.code, uses: 1, max_uses: 2, note: "friends" }));
    expect((await admin("invite", { code: made.code })).status).toBe(409);
    expect((await admin("invite", { code: "a b" })).status).toBe(400);
    expect((await admin("invite", { maxUses: 0 })).status).toBe(400);
    expect(await audited("admin_invite")).toBe(1);
  });

  it("grant and correct credits once per reference, never below nothing", async () => {
    const who = await account();
    const start = await balance(who);
    const ask = { user: who.email, credits: 500, reason: "launch gift", ref: "g-1" };
    expect(await read(await admin("grant", ask))).toMatchObject({ already: false, balance: start + 500 });
    expect(await read(await admin("grant", ask))).toMatchObject({ already: true, balance: start + 500 });
    expect((await admin("grant", { ...ask, credits: 501 })).status).toBe(409);
    expect((await admin("grant", { user: who.id, credits: -(start + 501), reason: "too much", ref: "g-2" })).status).toBe(409);
    expect(await read(await admin("grant", { user: who.id, credits: -500, reason: "undo", ref: "g-3" }))).toMatchObject({ balance: start });
    for (const bad of [{ credits: 0 }, { credits: 1.5 }, { credits: 100_001 }, { reason: "" }, { ref: "no spaces" }]) {
      expect((await admin("grant", { ...ask, ref: "g-4", ...bad })).status).toBe(400);
    }
    expect((await admin("grant", { ...ask, user: "nobody@example.com" })).status).toBe(404);
    expect(await audited("admin_grant")).toBeGreaterThanOrEqual(2);
  });

  it("refund at most what a job was charged, however it is asked", async () => {
    const who = await account();
    await grant(who.id, 1000);
    const jobId = await chargedJob(who, 30);
    const start = await balance(who);
    expect((await admin("refund", { jobId, credits: 31, reason: "bad clips", ref: "r-0" })).status).toBe(409);
    expect(await read(await admin("refund", { jobId, credits: 10, reason: "bad clips", ref: "r-1" }))).toMatchObject({ credits: 10, already: false });
    expect(await read(await admin("refund", { jobId, reason: "bad clips", ref: "r-1" }))).toMatchObject({ credits: 10, already: true });
    const twice = await Promise.all([1, 2].map((n) => admin("refund", { jobId, reason: "rest", ref: `r-2${n}` })));
    expect(twice.map((r) => r.status).filter((s) => s === 200)).toHaveLength(1);
    expect(await balance(who)).toBe(start + 30);
    expect((await admin("refund", { jobId, reason: "again", ref: "r-3" })).status).toBeGreaterThanOrEqual(400);
    expect((await admin("refund", { jobId: "nothing", reason: "x", ref: "r-4" })).status).toBe(404);

    const found = await read(await admin("user", { user: who.email.toUpperCase() }));
    expect(found.user).toMatchObject({ id: who.id, disabled: 0 });
    expect(found.user.password_hash).toBeUndefined();
    expect(found.jobs).toEqual([expect.objectContaining({ id: jobId, charged: 30, refunded: 30, source: "youtube" })]);
    expect(await audited("admin_lookup")).toBeGreaterThanOrEqual(1);
  });

  it("disable an account: signed out, jobs cancelled and their holds released, and no way back in", async () => {
    const who = await account();
    await grant(who.id, 1000);
    outside.modalStatus = 503;
    const jobId = await chargedJob(who, 5);
    const done = await read(await admin("disable", { user: who.email, reason: "abuse" }));
    expect(done).toEqual({ userId: who.id, cancelled: 1 });
    expect((await call("GET", "/api/me", undefined, { cookie: who.cookie })).status).toBe(401);
    expect((await call("POST", "/api/auth/signin", { email: who.email, password: PASSWORD }, { ip: who.ip })).status).toBe(401);
    const job = await env.DB.prepare("SELECT status FROM jobs WHERE id = ?1").bind(jobId).first<{ status: string }>();
    expect(job!.status).toBe("cancelled");
    const held = await env.DB.prepare("SELECT COALESCE(-SUM(delta), 0) AS n FROM credit_ledger WHERE job_id = ?1 AND kind IN ('hold', 'release')").bind(jobId).first<{ n: number }>();
    expect(held!.n).toBe(0);

    expect((await admin("enable", { user: who.id })).status).toBe(200);
    expect((await call("POST", "/api/auth/signin", { email: who.email, password: PASSWORD }, { ip: who.ip })).status).toBe(200);
    expect(await audited("admin_disable")).toBe(1);
    expect(await audited("admin_enable")).toBe(1);
  });
});
