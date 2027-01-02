// SECURITY-REVIEW-broll2.md. Each test states what must hold; one that fails does so until the finding is fixed.
import { env } from "cloudflare:workers";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { sweepBroll } from "../src/broll";
import { account, call, fakeOutside, outside, read, type Account, type Options } from "./helpers";
import { mp4 } from "./mp4";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM gallery", "DELETE FROM stock_searches"].map((sql) => env.DB.prepare(sql)));
});
afterEach(() => vi.useRealTimers());

const as = (who: Account): Options => ({ cookie: who.cookie, env: { PIXABAY_KEY: "pixabay-test-key" } });
const incoming = (who: Account, asset: string) => `u/${who.id}/broll/incoming-${asset}`;
const plan = async (who: Account, bytes: Uint8Array) =>
  read(await call("POST", "/api/broll/upload", { type: "video/mp4", size: bytes.length }, as(who)));

describe("b-roll: what one account can do to the others", () => {
  it("L1: a full gallery does not stop anyone adding stock footage", async () => {
    await env.DB.prepare(
      `INSERT INTO gallery (hash, source, source_id, licence, page, author, words, bytes, width, height, duration, fps, created_at)
       VALUES (?1, 'pixabay', 1, 'x', '', '', 'filler', ?2, 1080, 1920, 6, 30, unixepoch())`,
    )
      .bind("0".repeat(64), 200 * 1024 ** 3)
      .run();
    const video = mp4();
    const hit = {
      id: 7,
      pageURL: "https://pixabay.com/videos/id-7/",
      user: "Bo",
      tags: "lion",
      duration: 8,
      videos: { large: { url: "https://cdn.pixabay.com/video/7_large.mp4", width: 1080, height: 1920, size: 5000 } },
    };
    outside.stock = (request) =>
      new URL(request.url).host === "pixabay.com"
        ? Response.json({ hits: [hit] })
        : new Response(video, { headers: { "content-type": "video/mp4", "content-length": String(video.length) } });
    const who = await account();
    await call("GET", "/api/broll/search?q=lion", undefined, as(who));
    expect((await call("POST", "/api/broll/clips", { source: "pixabay", id: 7, q: "lion" }, as(who))).status).toBe(200);
  });
});

describe("b-roll: storage an account holds", () => {
  it("L2: what is sent to an upload link after it was used is deleted", async () => {
    const who = await account();
    const bytes = mp4();
    // Completed, then the same link (good for 15 minutes) is used again.
    const first = await plan(who, bytes);
    await env.FILES.put(incoming(who, first.asset), bytes);
    expect((await call("POST", `/api/broll/upload/${first.asset}/complete`, {}, as(who))).status).toBe(200);
    await env.FILES.put(incoming(who, first.asset), bytes);
    // Removed before it arrived, then sent: this also gives the room back at once.
    const second = await plan(who, bytes);
    expect((await call("DELETE", `/api/broll/clips/${second.asset}`, undefined, as(who))).status).toBe(200);
    await env.FILES.put(incoming(who, second.asset), bytes);

    vi.useFakeTimers({ toFake: ["Date"], now: Date.now() + 3 * 24 * 60 * 60 * 1000 });
    await sweepBroll(env);
    const left = (await env.FILES.list({ prefix: `u/${who.id}/broll/incoming-` })).objects.map((object) => object.key);
    expect(left).toEqual([]);
  });

  it("L3: requests made together do not pass the limit of videos one account keeps", async () => {
    const who = await account();
    await env.DB.batch(
      Array.from({ length: 99 }, (_, n) =>
        env.DB.prepare("INSERT INTO broll_clips (user_id, asset, status, source, bytes, created_at) VALUES (?1, ?2, 'ready', 'upload', 1, unixepoch())").bind(who.id, `broll_up_fill${n}`),
      ),
    );
    await Promise.all(Array.from({ length: 8 }, () => call("POST", "/api/broll/upload", { type: "video/mp4", size: 1000 }, as(who))));
    const { n } = (await env.DB.prepare("SELECT COUNT(*) AS n FROM broll_clips WHERE user_id = ?1").bind(who.id).first<{ n: number }>())!;
    expect(n).toBeLessThanOrEqual(100);
  });
});

describe("b-roll: footage of a one-shot edit taken into the library", () => {
  it("is not taken past the limit by requests made together", async () => {
    const who = await account();
    const hashes = Array.from({ length: 8 }, (_, n) => `${who.id.slice(0, 8)}${n}`.padEnd(64, "a"));
    const row = "INSERT INTO broll_clips (user_id, asset, status, source, bytes, width, height, duration, fps, created_at, unlisted) VALUES (?1, ?2, 'ready', 'pexels', 1, 1080, 1920, 5, 30, unixepoch(), ?3)";
    await env.DB.batch([
      ...Array.from({ length: 99 }, (_, n) => env.DB.prepare(row).bind(who.id, `broll_pexels_${9000 + n}`, 0)),
      ...hashes.map((hash, n) => env.DB.prepare(row).bind(who.id, `broll_pexels_${8000 + n}`, 1)),
      ...hashes.map((hash, n) =>
        env.DB.prepare(
          "INSERT INTO gallery (hash, source, source_id, licence, page, author, words, bytes, width, height, duration, fps, created_at) VALUES (?1, 'pexels', ?2, 'Pexels License', '', '', 'lion', 1, 1080, 1920, 5, 30, unixepoch())",
        ).bind(hash, 8000 + n),
      ),
    ]);
    const answers = await Promise.all(hashes.map((hash) => call("POST", "/api/broll/clips", { hash }, as(who))));
    expect(answers.map((answer) => answer.status).sort()).toEqual([200, 409, 409, 409, 409, 409, 409, 409]);
    const { n } = (await env.DB.prepare("SELECT COUNT(*) AS n FROM broll_clips WHERE user_id = ?1 AND unlisted = 0").bind(who.id).first<{ n: number }>())!;
    expect(n).toBe(100);
  });
});

describe("b-roll: uploads that are not videos", () => {
  it("an MP4 with an empty or lying `moov` is refused, not an error of ours", async () => {
    const who = await account();
    const box = (type: string, size: number) => [0, 0, 0, size, ...new TextEncoder().encode(type)];
    const empty = new Uint8Array([...box("ftyp", 8), ...box("moov", 8)]);
    const huge = new Uint8Array([...box("ftyp", 8), 0, 0, 0, 1, ...new TextEncoder().encode("moov"), 255, 255, 255, 255, 255, 255, 255, 255]);
    for (const bytes of [empty, huge]) {
      const sent = await plan(who, bytes);
      await env.FILES.put(incoming(who, sent.asset), bytes);
      expect((await call("POST", `/api/broll/upload/${sent.asset}/complete`, {}, as(who))).status).toBe(400);
    }
    expect((await env.FILES.list({ prefix: `u/${who.id}/` })).objects).toEqual([]);
  });
});
