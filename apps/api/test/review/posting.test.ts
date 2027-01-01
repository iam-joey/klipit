// Security review of posting (SECURITY-REVIEW-posting.md, M1): an account's "posts of a day" are counted from the rows of
// its list, and removing a row, disconnecting, or a failure after the upload empties the count. YouTube's uploads are one
// quota for all users together, so one person can use up everybody's.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import type { Env } from "../../src/env";
import { postDue } from "../../src/posting/worker";
import { account, call, fakeOutside, outside, read, type Account } from "../helpers";
import { makePlatforms } from "../platforms";

const ON: Partial<Env> = {
  YOUTUBE_POST_ENABLED: "true",
  YOUTUBE_CLIENT_ID: "yt-client",
  YOUTUBE_CLIENT_SECRET: "yt-client-secret",
  POSTING_TOKEN_KEY: "test-posting-key-0123456789abcdef",
};
const A_DAY = 10;

let platforms = makePlatforms();

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  platforms = makePlatforms();
  outside.platforms = platforms.handle;
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM social_posts", "DELETE FROM social_accounts", "DELETE FROM alerts"].map((sql) => env.DB.prepare(sql)));
});

const ask = (who: Account, method: string, path: string, body?: unknown) => call(method, path, body, { cookie: who.cookie, ip: who.ip, env: ON });
const run = () => postDue({ ...env, ...ON });
const due = () => env.DB.prepare("UPDATE social_posts SET next_at = 0, lease_until = 0").run();

async function connected(who: Account): Promise<string> {
  const { url } = await read(await ask(who, "POST", "/api/social/youtube/connect"));
  await ask(who, "GET", `/api/social/youtube/callback?code=the-code&state=${new URL(url).searchParams.get("state")}`);
  return (await read(await ask(who, "GET", "/api/social"))).accounts[0].id;
}

async function post(who: Account, accountId: string): Promise<{ status: number; id: string }> {
  const jobId = `job-${crypto.randomUUID()}`;
  const key = `u/${who.id}/j/${jobId}/clips/1.mp4`;
  await env.FILES.put(key, new Uint8Array(100));
  await env.DB.batch([
    env.DB.prepare(
      `INSERT INTO jobs (id, user_id, kind, source_json, options_json, status, lane, created_at, updated_at, finished_at, estimate_credits, estimate_seconds)
       VALUES (?1, ?2, 'clips', '{"type":"upload"}', '{}', 'done', 0, unixepoch(), unixepoch(), unixepoch(), 1, 60)`,
    ).bind(jobId, who.id),
    env.DB.prepare("INSERT INTO clips (job_id, user_id, n, title, seconds, video_key, thumb_key) VALUES (?1, ?2, 1, 'A clip', 45, ?3, ?3)").bind(jobId, who.id, key),
  ]);
  const response = await ask(who, "POST", "/api/posts", { jobId, clip: 1, accountId, title: "A title", text: "", hashtags: "", privacy: "public", madeForKids: false });
  return { status: response.status, id: (await read(response)).id };
}

/** The account's whole day, really uploaded. */
async function aDayOfUploads(who: Account, accountId: string): Promise<string[]> {
  const ids: string[] = [];
  for (let at = 0; at < A_DAY; at++) ids.push((await post(who, accountId)).id);
  await run();
  await due();
  await run();
  expect(platforms.calls("PUT www.googleapis.com/upload")).toHaveLength(A_DAY);
  return ids;
}

describe("the day's uploads of an account stay counted", () => {
  it("after a posted one is removed from the list", async () => {
    const who = await account();
    const id = await connected(who);
    const ids = await aDayOfUploads(who, id);
    expect((await ask(who, "DELETE", `/api/posts/${ids[0]}`)).status).toBe(200);
    expect((await post(who, id)).status).toBe(429);
  });

  it("after the account is disconnected and connected again", async () => {
    const who = await account();
    const id = await connected(who);
    await aDayOfUploads(who, id);
    expect((await ask(who, "DELETE", `/api/social/accounts/${id}`)).status).toBe(200);
    expect((await post(who, await connected(who))).status).toBe(429);
  });

  it("when YouTube took them and then rejected them", async () => {
    const who = await account();
    const id = await connected(who);
    platforms.youtube.upload = "rejected";
    await aDayOfUploads(who, id);
    expect((await post(who, id)).status).toBe(429);
  });
});

// Re-check of 0c9cbf0: `uploadLimitExceeded` is a 400 for the channel's own limit (the person's doing, not the project's).
// Google charges every request, invalid ones too, so a start refused for it has to stay counted.
describe("a start the person can have refused at will stays counted", () => {
  it("when the channel is at its own upload limit and the post is made again and again", async () => {
    const who = await account();
    const id = await connected(who);
    const starts = "POST www.googleapis.com/upload";
    for (let at = 0; at < A_DAY + 2; at++) {
      platforms.next(starts, () => Response.json({ error: { code: 400, errors: [{ reason: "uploadLimitExceeded" }] } }, { status: 400 }));
      const made = await post(who, id);
      if (made.status !== 201) break;
      await run();
      expect((await ask(who, "DELETE", `/api/posts/${made.id}`)).status).toBe(200);
    }
    expect(platforms.calls(starts).length).toBeLessThanOrEqual(A_DAY);
  });
});
