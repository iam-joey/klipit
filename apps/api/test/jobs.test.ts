import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { admit } from "../src/admission";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { youtubeUrl } from "../src/jobs";
import { maintain } from "../src/maintenance";
import { account, call, fakeOutside, grant, outside, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["clips", "job_events", "jobs", "probes"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

const URL_ONLY = { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" };
const LINK = { source: { ...URL_ONLY, durationSeconds: 1800 }, options: { contentType: "auto", language: "auto", maxClips: 5 } };
/** Half an hour at the usual rate: ceil((0.5 * 0.50 + 0.04) * 3 * 100). */
const HELD = 87;

async function create(who: Account, over: Partial<Env> = {}): Promise<string> {
  const response = await call("POST", "/api/jobs", LINK, { cookie: who.cookie, env: over });
  expect(response.status).toBe(200);
  return (await read(response)).jobId;
}

const job = async (who: Account, id: string) => read(await call("GET", `/api/jobs/${id}`, undefined, { cookie: who.cookie }));
const credits = async (who: Account) => read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }));

/** A signed event. `jobId` and `ts` are filled in unless the event says otherwise. */
async function send(jobId: string, event: object, secret = env.ENGINE_EVENTS_SECRET, over: Partial<Env> = {}): Promise<Response> {
  const body = JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), ...event });
  const headers = { "x-clipkit-signature": await hmacHex(secret, body) };
  return call("POST", `/internal/jobs/${jobId}/events`, body, { headers, env: over });
}

const cost = (costUsd: number) => [{ kind: "llm", provider: "openrouter", units: 100, costUsd }];

