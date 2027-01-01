// A video from a typed idea (docs/phase3-faceless.md): the script job, the video job and their money. The engine is a
// fake: it "wrote" the script below into the bucket, and its events are signed here.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { hmacHex } from "../src/crypto";
import type { Env } from "../src/env";
import { account, call, fakeOutside, grant, outside, read, type Account, type Options } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM jobs WHERE status <> 'done' AND id NOT IN (SELECT job_id FROM clips)"].map((sql) => env.DB.prepare(sql)));
});

const DRAFT = {
  title: "Hanuman and the sun",
  lines: [
    { text: "Ek din chhote Hanuman ko bhookh lagi.", say: "एक दिन छोटे हनुमान को भूख लगी।", picture: "a small monkey child looking up at the sky, comic drawing" },
    { text: "Unhone sooraj ko aam samajh liya.", say: "उन्होंने सूरज को आम समझ लिया।", picture: "a glowing sun that looks like a mango" },
    { text: "Aur chhalaang laga di!", say: "और छलांग लगा दी!", picture: "a monkey child leaping into the clouds" },
  ],
};

const as = (who: Account, more: Partial<Env> = {}): Options => ({ cookie: who.cookie, env: more });

async function person(credits = 1000): Promise<Account> {
  const who = await account();
  await grant(who.id, credits);
  return who;
}

let seq = 0;
async function event(job: string, body: object): Promise<Response> {
  const text = JSON.stringify({ jobId: job, ts: Math.floor(Date.now() / 1000), seq: ++seq, ...body });
  return call("POST", `/internal/jobs/${job}/events`, text, { headers: { origin: "", "x-clipkit-signature": await hmacHex(env.ENGINE_EVENTS_SECRET, text) } });
}

/** Every new account has these already; `free` leaves them out, and a negative grant takes them back. */
const WELCOME = 100;
const free = async (who: Account) => {
  const { balance, held } = await read(await call("GET", "/api/credits", undefined, as(who)));
  return (balance as number) - (held as number) - WELCOME;
};
const count = async (sql: string, ...values: unknown[]) => (await env.DB.prepare(sql).bind(...values).first<{ n: number }>())!.n;
const usage = (costUsd: number, kind = "ai") => [{ kind, provider: "test", units: 1, costUsd }];

const ask = (who: Account, more: object = {}, options: Partial<Env> = {}) =>
  call("POST", "/api/faceless/scripts", { idea: "a short story about Hanuman", language: "hinglish", seconds: 30, ...more }, as(who, options));
const look = async (who: Account, jobId: string) => read(await call("GET", `/api/faceless/scripts/${jobId}`, undefined, as(who)));
const make = (who: Account, scriptJobId: string, lines: unknown = DRAFT.lines.map(({ text, picture }) => ({ text, picture }))) =>
  call("POST", "/api/faceless/videos", { scriptJobId, lines }, as(who));

/** A script the engine has written: `script` is what it put in the bucket; null puts nothing there. */
async function drafted(who: Account, script: unknown = DRAFT, more: object = {}): Promise<string> {
  const response = await ask(who, more);
  expect(response.status).toBe(200);
  const jobId = (await read(response)).jobId as string;
  if (script) await env.FILES.put(`u/${who.id}/j/${jobId}/script.json`, JSON.stringify(script));
  await event(jobId, { type: "step_started", step: "script" });
  await event(jobId, { type: "step_done", step: "script", usage: usage(0.015) });
  expect((await event(jobId, { type: "done" })).status).toBe(200);
  return jobId;
}

describe("the switch and the quote", () => {
  it("answers nothing while FACELESS_ENABLED is not true, and only to someone signed in", async () => {
    const who = await person();
    const off = { FACELESS_ENABLED: "false" };
    for (const response of [
      await call("GET", "/api/faceless", undefined, as(who, off)),
      await ask(who, {}, off),
      await call("GET", `/api/faceless/scripts/${"0".repeat(32)}`, undefined, as(who, off)),
      await call("POST", "/api/faceless/videos", { scriptJobId: "0".repeat(32), lines: [] }, as(who, off)),
    ]) {
      const answer = await read(response);
      expect([response.status, answer.code]).toEqual([503, "not_yet"]);
    }
    expect((await call("GET", "/api/faceless", undefined, { env: off })).status).toBe(401);
    expect((await read(await call("GET", "/api/me", undefined, as(who, off)))).faceless).toBe(false);
    expect((await read(await call("GET", "/api/me", undefined, as(who)))).faceless).toBe(true);
  });

  it("prices each length by the most it may cost, times the margin", async () => {
    const who = await person();
    const quoted = await read(await call("GET", "/api/faceless", undefined, as(who)));
    expect(quoted).toEqual({
      languages: ["en", "hi", "hinglish"],
      scriptCredits: 9,
      lengths: [
        { seconds: 30, credits: 36, maxLines: 8, maxWords: 85 },
        { seconds: 45, credits: 45, maxLines: 12, maxWords: 125 },
        { seconds: 60, credits: 51, maxLines: 15, maxWords: 170 },
      ],
    });
  });
});

