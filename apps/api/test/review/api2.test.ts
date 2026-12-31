// Security review of the follow-ups (SECURITY-REVIEW-api2.md): probe, shared-cache hint, emails, admin metrics.
// The tests named L1 to L3 fail until the finding is fixed; the others pin down what was found to be right.
import { env } from "cloudflare:test";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import type { Env } from "../../src/env";
import { account, call, fakeOutside, outside } from "../helpers";

const SECRET = "review-admin-secret-0123456789-abcdefgh";
const ID = "dQw4w9WgXcQ";
const link = (url = `https://youtu.be/${ID}`) => ({ source: { type: "youtube", url } });
const metrics = (given: string, ip: string, extra: Record<string, string> = {}) =>
  call("GET", "/api/admin/metrics", undefined, {
    ip,
    headers: { authorization: `Bearer ${given}` },
    env: { ADMIN_SECRET: SECRET, ...extra } as Partial<Env>,
  });

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["probes", "rate_events"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

describe("admin metrics", () => {
  it("L1: the address list the deploy files ask for (ADMIN_ALLOWED_IPS) is enforced", async () => {
    expect((await metrics(SECRET, "198.51.100.7", { ADMIN_ALLOWED_IPS: "203.0.113.50" })).status).toBe(404);
    expect((await metrics(SECRET, "203.0.113.50", { ADMIN_ALLOWED_IPS: "203.0.113.50" })).status).toBe(200);
  });

  it("L3: one address cannot guess at the secret without end", async () => {
    for (let guess = 0; guess < 30; guess++) await metrics(`wrong-${guess}`, "198.51.100.9");
    expect((await metrics(SECRET, "198.51.100.9")).status).not.toBe(200);
  });

  it("is not there without the secret, or with a short one set", async () => {
    expect((await metrics("", "198.51.100.1")).status).toBe(404);
    expect((await metrics("short", "198.51.100.1", { ADMIN_SECRET: "short" })).status).toBe(404);
    expect((await metrics("undefined", "198.51.100.1", { ADMIN_SECRET: undefined as unknown as string })).status).toBe(404);
  });
});

describe("probe", () => {
  it("L2: the pause switch stops the calls to the engine, for the price too", async () => {
    const who = await account();
    await call("POST", "/api/jobs/estimate", link(), { cookie: who.cookie, env: { ADMISSION_PAUSED: "1" } });
    expect(outside.probed).toHaveLength(0);
  });

  it("sends the engine only a link rebuilt from the id", async () => {
    const who = await account();
    const tricks = [
      `https://www.youtube.com\\@evil.example/watch?v=${ID}`,
      `https://www.youtube.com/watch?v=${ID}&next=http://169.254.169.254/`,
      `youtube.com/shorts/${ID}?x=$(id)#--exec`,
    ];
    for (const url of tricks) {
      await env.DB.prepare("DELETE FROM probes").run();
      await call("POST", "/api/jobs/estimate", link(url), { cookie: who.cookie });
    }
    expect(outside.probed.length).toBeGreaterThan(0);
    for (const probe of outside.probed) expect(probe.body).toEqual({ source: { type: "youtube", url: `https://www.youtube.com/watch?v=${ID}` } });
  });

  it("never calls the engine for another host", async () => {
    const who = await account();
    const others = [`https://evil.example/watch?v=${ID}`, `https://youtube.com.evil.example/watch?v=${ID}`, `http://youtu.be/${ID}`, `https://youtu.be:8443/${ID}`];
    for (const url of others) expect((await call("POST", "/api/jobs/estimate", link(url), { cookie: who.cookie })).status).toBe(400);
    expect(outside.probed).toHaveLength(0);
  });
});
