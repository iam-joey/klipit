import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { Env } from "../src/env";
import { forgetHealth } from "../src/health";
import worker from "../src/index";
import { maintain } from "../src/maintenance";
import { forgetSent } from "../src/sentry";
import { watch } from "../src/watch";
import { account, call, fakeOutside, grant, outside, read } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  forgetHealth();
  forgetSent();
  await env.DB.batch(["clips", "job_events", "jobs", "probes", "probe_failures", "alerts", "checks", "rate_events"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
  await env.DB.prepare("INSERT OR IGNORE INTO users (id, email, password_hash, created_at) VALUES ('w', 'watched@example.com', '!', 0)").run();
});

const ADMIN = "test-admin-secret-0123456789abcdef";
const founder: Env = { ...env, ALERT_EMAIL: "founder@example.com", SUMMARY_HOUR_UTC: "0" };
/** Without the daily summary, which would be among the mails. */
const quiet: Env = { ...founder, ALERT_EMAIL: "" };
const at = () => Math.floor(Date.now() / 1000);
const mails = () => outside.mails.filter((mail) => mail.to === "founder@example.com");
const subjects = () => mails().map((mail) => mail.subject);
const alarms = () => subjects().filter((subject) => !subject.includes("last 24 hours"));

let count = 0;
function job(status: string, { user = "w", created = at(), updated = 0, finished = null as number | null, code = "" } = {}) {
  return env.DB.prepare(
    `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, finished_at, estimate_credits, estimate_seconds, error_json)
     VALUES (?1, ?2, '{"type":"youtube","title":"Secret title"}', '{}', ?3, 0, ?4, ?5, ?6, 1, 60, ?7)`,
  ).bind(`job${++count}`, user, status, created, updated || created, finished, code ? JSON.stringify({ code }) : null);
}
const failed = (code: string, n: number) => Array.from({ length: n }, () => job("failed", { finished: at(), code }));
const look = async () => {
  await watch(founder);
  return alarms();
};