describe("the script", () => {
  it("is a held, capped job of the engine's, charged what it cost", async () => {
    const who = await person(100);
    const response = await ask(who);
    const { jobId, credits } = await read(response);
    expect(credits).toBe(9);
    expect(await free(who)).toBe(91);
    expect(outside.started[0]!.body).toMatchObject({
      jobId,
      kind: "faceless_script",
      source: { type: "faceless" },
      maxSeconds: 30,
      maxUsd: 0.03,
      faceless: { idea: "a short story about Hanuman", language: "hinglish", seconds: 30, maxLines: 8, maxWords: 85 },
    });
    expect(await look(who, jobId)).toMatchObject({ status: "working", language: "hinglish", seconds: 30 });
    // Asked again while it works: the same job, nothing more held; another idea waits.
    expect(await read(await ask(who))).toEqual({ jobId, credits: 0 });
    expect((await ask(who, { idea: "another one" })).status).toBe(429);
    expect(await free(who)).toBe(91);

    // No clip can come of a script.
    expect((await event(jobId, { type: "clip_ready", step: "render", clip: { n: 1, title: "x", seconds: 1 } })).status).toBe(400);
    await env.FILES.put(`u/${who.id}/j/${jobId}/script.json`, JSON.stringify({ ...DRAFT, extra: "dropped" }));
    await event(jobId, { type: "step_done", step: "script", usage: usage(0.015) });
    await event(jobId, { type: "done" });
    // 0.015 dollars x 3, rounded up.
    expect(await free(who)).toBe(95);
    expect(await look(who, jobId)).toEqual({ jobId, status: "ready", language: "hinglish", seconds: 30, ...DRAFT });
    // It is not one of the person's videos, and nobody else's to read.
    expect((await read(await call("GET", "/api/jobs", undefined, as(who)))).jobs).toEqual([]);
    const other = await person();
    expect((await call("GET", `/api/faceless/scripts/${jobId}`, undefined, as(other))).status).toBe(404);
    expect((await make(other, jobId)).status).toBe(404);
  });

  it("refuses what is no idea, language or length, before anything is held", async () => {
    const who = await person();
    for (const more of [{ idea: "" }, { idea: "ab" }, { idea: "a".repeat(301) }, { idea: 7 }, { language: "fr" }, { seconds: 90 }, { seconds: "30" }]) {
      expect((await ask(who, more)).status).toBe(400);
    }
    expect(await count("SELECT COUNT(*) AS n FROM jobs WHERE user_id = ?1", who.id)).toBe(0);
    const poor = await person(5 - WELCOME);
    expect((await ask(poor)).status).toBe(402);
    expect(outside.started).toHaveLength(0);
  });

  it("fails when the engine's script is none, too long or not there", async () => {
    for (const script of [null, { title: "t", lines: DRAFT.lines.slice(0, 2) }, { title: "t", lines: Array(9).fill(DRAFT.lines[0]) }, { lines: DRAFT.lines },
      { title: "t", lines: DRAFT.lines.map((line) => ({ ...line, text: "word ".repeat(30) })) }]) {
      const who = await person(100);
      const jobId = await drafted(who, script);
      expect(await look(who, jobId)).toMatchObject({ status: "failed", error: { code: "bad_reply" } });
      expect((await make(who, jobId)).status).toBe(409);
      // The model was paid for, so the person pays that much, as for an AI edit.
      expect(await free(who)).toBe(95);
    }
  });

  it("says why an idea was not taken", async () => {
    const who = await person(100);
    const { jobId } = await read(await ask(who));
    await event(jobId, { type: "failed", step: "script", error: { code: "not_allowed" }, usage: usage(0.001) });
    expect(await look(who, jobId)).toMatchObject({ status: "failed", error: { code: "not_allowed", message: "We cannot make a video from that." } });
    expect(await free(who)).toBe(99);
  });
});