describe("jobs", () => {
  it("accepts only links to one YouTube video", () => {
    const video = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    for (const link of ["youtu.be/dQw4w9WgXcQ?t=3", `${video}&list=x`, "https://m.youtube.com/shorts/dQw4w9WgXcQ"]) expect(youtubeUrl(link)).toBe(video);
    for (const link of [
      "http://youtu.be/dQw4w9WgXcQ",
      "https://youtube.com.evil.test/watch?v=dQw4w9WgXcQ",
      "https://youtube.com@evil.test/watch?v=dQw4w9WgXcQ",
      "https://www.youtube.com/playlist?list=abc",
      "https://www.youtube.com/live/dQw4w9WgXcQ",
      "https://www.youtube.com/embed/dQw4w9WgXcQ",
      "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
      "https://www.youtube.com:8443/watch?v=dQw4w9WgXcQ",
      "https://youtu.be/dQw4w9WgXcQ/more",
      "https://www.youtube.com/redirect?q=http://127.0.0.1/",
      "file:///etc/passwd",
      "--exec=rm",
    ])
      expect(youtubeUrl(link)).toBeNull();
  });

  it("estimates, holds the estimate, and starts the engine with the token", async () => {
    const who = await account();
    const estimate = await read(await call("POST", "/api/jobs/estimate", LINK, { cookie: who.cookie }));
    expect(estimate).toEqual({ credits: HELD, etaSeconds: 135 });

    const id = await create(who);
    expect(await credits(who)).toMatchObject({ balance: 100, held: HELD });
    expect(outside.started).toHaveLength(1);
    expect(outside.started[0]!.authorization).toBe(`Bearer ${env.MODAL_START_TOKEN}`);
    expect(outside.started[0]!.body).toEqual({
      jobId: id,
      userId: who.id,
      source: { type: "youtube", url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ" },
      videoId: "dQw4w9WgXcQ",
      options: { contentType: "auto", language: "auto", maxClips: 5 },
      // What the 87 credits held pay for: (87 / 300 - 0.04) / 0.5 hours, and a tenth.
      maxSeconds: 1980,
      r2Prefix: `u/${who.id}/j/${id}/`,
      proxy: { on: false, usdPerGb: 4 },
      callbackUrl: `https://api.test/internal/jobs/${id}/events`,
    });

    const second = await call("POST", "/api/jobs", LINK, { cookie: who.cookie });
    expect(second.status).toBe(402);
    expect(await read(second)).toMatchObject({ code: "out_of_credits", balance: 100 - HELD, needed: HELD });
  });

  it("charges the real cost times the margin once, and gives back the rest", async () => {
    const who = await account();
    const id = await create(who);
    expect((await send(id, { seq: 1, type: "step_started", step: "fetch" })).status).toBe(200);
    await send(id, { seq: 2, type: "step_done", step: "fetch", usage: cost(0.011) });
    expect((await job(who, id)).steps.map((step: { state: string }) => step.state)).toEqual(["done", "waiting", "waiting", "waiting", "waiting"]);
    await send(id, { seq: 3, type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 41.5, reason: "Opens on a surprise.\u202e\nThen answers it." } });

    let now = await job(who, id);
    expect(now.status).toBe("running");
    expect(now.steps[3]).toEqual({ name: "render", state: "running" });
    const [clip] = now.clips;
    // Why it was picked comes through as one plain line.
    expect(clip).toMatchObject({ n: 1, title: "A clip", seconds: 41.5, reason: "Opens on a surprise. Then answers it." });
    const url = new URL(clip.previewUrl);
    expect(url.pathname).toBe(`/clipkit-files/u/${who.id}/j/${id}/clips/1.mp4`);
    expect(Number(url.searchParams.get("X-Amz-Expires"))).toBeLessThanOrEqual(3600);
    expect(url.searchParams.get("X-Amz-Signature")).toBeTruthy();
    expect(new URL(clip.downloadUrl).searchParams.get("response-content-disposition")).toContain("attachment");

    const done = { seq: 4, type: "done", usage: cost(0.1) };
    expect((await send(id, done)).status).toBe(200);
    expect(await read(await send(id, done))).toMatchObject({ ok: true });
    await send(id, { seq: 5, type: "failed" });
    // (0.011 + 0.1) x 3 = 33.3 cents, rounded up.
    expect(await credits(who)).toMatchObject({ balance: 66, held: 0 });
    now = await job(who, id);
    expect(now).toMatchObject({ status: "done", error: null, etaSeconds: null });
    expect(now.steps.every((step: { state: string }) => step.state === "done")).toBe(true);
    const { results } = await env.DB.prepare("SELECT kind, delta FROM credit_ledger WHERE job_id = ?1 ORDER BY id").bind(id).all();
    // The clip: 0.011 x 3 = 3.3 cents, so 4. The end: 34 in all, so 30 more; then the rest of the hold comes back.
    expect(results).toEqual([
      { kind: "hold", delta: -HELD },
      { kind: "release", delta: 4 },
      { kind: "charge", delta: -4 },
      { kind: "release", delta: 30 },
      { kind: "charge", delta: -30 },
      { kind: "release", delta: 53 },
    ]);
  });

  it("does not keep why a clip was picked when it holds a phone number", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 30, reason: "Ring +1 (555) 010-9999 to hear more." } });
    const [clip] = (await job(who, id)).clips;
    expect(clip).toMatchObject({ n: 1, title: "A clip" });
    expect(clip).not.toHaveProperty("reason");
  });

  it("counts a repeated event once", async () => {
    const who = await account();
    const id = await create(who);
    const event = { seq: 7, type: "step_done", step: "transcript", usage: cost(0.05) };
    await send(id, event);
    expect(await read(await send(id, event))).toEqual({ ok: true, duplicate: true });
    await send(id, { seq: 8, type: "done" });
    expect(await credits(who)).toMatchObject({ balance: 85, held: 0 });
  });

  it("never charges more than the price that was shown", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "done", usage: cost(5) });
    expect(await credits(who)).toMatchObject({ balance: 100 - HELD, held: 0 });
  });

  it("takes no job to have cost more than any job can", async () => {
    const who = await account();
    await grant(who.id, 10_000);
    const id = await create(who);
    await Promise.all([1, 2, 3].map((seq) => send(id, { seq, type: "step_done", usage: cost(20) })));
    await send(id, { seq: 4, type: "done" });
    expect(await credits(who)).toMatchObject({ balance: 10_100 - HELD, held: 0 });
    // And the daily caps count it the same way: 20 dollars, not 60.
    expect((await call("POST", "/api/jobs", LINK, { cookie: who.cookie, env: { USER_DAILY_COST_CAP_USD: "25" } })).status).toBe(200);
  });

  it("releases everything on failure and says why in fixed words", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "step_started", step: "fetch" });
    await send(id, { seq: 2, type: "failed", usage: cost(0.2), error: { code: "private", message: "raw engine text /tmp/x" } });
    expect(await credits(who)).toMatchObject({ balance: 100, held: 0 });
    const failed = await job(who, id);
    expect(failed).toMatchObject({ status: "failed", error: { code: "private", message: "That video is private." } });
    expect(failed.steps[0]).toEqual({ name: "fetch", state: "failed" });
    expect(await read(await send(id, { seq: 3, type: "done", usage: cost(1) }))).toEqual({ ok: true, cancel: true });
    expect(await credits(who)).toMatchObject({ balance: 100 });
  });

  it("says our own broken file is our fault, charges nothing and lets it be tried again", async () => {
    const who = await account();
    // More than the five jobs a day that may fail on a video before an account has to wait.
    for (let n = 0; n < 7; n++) {
      const id = await create(who);
      await send(id, { seq: 1, type: "step_started", step: "pick" });
      expect((await send(id, { seq: 2, type: "failed", step: "pick", usage: cost(0.01), error: { code: "our_fault" } })).status).toBe(200);
      expect((await job(who, id)).error).toEqual({ code: "our_fault", message: "Something went wrong on our side.", fix: "You were not charged. Try it again." });
    }
    expect(await credits(who)).toMatchObject({ balance: 100, held: 0 });

    const id = await create(who);
    await send(id, { seq: 1, type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 30 }, usage: cost(0.01) });
    await send(id, { seq: 2, type: "failed", error: { code: "our_fault" } });
    expect((await job(who, id)).error.fix).toBe("You paid only for the clips you got.");
    // The charge is in the ledger for good, the clips only for 30 days.
    await env.DB.prepare("UPDATE jobs SET finished_at = finished_at - 40 * 86400 WHERE id = ?1").bind(id).run();
    await maintain(env);
    const later = await job(who, id);
    expect(later.clips).toEqual([]);
    expect(later.error.fix).toBe("You paid only for the clips you got.");
  });

  it("keeps the charge for delivered clips when the job fails or is cancelled, and charges nothing after", async () => {
    for (const how of ["failed", "cancel"]) {
      const who = await account();
      const id = await create(who);
      await send(id, { seq: 1, type: "clip_ready", clip: { n: 1, title: "One", seconds: 30 }, usage: cost(0.1) });
      expect(await credits(who)).toMatchObject({ balance: 70, held: HELD - 30 });
      if (how === "failed") await send(id, { seq: 2, type: "failed", usage: cost(0.1) });
      else await call("DELETE", `/api/jobs/${id}`, undefined, { cookie: who.cookie });
      await send(id, { seq: 3, type: "clip_ready", clip: { n: 2, title: "Two", seconds: 30 }, usage: cost(0.1) });
      expect(await credits(who)).toMatchObject({ balance: 70, held: 0 });
      expect((await job(who, id)).clips).toHaveLength(1);
    }
  });

  it("keeps a cancelled job's place until the engine has heard", async () => {
    const who = await account();
    await grant(who.id, 1000);
    const one = { MAX_RUNNING_PER_USER: "1" };
    const first = await create(who, one);
    await call("DELETE", `/api/jobs/${first}`, undefined, { cookie: who.cookie, env: one });
    const second = await create(who, one);
    expect(outside.started).toHaveLength(1);
    await send(first, { seq: 1, type: "step_done", step: "fetch" }, env.ENGINE_EVENTS_SECRET, one);
    expect(outside.started.map((started) => started.body.jobId)).toEqual([first, second]);
  });

  it("starts nothing for a disabled account", async () => {
    const who = await account();
    await create(who, { ADMISSION_PAUSED: undefined, MAX_RUNNING_GLOBAL: "0" });
    await env.DB.prepare("UPDATE users SET disabled = 1 WHERE id = ?1").bind(who.id).run();
    await maintain(env);
    expect(outside.started).toEqual([]);
  });

  it("keeps a cancelled job's place through a heartbeat, which comes while its steps still run", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "step_started", step: "fetch" });
    await call("DELETE", `/api/jobs/${id}`, undefined, { cookie: who.cookie });
    const held = () => env.DB.prepare("SELECT stopping_until AS held FROM jobs WHERE id = ?1").bind(id).first<{ held: number | null }>();
    expect(await read(await send(id, { seq: 0, type: "heartbeat" }))).toEqual({ ok: true, cancel: true });
    expect((await held())!.held).not.toBeNull();
    await send(id, { seq: 2, type: "failed", step: "fetch", usage: [], error: { code: "cancelled" } });
    expect((await held())!.held).toBeNull();
  });

  it("cancels, releases, and tells the engine to stop", async () => {
    const who = await account();
    const id = await create(who);
    for (let at = 0; at < 2; at++) expect((await call("DELETE", `/api/jobs/${id}`, undefined, { cookie: who.cookie })).status).toBe(200);
    expect(await credits(who)).toMatchObject({ balance: 100, held: 0 });
    expect((await job(who, id)).status).toBe("cancelled");
    expect(await read(await send(id, { seq: 1, type: "done", usage: cost(1) }))).toEqual({ ok: true, cancel: true });
    expect(await credits(who)).toMatchObject({ balance: 100 });
  });

  it("refuses events that are not signed, not well formed, or for another job", async () => {
    const who = await account();
    const id = await create(who);
    const event = { seq: 1, type: "done", usage: cost(0.1) };
    expect((await send(id, event, "x".repeat(40))).status).toBe(401);
    expect((await call("POST", `/internal/jobs/${id}/events`, event)).status).toBe(401);
    for (const bad of [
      { ...event, seq: "1" },
      { ...event, type: "nonsense" },
      { ...event, usage: cost(-1) },
      { ...event, usage: cost(1e9) },
      { ...event, jobId: "another" },
      { ...event, jobId: undefined },
      { ...event, ts: 1 },
      { ...event, ts: undefined },
      { seq: 2, type: "clip_ready" },
    ])
      expect((await send(id, bad)).status).toBe(400);
    expect((await send("nothing", event)).status).toBe(404);
    expect((await send(id, event, env.ENGINE_EVENTS_SECRET, { ENGINE_EVENTS_SECRET: "short" })).status).toBe(503);
    expect(await credits(who)).toMatchObject({ held: HELD });
    const previous = { ENGINE_EVENTS_SECRET: "n".repeat(40), ENGINE_EVENTS_SECRET_PREVIOUS: env.ENGINE_EVENTS_SECRET };
    expect((await send(id, event, env.ENGINE_EVENTS_SECRET, previous)).status).toBe(200);
  });

  it("shows a job only to its owner", async () => {
    const who = await account();
    const other = await account();
    const id = await create(who);
    for (const method of ["GET", "DELETE"]) expect((await call(method, `/api/jobs/${id}`, undefined, { cookie: other.cookie })).status).toBe(404);
    expect((await read(await call("GET", "/api/jobs", undefined, { cookie: other.cookie }))).jobs).toEqual([]);
    expect((await read(await call("GET", "/api/jobs", undefined, { cookie: who.cookie }))).jobs).toMatchObject([{ jobId: id, status: "running" }]);
    const stolen = { source: { type: "upload", key: `u/${other.id}/uploads/x/a.mp4` } };
    expect((await call("POST", "/api/jobs", stolen, { cookie: who.cookie })).status).toBe(404);
  });

  it("gives everyone's first job a place before anyone's second", async () => {
    const one = await account();
    const two = await account();
    await grant(one.id, 1000);
    const tight = { MAX_RUNNING_GLOBAL: "1" };
    const first = await create(one, tight);
    const second = await create(one, tight);
    const third = await create(one, tight);
    const theirs = await create(two, tight);
    expect(outside.started.map((started) => started.body.jobId)).toEqual([first]);
    expect(await job(two, theirs)).toMatchObject({ status: "queued", queuePosition: 1 });
    expect(await job(one, second)).toMatchObject({ status: "queued", queuePosition: 2 });
    expect(await job(one, third)).toMatchObject({ status: "queued", queuePosition: 3 });

    await send(first, { seq: 1, type: "done" }, env.ENGINE_EVENTS_SECRET, tight);
    await send(theirs, { seq: 1, type: "done" }, env.ENGINE_EVENTS_SECRET, tight);
    expect(outside.started.map((started) => started.body.jobId)).toEqual([first, theirs, second]);
  });

  it("runs at most two jobs of one person and keeps at most five waiting", async () => {
    const who = await account();
    await grant(who.id, 1000);
    for (let at = 0; at < 7; at++) await create(who);
    expect(outside.started).toHaveLength(2);
    const eighth = await call("POST", "/api/jobs", LINK, { cookie: who.cookie });
    expect(eighth.status).toBe(429);
    expect(await credits(who)).toMatchObject({ held: 7 * HELD });
  });

  it("tries again when the engine does not answer, and gives up when it refuses", async () => {
    const who = await account();
    outside.modalStatus = 500;
    const id = await create(who);
    expect(await job(who, id)).toMatchObject({ status: "queued" });
    outside.modalStatus = 200;
    await env.DB.prepare("UPDATE jobs SET retry_at = 0 WHERE id = ?1").bind(id).run();
    await maintain(env);
    expect(await job(who, id)).toMatchObject({ status: "running" });

    outside.modalStatus = 400;
    await grant(who.id, 500);
    const refused = await create(who);
    expect(await job(who, refused)).toMatchObject({ status: "failed", error: { code: "service_down" } });
  });

  it("stops at the daily cost cap, when paused, and without proper secrets", async () => {
    const who = await account();
    await grant(who.id, 1000);
    for (const over of [{ ADMISSION_PAUSED: "1" }, { MODAL_START_TOKEN: "short" }, { ENGINE_EVENTS_SECRET: "" }]) {
      expect((await call("POST", "/api/jobs", LINK, { cookie: who.cookie, env: over })).status).toBe(503);
    }
    const capped = await call("POST", "/api/jobs", LINK, { cookie: who.cookie, env: { DAILY_CREDIT_CAP: "10" } });
    expect(await read(capped)).toMatchObject({ code: "daily_cap" });
    const id = await create(who);
    await send(id, { seq: 1, type: "done", usage: cost(1) });
    expect((await call("POST", "/api/jobs", LINK, { cookie: who.cookie, env: { DAILY_COST_CAP_USD: "1" } })).status).toBe(503);
  });

  it("does not give up on a job that says it is still at work, and tells one that is over to stop", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 10, type: "step_started", step: "fetch" });
    const silent = () => env.DB.prepare("UPDATE jobs SET updated_at = unixepoch() - 70 * 60 WHERE id = ?1").bind(id).run();
    const kept = () => env.DB.prepare("SELECT COUNT(*) AS n FROM job_events WHERE job_id = ?1").bind(id).first<{ n: number }>();
    await silent();
    // Sent again and again under no number of its own, and not kept.
    for (let n = 0; n < 2; n++) expect(await read(await send(id, { seq: 0, type: "heartbeat" }))).toEqual({ ok: true });
    await maintain(env);
    expect((await job(who, id)).status).toBe("running");
    expect((await kept())!.n).toBe(1);
    // With nothing heard for that long, it is lost, and a late heartbeat is told to stop.
    await silent();
    await maintain(env);
    expect((await job(who, id)).status).toBe("failed");
    expect(await read(await send(id, { seq: 0, type: "heartbeat" }))).toEqual({ ok: true, cancel: true });
    expect((await kept())!.n).toBe(1);
  });

  it("raises an alert once when 80% of the daily cost cap is spent", async () => {
    const who = await account();
    const id = await create(who);
    const owner = { DAILY_COST_CAP_USD: "1", ALERT_EMAIL: "founder@example.com" };
    const alerts = () => outside.mails.filter((mail) => mail.to === owner.ALERT_EMAIL).map((mail) => mail.subject);
    await send(id, { seq: 1, type: "step_done", usage: cost(0.5) });
    await maintain({ ...env, ...owner });
    expect(alerts()).toEqual([]);
    await send(id, { seq: 2, type: "step_done", usage: cost(0.3) });
    await maintain({ ...env, ...owner });
    await maintain({ ...env, ...owner });
    expect(alerts()).toEqual(["Clipkit: 80% of the daily cost cap is used"]);
    await send(id, { seq: 3, type: "step_done", usage: cost(0.3) });
    await maintain({ ...env, ...owner });
    expect(alerts().at(-1)).toContain("100%");
  });

  it("starts a crowd of jobs a few at a time and leaves the rest to the queue", async () => {
    await env.DB.batch(
      Array.from({ length: 60 }, (_, n) =>
        env.DB.prepare(
          `INSERT INTO users (id, email, password_hash, created_at, verified_at) VALUES ('crowd${n}', 'crowd${n}@example.com', '!', 0, 0)`,
        ),
      ).concat(
        Array.from({ length: 60 }, (_, n) =>
          env.DB.prepare(
            `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, estimate_credits, estimate_seconds)
             VALUES ('job${n}', 'crowd${n}', '{"type":"youtube","url":"x"}', '{}', 'queued', 0, ${n}, 0, 1, 60)`,
          ),
        ),
      ),
    );
    await admit(env);
    expect(outside.started).toHaveLength(48);
    await admit(env);
    expect(outside.started).toHaveLength(60);
  });

  it("ends a job that has gone silent and returns its credits", async () => {
    const who = await account();
    const id = await create(who);
    await env.DB.prepare("UPDATE jobs SET updated_at = 0 WHERE id = ?1").bind(id).run();
    await maintain(env);
    expect(await job(who, id)).toMatchObject({ status: "failed", error: { code: "took_too_long" } });
    expect(await credits(who)).toMatchObject({ balance: 100, held: 0 });
  });

  it("throws away uploads after a week and clips after a month", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "clip_ready", clip: { n: 1, title: "One", seconds: 30 } });
    await send(id, { seq: 2, type: "done" });
    const clip = `u/${who.id}/j/${id}/clips/1.mp4`;
    const source = `u/${who.id}/uploads/x/a.mp4`;
    await env.FILES.put(clip, "clip");
    await env.FILES.put(source, "video");
    await env.DB.prepare("INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at) VALUES ('x', ?1, ?2, 'r', 'a.mp4', 5, 'video/mp4', 5, 'complete', unixepoch() - 8 * 86400)")
      .bind(who.id, source)
      .run();
    await maintain(env);
    expect(await env.FILES.head(source)).toBeNull();
    expect(await env.FILES.head(clip)).not.toBeNull();
    await env.DB.prepare("UPDATE jobs SET finished_at = finished_at - 31 * 86400").run();
    await maintain(env);
    expect(await env.FILES.head(clip)).toBeNull();
    expect((await job(who, id)).clips).toEqual([]);
  });

  it("removes a person's jobs and files with their account, and keeps the ledger", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "clip_ready", clip: { n: 1, title: "One", seconds: 30 } });
    await env.FILES.put(`u/${who.id}/j/${id}/clips/1.mp4`, "clip");
    expect((await call("DELETE", "/api/me", {}, { cookie: who.cookie })).status).toBe(200);
    expect((await env.FILES.list({ prefix: `u/${who.id}/` })).objects).toEqual([]);
    expect(await read(await send(id, { seq: 2, type: "done" }))).toMatchObject({ code: "not_found" });
  });
});