describe("alerts", () => {
  it("say nothing while all is well", async () => {
    await env.DB.batch([job("done", { finished: at() }), job("running"), job("queued"), ...failed("service_down", 2)]);
    expect(await look()).toEqual([]);
  });

  it("jobs that stopped answering are failed, their credits given back, and counted in one email an hour", async () => {
    const who = await account();
    await grant(who.id, 100);
    const old = at() - 66 * 60;
    await env.DB.batch([
      job("running", { user: who.id, updated: old }),
      job("running", { user: who.id, updated: at() - 11 * 60 }),
    ]);
    const lost = `job${count - 1}`;
    await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at) VALUES (?1, -40, 'hold', ?2, ?2, 0)").bind(who.id, lost).run();
    await maintain(founder);
    await maintain(founder);
    expect(alarms()).toEqual(["Clipkit: jobs stopped answering"]);
    expect(mails()[0]!.text).toContain("1 job(s) said nothing for 65 minutes");
    const { results } = await env.DB.prepare("SELECT status FROM jobs ORDER BY rowid").all<{ status: string }>();
    expect(results.map((row) => row.status)).toEqual(["failed", "running"]);
    expect(await read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }))).toMatchObject({ held: 0 });
    // The limit can be shortened.
    await maintain({ ...founder, STUCK_JOB_MINUTES: "10" });
    expect(alarms()).toHaveLength(1);
  });

  it("a video waiting over 10 minutes, unless its owner's own jobs are why", async () => {
    const long = at() - 11 * 60;
    await env.DB.batch([job("queued", { created: long }), job("running"), job("running")]);
    expect(await look()).toEqual([]);
    await env.DB.prepare("DELETE FROM jobs WHERE status = 'running'").run();
    expect(await look()).toEqual(["Clipkit: videos are waiting too long"]);
    expect(await look()).toHaveLength(1);
  });

  it("the database at 60% of its limit, and again at 80%, once a day each", async () => {
    const size = (await env.DB.prepare("SELECT 1").run()).meta.size_after;
    const holding = (share: number) => watch({ ...founder, DATABASE_LIMIT_BYTES: String(Math.round(size / share)) });
    const told = () => alarms().filter((subject) => subject.includes("database"));
    await holding(0.45);
    expect(told()).toEqual([]);
    await holding(0.7);
    await holding(0.7);
    expect(told()).toEqual(["Clipkit: the database is filling up"]);
    expect(mails().at(-1)!.text).toContain("over 60%");
    await holding(0.92);
    await holding(0.92);
    expect(told()).toEqual(["Clipkit: the database is filling up", "Clipkit: the database is nearly full"]);
  });

  it("many failures that are ours, told by reason and without the engine's own words", async () => {
    await env.DB.batch([...failed("private", 5), ...failed("bad_file", 2), ...failed("service_down", 2)]);
    expect(await look()).toEqual([]);
    await env.DB.batch(failed("Traceback for joey@example.com", 1));
    expect(await look()).toEqual(["Clipkit: many jobs are failing"]);
    const [mail] = mails().filter((found) => found.subject.includes("failing"));
    expect(mail!.text).toContain("3 job(s) failed");
    expect(mail!.text).toContain("service_down 2, job_failed 1");
    expect(mail!.text).not.toContain("joey");
  });

  it("few failures among many good jobs raise nothing", async () => {
    await env.DB.batch([...failed("service_down", 3), ...Array.from({ length: 8 }, () => job("done", { finished: at() }))]);
    expect(await look()).toEqual([]);
  });

  it("an engine that does not answer twice in a row, and not once it answers again", async () => {
    outside.engineStatus = 404;
    expect(await look()).toEqual([]);
    expect(outside.engineSeen).toEqual([{ method: "GET", authorization: null }]);
    // Looked at again at the next minute, not after the usual quarter of an hour.
    await env.DB.prepare("UPDATE checks SET at = at - 60 WHERE name = 'engine'").run();
    expect(await look()).toEqual(["Clipkit: the engine is not answering"]);
    outside.engineStatus = 405;
    await env.DB.prepare("UPDATE checks SET at = at - 60 WHERE name = 'engine'").run();
    await watch(quiet);
    await watch(quiet);
    expect(outside.engineSeen).toHaveLength(3);
    expect(await env.DB.prepare("SELECT fails FROM checks WHERE name = 'engine'").first()).toEqual({ fails: 0 });
  });

  it("can leave the engine alone", async () => {
    await watch({ ...quiet, ENGINE_CHECK_MINUTES: "0" });
    expect(outside.engineSeen).toEqual([]);
  });

  it("probes that get no answer for three videos from two people; one answer clears them", async () => {
    const [one, two] = [await account(), await account()];
    const estimate = (who: typeof one, id: string) =>
      call("POST", "/api/jobs/estimate", { source: { type: "youtube", url: `https://youtu.be/${id}` } }, { cookie: who.cookie, ip: who.ip });
    outside.probeStatus = 503;
    expect((await estimate(one, "aaaaaaaaaaa")).status).toBe(503);
    await estimate(two, "bbbbbbbbbbb");
    outside.probeStatus = 200;
    await estimate(one, "ccccccccccc");
    outside.probeStatus = 503;
    // One person's videos, however many, and two videos from two people: not enough.
    for (const id of ["ddddddddddd", "eeeeeeeeeee", "fffffffffff"]) await estimate(one, id);
    expect(await look()).toEqual([]);
    await env.DB.prepare("DELETE FROM probe_failures").run();
    await estimate(one, "ggggggggggg");
    await estimate(two, "hhhhhhhhhhh");
    expect(await look()).toEqual([]);
    await estimate(two, "iiiiiiiiiii");
    expect(await look()).toEqual(["Clipkit: the engine is not answering"]);
  });

  it("an email that Resend already has under that key counts as sent", async () => {
    await env.DB.batch([job("queued", { created: at() - 700 })]);
    outside.resendStatus = 409;
    await watch(founder);
    outside.resendStatus = 200;
    expect(await look()).toEqual([]);
  });

  it("no_picks from several people says that picking is broken", async () => {
    for (const id of ["p1", "p2", "p3"]) {
      await env.DB.prepare("INSERT OR IGNORE INTO users (id, email, password_hash, created_at) VALUES (?1, ?1, '!', 0)").bind(id).run();
    }
    await env.DB.batch(["p1", "p2", "p3"].map((user) => job("failed", { user, finished: at(), code: "no_picks" })));
    expect(await look()).toEqual(["Clipkit: many jobs are failing"]);
  });

  it("an email that could not be sent is tried again at the next run", async () => {
    await env.DB.batch([job("queued", { created: at() - 700 })]);
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    outside.resendStatus = 500;
    await watch(founder);
    expect(mails()).toEqual([]);
    outside.resendStatus = 200;
    expect(await look()).toEqual(["Clipkit: videos are waiting too long"]);
    error.mockRestore();
  });

  it("go to the log when nobody's address is set", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    await env.DB.batch([job("queued", { created: at() - 700 })]);
    await watch(quiet);
    await watch(quiet);
    const lines = error.mock.calls.filter((line) => line[0] === "alert");
    expect(lines).toHaveLength(1);
    expect(JSON.parse(String(lines[0]![1]))).toMatchObject({ alert: "queue_wait", waiting: 1 });
    expect(outside.mails).toEqual([]);
    error.mockRestore();
  });
});

