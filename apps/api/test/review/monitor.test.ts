// Security review of the monitoring work (SECURITY-REVIEW-monitor.md). Each test states what must hold; it fails until the
// finding it names is fixed. Nothing leaves this computer.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { Env } from "../../src/env";
import { forgetHealth } from "../../src/health";
import worker from "../../src/index";
import { maintain } from "../../src/maintenance";
import { errorInfo, scrub } from "../../src/scrub";
import { forgetSent } from "../../src/sentry";
import { watch } from "../../src/watch";
import { account, call, fakeOutside, outside, read } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  forgetHealth();
  forgetSent();
  await env.DB.batch(["clips", "job_events", "jobs", "probes", "alerts", "checks"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
  await env.DB.prepare("INSERT OR IGNORE INTO users (id, email, password_hash, created_at) VALUES ('w', 'watched@example.com', '!', 0)").run();
});

const ADMIN = "test-admin-secret-0123456789abcdef";
const founder: Env = { ...env, ALERT_EMAIL: "founder@example.com", SUMMARY_HOUR_UTC: "0" };
const at = () => Math.floor(Date.now() / 1000);
const alarms = () => outside.mails.map((mail) => mail.subject).filter((subject) => subject.startsWith("Clipkit:") && !subject.includes("last 24 hours"));

let count = 0;
function job(status: string, { updated = at(), finished = null as number | null, code = "" } = {}) {
  return env.DB.prepare(
    `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, finished_at, estimate_credits, estimate_seconds, error_json)
     VALUES (?1, 'w', '{}', '{}', ?2, 0, ?3, ?3, ?4, 1, 60, ?5)`,
  ).bind(`review${++count}`, status, updated, finished, code ? JSON.stringify({ code }) : null);
}

describe("S1: what is scrubbed", () => {
  it("S1a: does not take text in the message for a line of the stack", () => {
    const info = errorInfo(new Error("could not parse:\n    at joey@example.com:1:1"));
    expect(JSON.stringify(info)).not.toContain("joey@example.com");
  });

  it("S1b: takes out a file name with brackets or an apostrophe", () => {
    for (const name of ["Priya wedding (1).mp4", "Priya wedding [final].mov", "Priya's (2).mkv"]) {
      expect(scrub(`cannot read: ${name}`)).not.toContain("Priya");
    }
  });

  it("S1c: takes out a secret that the length limit cuts in two", () => {
    const secret = env.MODAL_START_TOKEN;
    const start = "https://example.com/";
    const text = `${start}${"a".repeat(2000 - start.length - 1 - 24)} ${secret}`;
    expect(scrub(text, env)).not.toContain(secret.slice(0, 16));
  });
});

describe("S2: errors of the cron and the queue", () => {
  it("are not thrown on to the platform's own log as they were", async () => {
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});
    const broken = {
      prepare() {
        throw new Error("D1 broke for joey@example.com");
      },
    } as unknown as D1Database;
    const batch = { ackAll() {}, messages: [] } as unknown as MessageBatch<{ type: "admit" }>;
    const thrown = await Promise.resolve(worker.queue(batch, { ...env, DB: broken })).then(
      () => null,
      (error: unknown) => error as Error,
    );
    quiet.mockRestore();
    expect(thrown).not.toBeNull();
    expect(`${thrown!.message}\n${thrown!.stack}`).not.toContain("joey@example.com");
  });
});

describe("H: the health check", () => {
  it("H1: looks once when many ask at the same moment", async () => {
    let looks = 0;
    const files = {
      head: async (key: string) => {
        looks++;
        return env.FILES.head(key);
      },
    } as unknown as R2Bucket;
    await Promise.all(Array.from({ length: 25 }, () => call("GET", "/api/health", undefined, { env: { FILES: files } })));
    expect(looks).toBe(1);
  });

  it("H2: still tells the founder what is wrong when the database is down", async () => {
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});
    const broken = {
      prepare() {
        throw new Error("D1 is down");
      },
      batch() {
        throw new Error("D1 is down");
      },
    } as unknown as D1Database;
    const response = await call("GET", "/api/health", undefined, {
      headers: { authorization: `Bearer ${ADMIN}` },
      env: { DB: broken, ADMIN_SECRET: ADMIN },
    });
    quiet.mockRestore();
    expect(response.status).toBe(503);
  });
});

describe("W: the watchdog", () => {
  it("W1: one person's video that the engine cannot answer for does not turn the site's status", async () => {
    const who = await account();
    outside.probeStatus = 500;
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});
    for (let n = 0; n < 3; n++) {
      await call("POST", "/api/jobs/estimate", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" } }, { cookie: who.cookie, ip: who.ip });
    }
    await watch(founder);
    forgetHealth();
    const health = await read(await call("GET", "/api/health"));
    quiet.mockRestore();
    expect(alarms()).toEqual([]);
    expect(health.status).toBe("ok");
  });

  it("W2: an alert email whose answer was lost is retried under the same key", async () => {
    await env.DB.batch(Array.from({ length: 3 }, () => job("failed", { finished: at(), code: "service_down" })));
    const spy = vi.mocked(globalThis.fetch);
    const usual = spy.getMockImplementation()!;
    const keys: string[] = [];
    spy.mockImplementation(async (input, init) => {
      const request = new Request(input as RequestInfo, init);
      if (new URL(request.url).host !== "resend.test") return usual(input, init);
      const mail = (await request.json()) as { subject: string };
      if (mail.subject.includes("failing")) keys.push(request.headers.get("idempotency-key")!);
      return new Response("{}", { status: 504 });
    });
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      await watch(founder);
      await new Promise((done) => setTimeout(done, 1100));
      await watch(founder);
    } finally {
      spy.mockImplementation(usual);
      quiet.mockRestore();
    }
    expect(keys).toHaveLength(2);
    expect(keys[1]).toBe(keys[0]);
  });

  it("W3: videos with nothing worth clipping are not a fault of ours", async () => {
    await env.DB.batch(Array.from({ length: 3 }, () => job("failed", { finished: at(), code: "no_picks" })));
    await watch(founder);
    expect(alarms()).toEqual([]);
  });

  it("W4: a job that speaks while the stuck ones are being failed is left running", async () => {
    await job("running", { updated: at() - 31 * 60 }).run();
    const id = `review${count}`;
    // The engine's event lands between the look for silent jobs and the marking of them.
    const late = {
      prepare(sql: string) {
        const statement = env.DB.prepare(sql);
        if (!sql.startsWith("SELECT id FROM jobs WHERE status = 'running' AND updated_at")) return statement;
        return {
          bind: (...values: unknown[]) => ({
            all: async () => {
              const found = await statement.bind(...values).all();
              await env.DB.prepare("UPDATE jobs SET updated_at = ?2 WHERE id = ?1").bind(id, at()).run();
              return found;
            },
          }),
        };
      },
      batch: (statements: D1PreparedStatement[]) => env.DB.batch(statements),
    } as unknown as D1Database;
    const quiet = vi.spyOn(console, "warn").mockImplementation(() => {});
    await maintain({ ...env, DB: late });
    quiet.mockRestore();
    const found = await env.DB.prepare("SELECT status FROM jobs WHERE id = ?1").bind(id).first<{ status: string }>();
    expect(found!.status).toBe("running");
  });
});
