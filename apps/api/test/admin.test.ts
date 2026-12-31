import { env } from "cloudflare:workers";
import { beforeAll, describe, expect, it } from "vitest";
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
    expect(await read(response)).toEqual({ jobsToday: 5, running: 2, queued: 1, failedToday: 1, spendTodayUsd: 1.23, capUsd: 100 });
  });
});