describe("the daily summary", () => {
  it("is one email a day of counts and money only", async () => {
    await env.DB.batch([
      job("done", { finished: at() }),
      job("running"),
      ...failed("private", 1),
      env.DB.prepare("INSERT INTO job_events (job_id, seq, type, cost_microusd, created_at) VALUES ('x', 1, 'clip_ready', 1500000, ?1)").bind(at()),
    ]);
    await watch(founder);
    await watch(founder);
    expect(mails()).toHaveLength(1);
    const [mail] = mails();
    expect(mail!.subject).toBe("Clipkit: the last 24 hours, 3 jobs, 1 failed");
    expect(mail!.text).toContain("3 new, 1 done, 1 failed, 0 cancelled. Now 1 running, 0 waiting.");
    expect(mail!.text).toContain("Failures by reason: private 1.");
    expect(mail!.text).toContain("Clips delivered: 1.");
    expect(mail!.text).toContain("Spent: 1.50 USD of the 100 USD daily cap.");
    expect(mail!.text).toMatch(/Sign-ups: \d+ new, \d+ confirmed\./);
    expect(mail!.text + mail!.html).not.toMatch(/watched@|Secret title|job\d/);
    // The next day's goes out.
    await env.DB.prepare("UPDATE alerts SET at = at - 86400 WHERE name = 'daily_summary'").run();
    await watch(founder);
    expect(mails()).toHaveLength(2);
  });

  it("waits for its hour", async () => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(new Date("2027-01-02T02:59:00Z"));
    await watch({ ...founder, SUMMARY_HOUR_UTC: "3" });
    expect(mails()).toEqual([]);
    vi.setSystemTime(new Date("2027-01-02T03:00:30Z"));
    await watch({ ...founder, SUMMARY_HOUR_UTC: "3" });
    expect(mails()).toHaveLength(1);
    vi.useRealTimers();
  });
});

describe("the cron", () => {
  it("watches even when the tidying fails, and reports what failed", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const broken = { ...quiet, SENTRY_DSN: "https://key@sentry.test/1", FILES: { list: () => Promise.reject(new Error("R2 is out")) } as unknown as R2Bucket };
    await env.DB.prepare("INSERT OR REPLACE INTO purges (prefix, until) VALUES ('u/gone/', 0)").run();
    const run = worker.scheduled!({} as ScheduledController, broken);
    await expect(run).rejects.toThrow("R2 is out");
    await env.DB.prepare("DELETE FROM purges").run();
    expect(await env.DB.prepare("SELECT fails FROM checks WHERE name = 'cron'").first()).toEqual({ fails: 0 });
    expect(outside.sentry).toHaveLength(1);
    expect(outside.sentry[0]!.body).toContain('"where":"cron"');
    error.mockRestore();
  });
});

describe("health", () => {
  const health = (over: Partial<Env> = {}, authorization?: string) =>
    call("GET", "/api/health", undefined, { headers: authorization ? { authorization } : {}, env: { ADMIN_SECRET: ADMIN, ...over } });
  const down = () => Promise.reject(new Error("unreachable"));

  it("says ok, and nothing more, to anybody", async () => {
    const response = await health();
    expect(response.status).toBe(200);
    expect(await read(response)).toEqual({ ok: true, status: "ok" });
  });

  it("is degraded while videos wait, the engine is silent, the cron has stopped or new videos are refused", async () => {
    const degraded = async (over: Partial<Env> = {}) => {
      forgetHealth();
      expect(await read(await health(over))).toEqual({ ok: true, status: "degraded" });
    };
    await degraded({ ADMISSION_PAUSED: "1" });
    await degraded({ DAILY_COST_CAP_USD: "0" });
    await env.DB.prepare("INSERT INTO checks (name, at, fails) VALUES ('engine', ?1, 2)").bind(at()).run();
    await degraded();
    await env.DB.prepare("UPDATE checks SET name = 'cron', at = ?1, fails = 0").bind(at() - 600).run();
    await degraded();
    await env.DB.prepare("DELETE FROM checks").run();
    await env.DB.batch([job("queued", { created: at() - 700 })]);
    await degraded();
  });

  it("is down, with 503, when the database or the file store does not answer", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    for (const over of [{ FILES: { head: down } as unknown as R2Bucket }, { DB: { prepare: () => ({ first: down, all: down, bind: down }) } as unknown as D1Database }]) {
      forgetHealth();
      const response = await health(over);
      expect(response.status).toBe(503);
      expect(await read(response)).toEqual({ ok: false, status: "down" });
    }
    error.mockRestore();
  });

  it("keeps the public answer for half a minute", async () => {
    await health();
    expect(await read(await health({ ADMISSION_PAUSED: "1" }))).toEqual({ ok: true, status: "ok" });
  });

  it("tells whoever has the admin secret what each check found, and nobody else", async () => {
    await env.DB.batch([job("queued", { created: at() - 700 }), job("running", { user: "w" })]);
    const response = await health({}, `Bearer ${ADMIN}`);
    expect(await read(response)).toMatchObject({
      ok: true,
      status: "degraded",
      checks: {
        d1: { ok: true },
        r2: { ok: true },
        queue: { ok: false, queued: 1, running: 1, waitingTooLong: 1 },
        engine: { ok: true },
        cron: { ok: true },
        admission: { ok: true, paused: false, capReached: false },
      },
    });
    expect((await health({}, "Bearer wrong-secret")).status).toBe(404);
  });
});
