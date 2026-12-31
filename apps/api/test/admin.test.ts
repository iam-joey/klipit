import { env } from "cloudflare:workers";
import { beforeAll, describe, expect, it, vi } from "vitest";
import { account, call, fakeOutside, read } from "./helpers";

beforeAll(fakeOutside);

const SECRET = "test-admin-secret-0123456789abcdef";
const ask = (authorization: string | undefined, secret = SECRET) =>
  call("GET", "/api/admin/metrics", undefined, { headers: authorization ? { authorization } : {}, env: { ADMIN_SECRET: secret } });

describe("metrics", () => {
  it("are not there without the secret", async () => {
    const who = await account();
    const tries = [
      await ask(undefined),
      await ask(`Bearer ${"x".repeat(SECRET.length)}`),
      await ask(SECRET),
      await ask(`Bearer ${SECRET}`, ""),
      await ask("Bearer short", "short"),
      await call("GET", "/api/admin/metrics", undefined, { cookie: who.cookie, env: { ADMIN_SECRET: SECRET } }),
    ];
    for (const response of tries) {
      expect(response.status).toBe(404);
      expect(await read(response)).toMatchObject({ code: "not_found" });
    }
  });

  it("are counts and money, nothing about anybody", async () => {
    const at = Math.floor(Date.now() / 1000);
    await env.DB.prepare("INSERT INTO users (id, email, password_hash, created_at) VALUES ('m', 'm@example.com', '!', 0)").run();
    const job = (id: string, status: string, created: number, finished: number | null) =>
      env.DB.prepare(
        `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, finished_at, estimate_credits, estimate_seconds)
         VALUES (?1, 'm', '{}', '{}', ?2, 0, ?3, ?3, ?4, 1, 60)`,
      ).bind(id, status, created, finished);
    await env.DB.batch([
      job("a", "starting", at, null),
      job("b", "running", at, null),
      job("c", "queued", at, null),
      job("d", "failed", at, at),
      job("e", "done", at, at),
      job("f", "failed", at - 90_000, at - 90_000),
      env.DB.prepare("INSERT INTO job_events (job_id, seq, type, cost_microusd, created_at) VALUES ('d', 1, 'failed', 1234567, ?1)").bind(at),
      env.DB.prepare("INSERT INTO job_events (job_id, seq, type, cost_microusd, created_at) VALUES ('f', 1, 'failed', 5000000, ?1)").bind(at - 90_000),
    ]);
    const response = await ask(`Bearer ${SECRET}`);
    expect(response.status).toBe(200);
    expect(await read(response)).toEqual({ jobsToday: 5, running: 2, queued: 1, failedToday: 1, spendTodayUsd: expect.any(Number), capUsd: 100, probesToday: 0, mailsToday: expect.any(Number) });
  });
});

describe("who may ask", () => {
  const from = (ip: string, list: string, bearer = SECRET) =>
    call("GET", "/api/admin/metrics", undefined, { ip, headers: { authorization: `Bearer ${bearer}` }, env: { ADMIN_SECRET: SECRET, ADMIN_ALLOWED_IPS: list } });

  it("is any address while the list is empty, and only those on it otherwise, however IPv6 is written", async () => {
    expect((await from("198.51.100.20", " , ")).status).toBe(200);
    expect((await from("2001:db8::1", "203.0.113.50, 2001:0DB8:0:0:0:0:0:1")).status).toBe(200);
    // One address, not its whole network.
    expect((await from("2001:db8::2", "2001:db8::1")).status).toBe(404);
    expect((await from("198.51.100.21", "not an address")).status).toBe(404);
  });

  it("does not count right secrets, and writes wrong ones to the log without them or the address", async () => {
    const log = vi.spyOn(console, "warn").mockImplementation(() => {});
    for (let n = 0; n < 15; n++) expect((await from("198.51.100.22", "")).status).toBe(200);
    for (let n = 0; n < 11; n++) await from("198.51.100.23", "", "guess-guess-guess");
    const lines = log.mock.calls.map((line) => line.join(" "));
    expect(lines.filter((line) => line === "admin: a wrong secret was sent")).toHaveLength(10);
    expect(lines).toContain("admin: refused, too many wrong secrets from one address");
    expect(lines.join("\n")).not.toMatch(/guess|198\.51|test-admin-secret/);
    log.mockRestore();
  });
});
