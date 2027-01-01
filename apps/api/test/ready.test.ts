import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { mailsToday } from "../src/email";
import { hmacHex, sha256Hex } from "../src/crypto";
import type { Env } from "../src/env";
import { sendReadyMails, unsubscribeToken } from "../src/ready";
import { account, call, fakeOutside, outside, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["clips", "job_events", "jobs", "probes", "rate_events"].map((table) => env.DB.prepare(`DELETE FROM ${table}`)));
});

const LINK = { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ", durationSeconds: 1800 }, options: { contentType: "auto", language: "auto", maxClips: 5 } };

async function create(who: Account): Promise<string> {
  const response = await call("POST", "/api/jobs", LINK, { cookie: who.cookie });
  expect(response.status).toBe(200);
  return (await read(response)).jobId;
}

async function send(jobId: string, event: object): Promise<void> {
  const body = JSON.stringify({ jobId, ts: Math.floor(Date.now() / 1000), ...event });
  const headers = { "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, body) };
  expect((await call("POST", `/internal/jobs/${jobId}/events`, body, { headers })).status).toBe(200);
}

const clip = (seq: number, n: number) => ({ seq, type: "clip_ready", step: "render", clip: { n, title: `Clip ${n}`, seconds: 30 } });

/** A finished job of `clips` clips (or a failed one) that was asked for `took` seconds before its end, which was `ago` seconds ago. */
async function finished(who: Account, { clips = 2, failed = false, took = 600, ago = 100 } = {}): Promise<string> {
  const id = await create(who);
  for (let n = 1; n <= clips; n++) await send(id, clip(n, n));
  await send(id, failed ? { seq: 90, type: "failed", error: { code: "no_speech" } } : { seq: 90, type: "done" });
  await env.DB.prepare("UPDATE jobs SET finished_at = finished_at - ?2, created_at = finished_at - ?2 - ?3 WHERE id = ?1").bind(id, ago, took).run();
  return id;
}

const look = (who: Account, id: string, query = "") => call("GET", `/api/jobs/${id}${query}`, undefined, { cookie: who.cookie });
const run = (over: Partial<Env> = {}) => sendReadyMails({ ...env, ...over });
const ready = () => outside.mails.filter((mail) => !mail.subject.includes("Confirm"));

describe("the email that says a video is ready", () => {
  it("goes once, with the number of clips, a link to them and a way to stop", async () => {
    const who = await account();
    const id = await finished(who);
    await run();
    await run();
    const [mail, ...more] = ready();
    expect(more).toEqual([]);
    expect(mail).toMatchObject({ to: who.email, subject: "Your clips are ready (2)" });
    expect(mail!.text).toContain(`https://app.test/jobs/${id}`);
    expect(mail!.text).toContain(`https://app.test/unsubscribe#token=${await unsubscribeToken(env, who.id)}`);
    // Nothing of the video, and nothing loaded from anywhere.
    expect(mail!.text).not.toContain("Clip 1");
    expect(mail!.html).not.toMatch(/<img|\bsrc=/);
  });

  it("says a video could not be made, and that the credits are back", async () => {
    const who = await account();
    await finished(who, { clips: 0, failed: true });
    await run();
    expect(ready().map((mail) => mail.subject)).toEqual(["Your clips could not be made"]);
    expect(ready()[0]!.text).toMatch(/\d+ credits are back in your account\./);
  });

  it.each([
    ["the job took no time", { took: 90 }],
    ["it has only just ended", { ago: 30 }],
    ["it ended more than a day ago", { ago: 25 * 60 * 60 }],
  ])("waits or stays silent when %s", async (_, options) => {
    await finished(await account(), options);
    await run();
    expect(ready()).toEqual([]);
  });

  it("is not sent to somebody whose page has shown the end", async () => {
    const who = await account();
    const id = await finished(who);
    await look(who, id);
    await run();
    expect(ready()).toEqual([]);
  });

  it("is sent when the page was last asked before the end, or by a tab that says it is away", async () => {
    const who = await account();
    const left = await finished(who);
    await env.DB.prepare("UPDATE jobs SET seen_at = finished_at - 30 WHERE id = ?1").bind(left).run();
    const away = await finished(who);
    await look(who, away, "?away=1");
    await run();
    expect(ready()).toHaveLength(2);
  });

  it("is not sent to somebody who has switched it off, on the account page or by its link without signing in", async () => {
    const who = await account();
    const me = async () => read(await call("GET", "/api/me", undefined, { cookie: who.cookie }));
    expect(await me()).toMatchObject({ emailReady: true });
    expect((await call("PATCH", "/api/me", { emailReady: "no" }, { cookie: who.cookie })).status).toBe(400);
    expect((await call("PATCH", "/api/me", { emailReady: false }, { cookie: who.cookie })).status).toBe(200);
    expect(await me()).toMatchObject({ emailReady: false });
    await finished(who);
    await run();
    expect(ready()).toEqual([]);

    await call("PATCH", "/api/me", { emailReady: true }, { cookie: who.cookie });
    const other = await account();
    const token = await unsubscribeToken(env, who.id);
    const forged = `${other.id}.${token.split(".")[1]}`;
    for (const bad of ["", "x", forged, `${who.id}.${"0".repeat(64)}`]) expect((await call("POST", "/api/unsubscribe", { token: bad })).status, bad).toBe(400);
    expect((await call("POST", "/api/unsubscribe", { token })).status).toBe(200);
    expect(await me()).toMatchObject({ emailReady: false });
    expect(await read(await call("GET", "/api/me", undefined, { cookie: other.cookie }))).toMatchObject({ emailReady: true });
  });

  it("leaves the last of the day's emails to sign-ups and passwords", async () => {
    await finished(await account());
    // The account's own confirmation is the one email so far.
    await run({ MAIL_DAILY_CAP: "1" });
    expect(ready()).toEqual([]);
    await run();
    expect(ready()).toHaveLength(1);
  });

  it("goes to one account only so often", async () => {
    const who = await account();
    await finished(who);
    for (let n = 0; n < 20; n++) await env.DB.prepare("INSERT INTO rate_events (key, at) VALUES (?1, unixepoch())").bind(await sha256Hex(`mail:ready:${who.id}`)).run();
    await run();
    expect(ready()).toEqual([]);
  });

  it("is tried once: a provider that refuses it is not asked again", async () => {
    await finished(await account());
    outside.resendStatus = 403;
    await expect(run()).rejects.toThrow("Resend answered 403");
    outside.resendStatus = 200;
    await run();
    expect(ready()).toEqual([]);
  });

  it("goes later when the provider was only busy or down, and is not counted meanwhile", async () => {
    await finished(await account());
    await finished(await account());
    const counted = () => mailsToday({ ...env });
    const before = await counted();
    for (const status of [429, 500]) {
      outside.resendStatus = status;
      // The rest wait too: one refusal, not one each.
      await expect(run()).rejects.toThrow(`Resend answered ${status}`);
      expect(await counted()).toBe(before);
    }
    outside.resendStatus = 200;
    await run();
    expect(ready()).toHaveLength(2);
    expect(await counted()).toBe(before + 2);
  });
});