describe("how long is left", () => {
  /** A done clips job of `who`: guessed at 100 s, it took `took` s, with `render` s of them from the first clip's start. */
  async function past(who: Account, id: string, took: number, render: number) {
    const start = Math.floor(Date.now() / 1000) - 100_000;
    await env.DB.batch([
      env.DB.prepare(
        `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, started_at, finished_at, updated_at, estimate_credits, estimate_seconds, kind)
         VALUES (?1, ?2, '{"title":"Before"}', '{}', 'done', 0, ?3, ?3, ?4, ?4, 1, 100, 'clips')`,
      ).bind(id, who.id, start, start + took),
      env.DB.prepare("INSERT INTO job_events (job_id, seq, type, step, created_at) VALUES (?1, 1, 'step_started', 'render', ?2)").bind(id, start + took - render),
    ]);
  }
  /** As if job `id` had begun its steps `seconds` longer ago. */
  const later = (id: string, seconds: number) =>
    env.DB.batch([
      env.DB.prepare("UPDATE jobs SET started_at = started_at - ?2 WHERE id = ?1").bind(id, seconds),
      env.DB.prepare("UPDATE job_events SET created_at = created_at - ?2 WHERE job_id = ?1").bind(id, seconds),
    ]);
  const left = async (who: Account, id: string): Promise<number> => (await job(who, id)).etaSeconds;
  const about = (seconds: number, expected: number) => {
    expect(seconds).toBeLessThanOrEqual(expected);
    expect(seconds).toBeGreaterThan(expected - 5);
  };

  it("is never under a minute until the last step is at work", async () => {
    const who = await account();
    const id = await create(who);
    await send(id, { seq: 1, type: "step_started", step: "fetch" });
    about(await left(who, id), 135);
    await later(id, 600);
    expect(await left(who, id)).toBe(60);
    await send(id, { seq: 2, type: "step_started", step: "render" });
    expect(await left(who, id)).toBe(60);
    await send(id, { seq: 3, type: "step_started", step: "finish" });
    await later(id, 600);
    expect(await left(who, id)).toBe(15);
  });

  it("goes by how long the last jobs took, from where this one is", async () => {
    const who = await account();
    const estimate = async () => (await read(await call("POST", "/api/jobs/estimate", LINK, { cookie: who.cookie }))).etaSeconds as number;
    for (let n = 0; n < 3; n++) await past(who, `once${n}`, 100, 50);
    for (let n = 0; n < 3; n++) await past(who, `twice${n}`, 200, 100);
    for (let n = 0; n < 3; n++) await past(who, `thrice${n}`, 300, 200);
    // Nine jobs say nothing yet: the price's own guess.
    expect(await estimate()).toBe(135);
    await past(who, "tenth", 300, 200);
    // Three quarters of the last jobs took no more than three times their guess.
    expect(await estimate()).toBe(405);

    const id = await create(who);
    await send(id, { seq: 1, type: "step_started", step: "fetch" });
    about(await left(who, id), 405);
    await send(id, { seq: 2, type: "step_started", step: "render" });
    // They had twice their guess still to run when their first clip was begun.
    about(await left(who, id), 270);
    await later(id, 100);
    about(await left(who, id), 170);
    await later(id, 500);
    expect(await left(who, id)).toBe(60);
  });

  it("is not stretched by a few jobs that hung", async () => {
    const who = await account();
    const estimate = async () => (await read(await call("POST", "/api/jobs/estimate", LINK, { cookie: who.cookie }))).etaSeconds as number;
    // One 10-hour job among a few is not believed at all...
    await past(who, "hung0", 36_000, 35_000);
    for (let n = 0; n < 2; n++) await past(who, `quick${n}`, 100, 50);
    expect(await estimate()).toBe(135);
    // ...and with enough of them, three in ten count for three times the middle one and no more.
    for (let n = 1; n < 3; n++) await past(who, `hung${n}`, 36_000, 35_000);
    for (let n = 2; n < 7; n++) await past(who, `quick${n}`, 100, 50);
    expect(await estimate()).toBe(405);
  });
});