describe("the video", () => {
  it("is made of the approved script, and charged what it cost, never more than its price", async () => {
    const who = await person(100);
    const script = await drafted(who);
    expect(await free(who)).toBe(95);
    outside.started.length = 0;

    // One line changed: what the voice was to read for it goes, the others keep theirs.
    const lines = [
      { text: DRAFT.lines[0]!.text, picture: DRAFT.lines[0]!.picture },
      { text: "Usne sooraj ko laddoo samjha.", picture: "a sun that looks like a sweet", say: "something never shown" },
      { text: DRAFT.lines[2]!.text },
    ];
    const { jobId, credits } = await read(await make(who, script, lines));
    expect(credits).toBe(36);
    expect(await free(who)).toBe(59);
    expect(await (await env.FILES.get(`u/${who.id}/j/${jobId}/script.json`))!.json()).toEqual({
      title: DRAFT.title,
      lines: [DRAFT.lines[0], { text: lines[1]!.text, picture: lines[1]!.picture }, { text: DRAFT.lines[2]!.text, say: DRAFT.lines[2]!.say }],
    });
    expect(outside.started[0]!.body).toMatchObject({
      kind: "faceless",
      source: { type: "faceless" },
      maxSeconds: 38,
      maxUsd: 0.12,
      faceless: { language: "hinglish", seconds: 30, maxLines: 8, maxWords: 85, scriptKey: `u/${who.id}/j/${jobId}/script.json` },
    });
    expect(outside.started[0]!.body).not.toHaveProperty("faceless.idea");

    // Clicked twice: the same video. Anything else waits.
    expect(await read(await make(who, script, lines))).toEqual({ jobId, credits: 0 });
    expect((await make(who, script)).status).toBe(429);
    expect(await free(who)).toBe(59);

    expect((await event(jobId, { type: "clip_ready", step: "render", clip: { n: 2, title: "x", seconds: 30 } })).status).toBe(400);
    await event(jobId, { type: "step_done", step: "voice", usage: usage(0.025, "gpu") });
    await event(jobId, { type: "step_done", step: "pictures", usage: usage(0.02, "image") });
    await event(jobId, { type: "clip_ready", step: "render", clip: { n: 1, title: DRAFT.title, seconds: 31 }, usage: usage(0.012, "compute") });
    await event(jobId, { type: "done" });
    // 0.057 dollars x 3, rounded up: 18 of the 36 held.
    expect(await free(who)).toBe(77);

    const job = await read(await call("GET", `/api/jobs/${jobId}`, undefined, as(who)));
    expect(job).toMatchObject({ kind: "faceless", status: "done", title: DRAFT.title, editable: false });
    expect(job.steps.map((step: { name: string }) => step.name)).toEqual(["voice", "pictures", "render"]);
    expect(job.clips[0].downloadUrl).toContain("my-video.mp4");
    expect((await read(await call("GET", "/api/jobs", undefined, as(who)))).jobs.map((listed: { jobId: string }) => listed.jobId)).toEqual([jobId]);
  });

  it("costs no more than its price whatever the engine reports, and nothing when it makes no video", async () => {
    const who = await person(200);
    const script = await drafted(who);
    const dear = (await read(await make(who, script))).jobId as string;
    await event(dear, { type: "clip_ready", step: "render", clip: { n: 1, title: "t", seconds: 30 }, usage: usage(5, "image") });
    await event(dear, { type: "done" });
    expect(await free(who)).toBe(200 - 5 - 36);

    const none = (await read(await make(who, script))).jobId as string;
    await event(none, { type: "step_done", step: "pictures", usage: usage(0.05, "image") });
    await event(none, { type: "done" });
    expect((await read(await call("GET", `/api/jobs/${none}`, undefined, as(who)))).status).toBe("failed");
    expect(await free(who)).toBe(200 - 5 - 36);

    const cancelled = (await read(await make(who, script))).jobId as string;
    expect((await call("DELETE", `/api/jobs/${cancelled}`, undefined, as(who))).status).toBe(200);
    expect(await free(who)).toBe(200 - 5 - 36);
  });

  it("refuses lines outside the limits, before anything is held", async () => {
    const who = await person(100);
    const script = await drafted(who);
    const line = { text: "Ek line." };
    for (const lines of [
      undefined,
      "Ek line.",
      [line, line],
      Array(9).fill(line),
      [line, line, { text: "" }],
      [line, line, { text: "a".repeat(201) }],
      [line, line, { text: "ok", picture: "p".repeat(401) }],
      [line, line, { text: "ok", picture: 4 }],
      [line, line, { text: "word ".repeat(84) }],
    ]) {
      expect((await call("POST", "/api/faceless/videos", { scriptJobId: script, lines }, as(who))).status).toBe(400);
    }
    expect((await make(who, "not an id")).status).toBe(400);
    expect(await free(who)).toBe(95);
    expect(await count("SELECT COUNT(*) AS n FROM jobs WHERE user_id = ?1 AND kind = 'faceless'", who.id)).toBe(0);
  });

  it("stops at the daily cost cap, and leaves no file when the credits do not pay for it", async () => {
    const who = await person(30 - WELCOME);
    const script = await drafted(who);
    const short = await make(who, script);
    expect(short.status).toBe(402);
    expect((await env.FILES.list({ prefix: `u/${who.id}/j/` })).objects.map((object) => object.key)).toEqual([`u/${who.id}/j/${script}/script.json`]);

    const rich = await person();
    const other = await drafted(rich);
    const capped = await call("POST", "/api/faceless/videos", { scriptJobId: other, lines: DRAFT.lines }, as(rich, { USER_DAILY_COST_CAP_USD: "0.01" }));
    expect(capped.status).toBe(429);
  });
});
