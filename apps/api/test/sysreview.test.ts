// What the fixes of the whole-system review's second round do (docs/security/system-review-round2.md), beyond the
// review's own tests (review/system2.test.ts).
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { maintain } from "../src/maintenance";
import { watch } from "../src/watch";
import { account, call, fakeOutside, grant, outside, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM alerts", "DELETE FROM checks", "DELETE FROM jobs WHERE status <> 'done'"].map((sql) => env.DB.prepare(sql)));
});

const LINK = { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } };
let seq = 0;
async function event(job: string, body: object): Promise<Response> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  return call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}
const make = (who: Account) => call("POST", "/api/jobs", LINK, { cookie: who.cookie });
const spent = (usd: number) => ({ type: "step_done", step: "pick", usage: [{ kind: "ai", provider: "openrouter", units: 1, costUsd: usd }] });

async function aWeekLater(): Promise<void> {
  await env.DB.batch([
    env.DB.prepare("UPDATE jobs SET created_at = created_at - 604800, finished_at = finished_at - 604800, admitted_at = admitted_at - 604800, stopping_until = NULL"),
    env.DB.prepare("UPDATE job_events SET created_at = created_at - 604800"),
  ]);
}

/** A job that is started, costs `usd` and is cancelled before anything is delivered. */
async function cancelled(who: Account, usd: number): Promise<void> {
  const job = (await read(await make(who))).jobId as string;
  await event(job, spent(usd));
  expect((await call("DELETE", `/api/jobs/${job}`, undefined, { cookie: who.cookie })).status).toBe(200);
  // The engine's next word says it has stopped.
  await event(job, { type: "step_done", step: "pick" });
}

describe("M4: what is cancelled is counted for good", () => {
  it("stops an account that never paid once it has cost a dollar, today or any later day", async () => {
    const who = await account();
    await cancelled(who, 0.6);
    await cancelled(who, 0.5);
    // Today the free account's daily limit answers first; a week later the daily limit is empty again and this one is not.
    expect((await make(who)).status).toBe(429);
    await aWeekLater();
    const refused = await make(who);
    expect(refused.status).toBe(402);
    expect((await read(refused)).code).toBe("unpaid_limit");
  });

  it("gives more room to an account that bought credits", async () => {
    const who = await account();
    await grant(who.id, 500);
    await cancelled(who, 0.6);
    await cancelled(who, 0.5);
    // 1 dollar and a tenth of the 5 bought.
    expect((await make(who)).status).toBe(200);
    await cancelled(who, 0.5);
    expect((await make(who)).status).toBe(402);
  });

  it("counts what was cancelled and not yet answered for, and leaves our own failures out", async () => {
    const who = await account();
    for (let n = 0; n < 2; n++) {
      const job = (await read(await make(who))).jobId as string;
      await event(job, spent(1.5));
      await event(job, { type: "failed", error: { code: "service_down" } });
    }
    await aWeekLater();
    expect((await make(who)).status).toBe(200);
  });
});

describe("L5: the limit can be left", () => {
  const secret = "test-admin-secret-0123456789abcdef";
  const admin = (body: object) => call("POST", "/internal/admin/unpaid", body, { headers: { authorization: `Bearer ${secret}` }, env: { ADMIN_SECRET: secret } });

  it("by the founder's reset, once for a reference", async () => {
    const who = await account();
    await cancelled(who, 0.6);
    await cancelled(who, 0.5);
    await aWeekLater();
    expect((await make(who)).status).toBe(402);
    const body = { user: who.id, reason: "one late cancel", ref: `reset-${who.id}` };
    expect((await read(await admin(body))).already).toBe(false);
    expect((await read(await admin(body))).already).toBe(true);
    expect((await make(who)).status).toBe(200);
    // The history a person sees holds no row for it.
    const { history } = await read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }));
    expect(history.every((row: { delta: number }) => row.delta !== 0)).toBe(true);
  });

  it("but not by a purchase that was then given back", async () => {
    const who = await account();
    await grant(who.id, 500);
    await cancelled(who, 2);
    await grant(who.id, 500);
    // As a refund through Dodo writes it: a negative row of the same purchase.
    await env.DB.prepare(
      `INSERT INTO credit_ledger (user_id, delta, kind, key, detail_json, created_at)
       SELECT user_id, -delta, 'grant', key || ':back', json_object('payment', key), created_at FROM credit_ledger WHERE user_id = ?1 AND kind = 'grant' ORDER BY id DESC LIMIT 1`,
    )
      .bind(who.id)
      .run();
    await env.DB.prepare("UPDATE jobs SET finished_at = finished_at - 604800, admitted_at = admitted_at - 604800").run();
    await env.DB.prepare("UPDATE job_events SET created_at = created_at - 604800").run();
    expect((await make(who)).status).toBe(402);
  });
});

describe("the lows", () => {
  it("L3: an account with nothing to spend gets no look at a link and no upload", async () => {
    const who = await account();
    await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, -100, 'grant', ?1 || ':gone', 1)").bind(who.id).run();
    expect((await call("POST", "/api/jobs/estimate", LINK, { cookie: who.cookie })).status).toBe(402);
    expect((await call("POST", "/api/uploads", { name: "a.mp4", size: 1000, type: "video/mp4" }, { cookie: who.cookie })).status).toBe(402);
  });

  it("L2: what the AI was asked goes with the files", async () => {
    const who = await account();
    const job = (await read(await make(who))).jobId as string;
    await env.DB.prepare("UPDATE jobs SET source_json = json_set(source_json, '$.ai', json('{\"instruction\":\"cut my name\"}')), status = 'done', finished_at = 1 WHERE id = ?1").bind(job).run();
    await maintain(env);
    const row = await env.DB.prepare("SELECT source_json FROM jobs WHERE id = ?1").bind(job).first<{ source_json: string }>();
    expect(row!.source_json).not.toContain("cut my name");
  });
});

describe("the founder is told", () => {
  const ON: Env = { ...env, ALERT_EMAIL: "founder@example.com", STORAGE_ALERT_BYTES: "1000" };
  const subjects = () => outside.mails.filter((mail) => mail.to === "founder@example.com").map((mail) => mail.subject);

  it("M1: when jobs cost much more than they were quoted", async () => {
    const who = await account();
    await grant(who.id, 1000);
    const job = (await read(await make(who))).jobId as string;
    await event(job, spent(3));
    await event(job, { type: "done" });
    await watch(ON);
    expect(subjects().some((subject) => subject.includes("costing more than quoted"))).toBe(true);
  });

  it("L3: when uploads take much storage", async () => {
    const who = await account();
    await call("POST", "/api/uploads", { name: "a.mp4", size: 2000, type: "video/mp4" }, { cookie: who.cookie });
    await watch(ON);
    expect(subjects().some((subject) => subject.includes("storage"))).toBe(true);
  });
});