describe("the length of a link", () => {
  const estimate = (who: Account, source: object = URL_ONLY) => call("POST", "/api/jobs/estimate", { source }, { cookie: who.cookie });
  const make = (who: Account, source: object = URL_ONLY) => call("POST", "/api/jobs", { source }, { cookie: who.cookie });

  it("is asked of the engine, with the token, and the browser's word is not taken", async () => {
    const who = await account();
    const response = await estimate(who, { ...URL_ONLY, durationSeconds: 5 });
    expect(await read(response)).toMatchObject({ credits: HELD });
    expect(outside.probed).toEqual([
      { authorization: `Bearer ${env.MODAL_START_TOKEN}`, body: { source: { type: "youtube", url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ" } } },
    ]);
  });

  it("is all that is held, so a short video leaves the rest of a small balance free", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 120 };
    for (let at = 0; at < 2; at++) expect((await make(who)).status).toBe(200);
    // (2 / 60 x 0.50 + 0.04) x 300 = 17 cents.
    expect(await credits(who)).toMatchObject({ balance: 100, held: 34 });
  });

  it("quotes enough for the machines too, so that a job as estimated is charged no more than was held", async () => {
    const who = await account();
    await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, 1000, 'grant', 'more', 1)").bind(who.id).run();
    outside.probeAnswer = { durationSeconds: 3600 };
    const id = await create(who);
    // Speech and AI at their usual 0.45, and the dearest compute of an hour (deploy/modal/README.md): 0.07.
    await send(id, { seq: 1, type: "step_done", step: "pick", usage: cost(0.45) });
    await send(id, { seq: 2, type: "clip_ready", step: "render", clip: { n: 1, title: "A clip", seconds: 40 } });
    await send(id, { seq: 3, type: "done", usage: [{ kind: "compute", provider: "modal", units: 900, costUsd: 0.07 }] });
    // (0.45 + 0.07) x 300 = 156 of the 162 held.
    expect(await credits(who)).toMatchObject({ balance: 1100 - 156, held: 0 });
  });

  it("says how many credits are needed before anything is started", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 3600 };
    // (0.50 + 0.04) x 300 = 162. The price is shown all the same.
    expect(await read(await estimate(who))).toMatchObject({ credits: 162 });
    const refused = await make(who);
    expect(refused.status).toBe(402);
    expect(await read(refused)).toMatchObject({ code: "out_of_credits", needed: 162, balance: 100, fix: "This video needs about 162 credits; you have 100." });
    expect(outside.started).toEqual([]);
    expect(await credits(who)).toMatchObject({ balance: 100, held: 0 });
  });

  it("is kept for an hour for everybody, and names the job", async () => {
    const [who, other] = [await account(), await account()];
    await estimate(who);
    await make(who, { type: "youtube", url: "https://m.youtube.com/shorts/dQw4w9WgXcQ" });
    const id = (await read(await make(other))).jobId;
    expect(outside.probed).toHaveLength(1);
    expect(await job(other, id)).toMatchObject({ title: "A long talk" });
    // Both engines' starts name the same folder of the shared cache, and each their own folder for what is theirs.
    const [first, second] = outside.started.map((started) => started.body as typeof started.body & { videoId: string });
    expect([first!.videoId, second!.videoId]).toEqual(["dQw4w9WgXcQ", "dQw4w9WgXcQ"]);
    expect(first!.r2Prefix.startsWith(`u/${who.id}/`)).toBe(true);
    expect(second!.r2Prefix.startsWith(`u/${other.id}/`)).toBe(true);

    await env.DB.prepare("UPDATE probes SET at = at - 3601").run();
    await estimate(who);
    expect(outside.probed).toHaveLength(2);
    await env.DB.prepare("UPDATE probes SET at = at - 3601").run();
    await maintain(env);
    expect(await env.DB.prepare("SELECT COUNT(*) AS n FROM probes").first()).toEqual({ n: 0 });
  });

  it("refuses a video that cannot be had, in our words, and keeps no answer", async () => {
    const who = await account();
    outside.probeStatus = 422;
    outside.probeAnswer = { code: "private", message: "raw engine text /tmp/x" };
    for (const response of [await estimate(who), await make(who)]) {
      expect(response.status).toBe(422);
      expect(await read(response)).toMatchObject({ code: "private", message: "That video is private.", fix: "Upload the file instead." });
    }
    outside.probeAnswer = { code: "constructor" };
    expect(await read(await estimate(who))).toMatchObject({ code: "job_failed" });
    expect(outside.probed).toHaveLength(3);
    expect(outside.started).toEqual([]);
    expect(await credits(who)).toMatchObject({ held: 0 });
  });

  it("says the service is down when the probe does not answer properly, and holds nothing", async () => {
    const who = await account();
    const answers: [number, object][] = [
      [500, {}],
      [401, {}],
      [200, {}],
      [200, { durationSeconds: 0 }],
      [200, { durationSeconds: "600" }],
      [200, { durationSeconds: 600, title: "x".repeat(70_000) }],
    ];
    for (const [status, answer] of answers) {
      outside.probeStatus = status;
      outside.probeAnswer = answer;
      const response = await make(who);
      expect(response.status).toBe(503);
      expect(await read(response)).toMatchObject({ code: "service_down" });
    }
    const unset = await call("POST", "/api/jobs", { source: URL_ONLY }, { cookie: who.cookie, env: { MODAL_PROBE_URL: undefined } });
    expect(unset.status).toBe(503);
    expect(await credits(who)).toMatchObject({ balance: 100, held: 0 });
  });

  it("refuses a video longer than four hours", async () => {
    const who = await account();
    await grant(who.id, 1000);
    outside.probeAnswer = { durationSeconds: 4 * 3600 + 1 };
    const response = await make(who);
    expect(response.status).toBe(400);
    expect(await read(response)).toMatchObject({ code: "bad_input" });
    expect(outside.started).toEqual([]);
  });

  it("cleans the title, and shows the link when there is none", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 60, title: " a\u202eb\nc " };
    const first = (await read(await make(who))).jobId;
    expect((await job(who, first)).title).toBe("a b c");
    outside.probeAnswer = { durationSeconds: 60 };
    const second = (await read(await make(who, { type: "youtube", url: "https://youtu.be/aaaaaaaaaaa" }))).jobId;
    expect((await job(who, second)).title).toBe("https://www.youtube.com/watch?v=aaaaaaaaaaa");
  });

  it("is asked only so often by one person, and not at all for a link that is refused", async () => {
    const who = await account();
    expect((await estimate(who, { type: "youtube", url: "http://169.254.169.254/" })).status).toBe(400);
    expect(outside.probed).toEqual([]);
    const link = (n: number) => ({ type: "youtube", url: `https://youtu.be/${String(n).padStart(11, "v")}` });
    for (let n = 0; n < 30; n++) expect((await estimate(who, link(n))).status).toBe(200);
    expect((await estimate(who, link(30))).status).toBe(429);
    // What is kept costs nothing to ask again.
    expect((await estimate(who, link(0))).status).toBe(200);
    expect(outside.probed).toHaveLength(30);
  });
});

// SECURITY-REVIEW-errors.md, E1.
describe("unpaid jobs a video can bring about", () => {
  it("counts a costly job that failed as `unexpected`, which a crafted upload brings about in `render`", async () => {
    const who = await account();
    for (let n = 0; n < 5; n++) {
      const id = await create(who);
      await send(id, { seq: 31, type: "step_done", step: "pick", usage: cost(0.01) });
      await send(id, { seq: 9999, type: "failed", step: "render", error: { code: "unexpected" } });
      expect(await job(who, id)).toMatchObject({ status: "failed" });
    }
    expect((await call("POST", "/api/jobs", LINK, { cookie: who.cookie })).status).toBe(429);
  });

  // SECURITY-REVIEW-faster.md: the first clip can arrive, and be paid for, before the picking's AI is reported.
  it("counts a job cancelled after its first clip while its clips were still being picked", async () => {
    for (const picked of [true, false]) {
      const who = await account();
      // Enough for the clips paid for and one more job.
      await grant(who.id, 1000);
      for (let n = 0; n < 5; n++) {
        const id = await create(who);
        await send(id, { seq: 1001, type: "clip_ready", clip: { n: 1, title: "One", seconds: 30 }, usage: cost(0.01) });
        if (picked) await send(id, { seq: 31, type: "step_done", step: "pick", usage: cost(0.01) });
        await call("DELETE", `/api/jobs/${id}`, undefined, { cookie: who.cookie });
        // What the engine had spent on the picking, told once it has stopped.
        await send(id, { seq: 9999, type: "failed", step: "pick", usage: cost(0.01), error: { code: "cancelled" } });
      }
      expect((await call("POST", "/api/jobs", LINK, { cookie: who.cookie })).status, `picked: ${picked}`).toBe(picked ? 200 : 429);
    }
  });
});
