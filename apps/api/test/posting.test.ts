import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { unseal } from "../src/crypto";
import type { Env } from "../src/env";
import { maintain } from "../src/maintenance";
import { postDue } from "../src/posting/worker";
import { account, call, fakeOutside, outside, read, type Account } from "./helpers";
import { LONG_ID, makePlatforms } from "./platforms";

const KEY = "test-posting-key-0123456789abcdef";
const ON: Partial<Env> = {
  YOUTUBE_POST_ENABLED: "true",
  TIKTOK_POST_ENABLED: "true",
  FACEBOOK_POST_ENABLED: "true",
  YOUTUBE_CLIENT_ID: "yt-client",
  YOUTUBE_CLIENT_SECRET: "yt-client-secret",
  TIKTOK_CLIENT_KEY: "tt-client",
  TIKTOK_CLIENT_SECRET: "tt-client-secret",
  FACEBOOK_APP_ID: "fb-app",
  FACEBOOK_APP_SECRET: "fb-app-secret",
  POSTING_TOKEN_KEY: KEY,
};

let platforms = makePlatforms();

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  platforms = makePlatforms();
  outside.platforms = platforms.handle;
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM social_posts", "DELETE FROM social_accounts", "DELETE FROM alerts"].map((sql) => env.DB.prepare(sql)));
});

const ask = (who: Account | null, method: string, path: string, body?: unknown, extra: Partial<Env> = {}) =>
  call(method, path, body, { cookie: who?.cookie, ip: who?.ip, env: { ...ON, ...extra } });

const run = () => postDue({ ...env, ...ON });
/** As if the waits had passed. */
const due = () => env.DB.prepare("UPDATE social_posts SET next_at = 0, lease_until = 0").run();

/** A login as the browser would do it: begin, then the platform sends the person back with a code. */
async function connect(who: Account, platform: string, extra: Partial<Env> = {}) {
  const begun = await read(await ask(who, "POST", `/api/social/${platform}/connect`, undefined, extra));
  const url = new URL(begun.url);
  const back = await ask(who, "GET", `/api/social/${platform}/callback?code=the-code&state=${url.searchParams.get("state")}`, undefined, extra);
  expect(back.status).toBe(302);
  return { url, result: new URL(back.headers.get("location")!).searchParams.get("social") };
}

async function connected(who: Account, platform: string): Promise<string> {
  expect((await connect(who, platform)).result).toBe("connected");
  const { accounts } = await read(await ask(who, "GET", "/api/social"));
  return accounts.find((one: { platform: string }) => one.platform === platform).id;
}

/** A finished job of theirs with one clip, its video and its cover in storage. */
async function clip(who: Account, over: { seconds?: number; bytes?: number; kind?: string; auto?: object } = {}) {
  const jobId = `job-${crypto.randomUUID()}`;
  const video = new Uint8Array(over.bytes ?? 1000).map((_, at) => at % 251);
  const key = `u/${who.id}/j/${jobId}/clips/1.mp4`;
  await env.FILES.put(key, video);
  await env.FILES.put(key.replace("mp4", "jpg"), "jpeg");
  await env.DB.batch([
    env.DB.prepare(
      `INSERT INTO jobs (id, user_id, kind, source_json, options_json, status, lane, created_at, updated_at, finished_at, estimate_credits, estimate_seconds)
       VALUES (?1, ?2, ?3, ?4, '{}', 'done', 0, unixepoch(), unixepoch(), unixepoch(), 1, 60)`,
    ).bind(jobId, who.id, over.kind ?? "clips", JSON.stringify({ type: "upload", auto: over.auto })),
    env.DB.prepare("INSERT INTO clips (job_id, user_id, n, title, seconds, video_key, thumb_key) VALUES (?1, ?2, 1, 'A clip', ?3, ?4, ?5)").bind(jobId, who.id, over.seconds ?? 45, key, key.replace("mp4", "jpg")),
  ]);
  return { jobId, clip: 1, video };
}

const words = { title: "Why sleep matters", text: "The part everybody skips.", hashtags: "#sleep health नींद" };
const forYouTube = { ...words, privacy: "public", madeForKids: false, cover: true };
const forTikTok = { ...words, privacy: "PUBLIC_TO_EVERYONE", comment: true, coverSecond: 3 };

async function post(who: Account, accountId: string, video: { jobId: string; clip: number }, body: object) {
  const response = await ask(who, "POST", "/api/posts", { jobId: video.jobId, clip: video.clip, accountId, ...body });
  return { status: response.status, body: await read(response) };
}

async function made(who: Account, accountId: string, body: object, over: Parameters<typeof clip>[1] = {}) {
  const video = await clip(who, over);
  const result = await post(who, accountId, video, body);
  expect(result.status, JSON.stringify(result.body)).toBe(201);
  return { ...video, id: result.body.id as string };
}

const stateOf = async (who: Account, id: string) => (await read(await ask(who, "GET", "/api/posts"))).posts.find((one: { id: string }) => one.id === id);

describe("switched off", () => {
  it("offers nothing and calls nobody", async () => {
    const who = await account();
    expect(await read(await call("GET", "/api/me", undefined, { cookie: who.cookie }))).toMatchObject({ posting: [] });
    for (const platform of ["youtube", "tiktok", "facebook"]) {
      const refused = await call("POST", `/api/social/${platform}/connect`, undefined, { cookie: who.cookie });
      expect([refused.status, (await read(refused)).code]).toEqual([503, "not_yet"]);
    }
    await postDue(env);
    expect(platforms.asked).toEqual([]);
  });

  it("stays off without the app's secret or a good token key", async () => {
    const who = await account();
    for (const without of [{ YOUTUBE_CLIENT_SECRET: "" }, { POSTING_TOKEN_KEY: "short" }]) {
      expect((await ask(who, "POST", "/api/social/youtube/connect", undefined, without)).status).toBe(503);
    }
    expect(await read(await ask(who, "GET", "/api/me"))).toMatchObject({ posting: ["youtube", "tiktok", "facebook"] });
    expect((await ask(who, "POST", "/api/social/instagram/connect")).status).toBe(404);
    expect((await ask(null, "POST", "/api/social/youtube/connect")).status).toBe(401);
  });
});

describe("connecting", () => {
  it("keeps the tokens sealed, asks for what it needs, and uses each state once", async () => {
    const who = await account();
    const { url, result } = await connect(who, "youtube");
    expect(result).toBe("connected");
    expect(url.origin + url.pathname).toBe("https://accounts.google.com/o/oauth2/v2/auth");
    expect(url.searchParams.get("redirect_uri")).toBe("https://api.test/api/social/youtube/callback");
    expect(url.searchParams.get("access_type")).toBe("offline");
    expect(url.searchParams.get("code_challenge_method")).toBe("S256");
    expect(platforms.calls("POST oauth2.googleapis.com/token")[0]!.fields).toMatchObject({ code: "the-code", client_secret: "yt-client-secret" });

    const row = await env.DB.prepare("SELECT * FROM social_accounts WHERE user_id = ?1").bind(who.id).first<Record<string, string>>();
    expect(row).toMatchObject({ platform: "youtube", name: "My Channel", external_id: "UCchannel" });
    expect(JSON.stringify(row)).not.toMatch(/yt-access|yt-refresh/);
    expect(JSON.parse((await unseal(KEY, `account:${row!.id}`, row!.sealed!))!)).toMatchObject({ access: "yt-access-1", refresh: "yt-refresh-1" });
    // Another row's name does not open it.
    expect(await unseal(KEY, "account:other", row!.sealed!)).toBeNull();
    expect(await read(await ask(who, "GET", "/api/social"))).toEqual({ platforms: ["youtube", "tiktok", "facebook"], accounts: [{ id: row!.id, platform: "youtube", name: "My Channel", reconnect: false }] });

    const again = await ask(who, "GET", `/api/social/youtube/callback?code=the-code&state=${url.searchParams.get("state")}`);
    expect(again.headers.get("location")).toBe("https://app.test/account?social=failed");
    // Connecting the same channel again renews it.
    await connect(who, "youtube");
    expect((await read(await ask(who, "GET", "/api/social"))).accounts).toHaveLength(1);
  });

  it("takes a state only from the person who began it", async () => {
    const mine = await account();
    const theirs = await account();
    const begun = await read(await ask(mine, "POST", "/api/social/youtube/connect"));
    const state = new URL(begun.url).searchParams.get("state");
    for (const [who, result] of [[theirs, "failed"], [null, "signin"]] as const) {
      const back = await ask(who, "GET", `/api/social/youtube/callback?code=c&state=${state}`);
      expect(back.headers.get("location")).toBe(`https://app.test/account?social=${result}`);
    }
    const refused = await ask(mine, "GET", `/api/social/youtube/callback?error=access_denied&state=${state}`);
    expect(refused.headers.get("location")).toBe("https://app.test/account?social=refused");
    expect(platforms.asked).toEqual([]);
  });

  it("says when a permission was left out, and keeps nothing", async () => {
    const who = await account();
    platforms.youtube.scope = "https://www.googleapis.com/auth/youtube.upload";
    expect((await connect(who, "youtube")).result).toBe("permission");
    expect((await read(await ask(who, "GET", "/api/social"))).accounts).toEqual([]);
  });

  it("keeps the Facebook Pages that may be posted to, by their own tokens", async () => {
    const who = await account();
    const { url, result } = await connect(who, "facebook");
    expect(result).toBe("connected");
    expect(url.searchParams.get("scope")).toBe("pages_show_list,pages_read_engagement,pages_manage_posts");
    expect((await read(await ask(who, "GET", "/api/social"))).accounts).toMatchObject([{ name: "Podcast Page", platform: "facebook" }]);
    expect(platforms.calls("/me/accounts")[0]!.query.get("appsecret_proof")).toMatch(/^[0-9a-f]{64}$/);
    const cover = await connect(who, "facebook", { FACEBOOK_COVER_ENABLED: "true" });
    expect(cover.url.searchParams.get("scope")).toContain("pages_manage_engagement");
  });

  it("disconnects: the tokens and posts go, the platform is told, and nobody else can", async () => {
    const who = await account();
    const other = await account();
    const id = await connected(who, "youtube");
    await made(who, id, forYouTube);
    for (const [method, path] of [["DELETE", `/api/social/accounts/${id}`], ["GET", `/api/social/accounts/${id}/options`]] as const) {
      expect((await ask(other, method, path)).status).toBe(404);
    }
    expect((await ask(who, "DELETE", `/api/social/accounts/${id}`)).status).toBe(200);
    expect(platforms.calls("/revoke")[0]!.fields).toEqual({ token: "yt-refresh-1" });
    expect(await read(await ask(who, "GET", "/api/posts"))).toEqual({ posts: [] });
    expect((await read(await ask(who, "GET", "/api/social"))).accounts).toEqual([]);
  });
});

describe("YouTube", () => {
  it("uploads with the person's words, waits for processing, sets the cover, and never twice", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const made_ = await made(who, id, forYouTube);

    await run();
    const begun = platforms.calls("POST www.googleapis.com/upload/youtube/v3/videos")[0]!;
    expect(begun.fields).toEqual({
      snippet: { title: "Why sleep matters", description: "The part everybody skips.\n\n#sleep #health #नींद", tags: ["sleep", "health", "नींद"], categoryId: "22" },
      status: { privacyStatus: "public", selfDeclaredMadeForKids: false, containsSyntheticMedia: false },
    });
    expect(begun.headers.get("x-upload-content-length")).toBe("1000");
    expect(platforms.files.youtube).toEqual(made_.video);
    expect(await stateOf(who, made_.id)).toMatchObject({ state: "processing", url: null });
    // Not asked again before its time.
    const before = platforms.asked.length;
    await run();
    expect(platforms.asked.length).toBe(before);

    await due();
    await run();
    expect(platforms.calls("/thumbnails/set")[0]!.query.get("videoId")).toBe("video-abc1");
    expect(await stateOf(who, made_.id)).toMatchObject({ state: "posted", url: "https://www.youtube.com/shorts/video-abc1", note: null });

    const twice = await post(who, id, made_, forYouTube);
    expect([twice.status, twice.body.code]).toEqual([409, "bad_input"]);
    expect(platforms.calls("PUT www.googleapis.com/upload")).toHaveLength(1);
  });

  it("asks where a broken upload stands, and does not send it again", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const one = await made(who, id, forYouTube);
    platforms.next("PUT www.googleapis.com/upload", () => {
      throw new Error("connection lost");
    });
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "sending", note: "YouTube could not be reached. Trying again." });
    await due();
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "processing" });
    expect(platforms.calls("POST www.googleapis.com/upload/youtube/v3/videos")).toHaveLength(1);
  });

  it("is unsure when the upload is lost at the very end, and the person decides", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const one = await made(who, id, forYouTube);
    platforms.next("PUT www.googleapis.com/upload", () => new Response("{}", { status: 503 }));
    await run();
    platforms.youtube.resume = 404;
    await due();
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "unsure", note: expect.stringContaining("Look on YouTube") });
    // Unsure counts as posted until the person says otherwise.
    expect((await post(who, id, one, forYouTube)).status).toBe(409);
    expect((await ask(who, "POST", `/api/posts/${one.id}/retry`)).status).toBe(409);
    expect((await ask(await account(), "POST", `/api/posts/${one.id}/answer`, { posted: false })).status).toBe(404);
    expect(await read(await ask(who, "POST", `/api/posts/${one.id}/answer`, { posted: false }))).toMatchObject({ state: "waiting" });
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "processing" });
  });

  it("checks what is asked for", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const video = await clip(who);
    const bad: [object, RegExp][] = [
      [{ title: "" }, /title/],
      [{ title: "x".repeat(101) }, /100/],
      [{ title: "a <b>" }, /< or >/],
      [{ text: "x".repeat(5001) }, /5000/],
      [{ hashtags: "#a-b" }, /hashtag/],
      [{ privacy: "friends" }, /who can see/],
      [{ madeForKids: undefined }, /kids/],
      [{ at: "yesterday" }, /time/],
      [{ at: new Date(Date.now() + 40 * 86400_000).toISOString() }, /30 days/],
      [{ coverSecond: 99 }, /cover/],
    ];
    for (const [change, message] of bad) {
      const refused = await post(who, id, video, { ...forYouTube, ...change });
      expect([refused.status, refused.body.message], JSON.stringify(change)).toEqual([400, expect.stringMatching(message)]);
    }
    const other = await account();
    expect((await post(who, id, await clip(other), forYouTube)).status).toBe(404);
    expect((await post(other, id, video, forYouTube)).status).toBe(404);
    expect(platforms.calls("/upload/")).toEqual([]);
  });

  it("waits for its time, can be taken back until then, and no account gets more than its day", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const later = await made(who, id, { ...forYouTube, at: new Date(Date.now() + 3600_000).toISOString() });
    await run();
    expect(platforms.calls("/upload/")).toEqual([]);
    expect((await ask(await account(), "DELETE", `/api/posts/${later.id}`)).status).toBe(404);
    expect((await ask(who, "DELETE", `/api/posts/${later.id}`)).status).toBe(200);
    for (let at = 0; at < 10; at++) await made(who, id, forYouTube);
    const over = await post(who, id, await clip(who), forYouTube);
    expect([over.status, over.body.code]).toEqual([429, "busy"]);
  });

  it("says an AI video is one", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    await made(who, id, forYouTube, { kind: "faceless" });
    await run();
    expect(platforms.calls("POST www.googleapis.com/upload")[0]!.fields.status.containsSyntheticMedia).toBe(true);
  });
});

describe("TikTok", () => {
  it("asks what the account allows, sends the file in chunks, and gives the link", async () => {
    const who = await account();
    const id = await connected(who, "tiktok");
    platforms.tiktok.commentOff = true;
    expect(await read(await ask(who, "GET", `/api/social/accounts/${id}/options`))).toMatchObject({ nickname: "Tik Person", privacy: ["PUBLIC_TO_EVERYONE", "SELF_ONLY"], commentOff: true, maxSeconds: 180 });

    const size = 25 * 1024 * 1024 + 7;
    const one = await made(who, id, forTikTok, { bytes: size });
    await run();
    expect(platforms.calls("/video/init/")[0]!.fields).toEqual({
      post_info: {
        title: "The part everybody skips.\n\n#sleep #health #नींद",
        privacy_level: "PUBLIC_TO_EVERYONE",
        disable_comment: true,
        disable_duet: true,
        disable_stitch: true,
        video_cover_timestamp_ms: 3000,
        brand_content_toggle: false,
        brand_organic_toggle: false,
        is_aigc: false,
      },
      source_info: { source: "FILE_UPLOAD", video_size: size, chunk_size: 10 * 1024 * 1024, total_chunk_count: 2 },
    });
    expect(platforms.calls("PUT open-upload").map((call_) => call_.headers.get("content-range"))).toEqual([
      `bytes 0-10485759/${size}`,
      `bytes 10485760-${size - 1}/${size}`,
    ]);
    expect(platforms.files.tiktok.length).toBe(size);
    expect(platforms.files.tiktok.subarray(size - 3)).toEqual(one.video.subarray(size - 3));

    await due();
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "posted", url: `https://www.tiktok.com/@tik.person/video/${LONG_ID}` });
  });

  it("checks the choices against the account", async () => {
    const who = await account();
    const id = await connected(who, "tiktok");
    const video = await clip(who, { seconds: 200 });
    expect((await post(who, id, video, forTikTok)).body.message).toMatch(/180 seconds/);
    const short = await clip(who);
    expect((await post(who, id, short, { ...forTikTok, privacy: "" })).body.message).toMatch(/who can see/);
    expect((await post(who, id, short, { ...forTikTok, privacy: "FOLLOWER_OF_CREATOR" })).status).toBe(400);
    expect((await post(who, id, short, { ...forTikTok, privacy: "SELF_ONLY", branded: true })).body.message).toMatch(/Branded/);
    expect(platforms.calls("/video/init/")).toEqual([]);
  });

  it("says why TikTok failed it, and tries again when asked", async () => {
    const who = await account();
    const id = await connected(who, "tiktok");
    const one = await made(who, id, forTikTok);
    platforms.tiktok.status = "FAILED";
    await run();
    await due();
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "failed", note: "TikTok could not post it (duration_check)." });
    expect(await read(await ask(who, "POST", `/api/posts/${one.id}/retry`))).toMatchObject({ state: "waiting" });
    await run();
    expect(platforms.calls("/video/init/")).toHaveLength(2);
  });

  it("does not send again when the answer to the last chunk is lost, and is unsure when TikTok says nothing", async () => {
    const who = await account();
    const id = await connected(who, "tiktok");
    const one = await made(who, id, forTikTok);
    platforms.next("PUT open-upload", () => {
      throw new Error("connection lost");
    });
    platforms.tiktok.status = "PROCESSING_UPLOAD";
    await run();
    await due();
    await run();
    expect(platforms.calls("/video/init/")).toHaveLength(1);
    expect(platforms.calls("PUT open-upload")).toHaveLength(1);
    expect(await stateOf(who, one.id)).toMatchObject({ state: "processing" });
    vi.useFakeTimers({ now: Date.now() + 3 * 3600_000, toFake: ["Date"] });
    try {
      await due();
      await run();
    } finally {
      vi.useRealTimers();
    }
    expect((await env.DB.prepare("SELECT state FROM social_posts WHERE id = ?1").bind(one.id).first())!.state).toBe("unsure");
  });

  it("is never failed by a refusal to say how it went", async () => {
    const who = await account();
    const id = await connected(who, "tiktok");
    const one = await made(who, id, forTikTok);
    await run();
    platforms.next("/status/fetch/", () => Response.json({ error: { code: "invalid_publish_id" } }, { status: 400 }));
    await due();
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "unsure" });
  });

  it("renews the login and keeps the new refresh token", async () => {
    const who = await account();
    const id = await connected(who, "tiktok");
    vi.useFakeTimers({ now: Date.now() + 2 * 86400_000, toFake: ["Date"] });
    try {
      // The session still holds; the access token does not.
      await env.DB.prepare("UPDATE sessions SET expires_at = expires_at + 864000").run();
      expect((await ask(who, "GET", `/api/social/accounts/${id}/options`)).status).toBe(200);
    } finally {
      vi.useRealTimers();
    }
    expect(platforms.calls("/oauth/token/").at(-1)!.fields).toMatchObject({ grant_type: "refresh_token", refresh_token: "tt-refresh-1" });
    const row = await env.DB.prepare("SELECT sealed FROM social_accounts WHERE id = ?1").bind(id).first<{ sealed: string }>();
    expect(JSON.parse((await unseal(KEY, `account:${id}`, row!.sealed))!)).toMatchObject({ access: "tt-access-2", refresh: "tt-refresh-2" });
  });
});

describe("Facebook", () => {
  it("uploads, asks to publish once, and sets the cover only when that is on", async () => {
    const who = await account();
    const id = await connected(who, "facebook");
    const one = await made(who, id, { ...words, cover: true });
    await run();
    const finish = platforms.calls("video_reels").at(-1)!;
    expect(finish.fields).toMatchObject({ upload_phase: "finish", video_id: "900", video_state: "PUBLISHED", title: "Why sleep matters", description: "The part everybody skips.\n\n#sleep #health #नींद", is_ai_generated: "false" });
    expect(platforms.calls("rupload")[0]!.headers.get("authorization")).toBe("OAuth fb-page-111");
    expect(platforms.files.facebook).toEqual(one.video);
    await due();
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "posted", url: "https://www.facebook.com/reel/900" });
    expect(platforms.calls("/thumbnails")).toEqual([]);
  });

  it("looks up a lost answer to publish instead of asking again", async () => {
    const who = await account();
    const id = await connected(who, "facebook");
    const one = await made(who, id, words);
    let finishes = 0;
    const handle = platforms.handle;
    outside.platforms = async (request) => {
      const response = await handle(request);
      if (platforms.asked.at(-1)!.fields.upload_phase === "finish" && !finishes++) throw new Error("connection lost");
      return response;
    };
    await run();
    await due();
    await run();
    expect(finishes).toBe(1);
    expect(await stateOf(who, one.id)).toMatchObject({ state: "posted" });
  });

  it("refuses what a Reel cannot be", async () => {
    const who = await account();
    const id = await connected(who, "facebook");
    for (const over of [{ seconds: 120 }, { seconds: 2 }, { auto: { format: "16:9" } }]) {
      expect((await post(who, id, await clip(who, over), words)).body.message).toMatch(/Reel/);
    }
  });
});

describe("when it goes wrong", () => {
  it("retries a busy platform, then gives up", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const one = await made(who, id, forYouTube);
    for (let at = 0; at < 6; at++) {
      platforms.next("POST www.googleapis.com/upload", () => new Response("{}", { status: 503 }));
      await due();
      await run();
    }
    expect(await stateOf(who, one.id)).toMatchObject({ state: "failed", note: "YouTube is busy." });
    expect(platforms.calls("PUT www.googleapis.com")).toEqual([]);
  });

  it("asks to connect again when the login stopped working", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const one = await made(who, id, forYouTube);
    platforms.next("POST www.googleapis.com/upload", () => new Response("{}", { status: 401 }));
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "failed", note: expect.stringContaining("Connect the account again") });
    expect((await read(await ask(who, "GET", "/api/social"))).accounts).toMatchObject([{ reconnect: true }]);
    expect((await post(who, id, await clip(who), forYouTube)).body.code).toBe("reconnect");
  });

  it("fails a post whose files are gone", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const one = await made(who, id, forYouTube);
    await env.FILES.delete(`u/${who.id}/j/${one.jobId}/clips/1.mp4`);
    await run();
    expect(await stateOf(who, one.id)).toMatchObject({ state: "failed", note: "The clip's files have been deleted." });
  });

  it("has one worker on an account at a time", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const first = await made(who, id, forYouTube);
    await made(who, id, forYouTube);
    // Another worker is on the first.
    await env.DB.prepare("UPDATE social_posts SET lease = 'other', lease_until = unixepoch() + 600 WHERE id = ?1").bind(first.id).run();
    await run();
    expect(platforms.calls("/upload/")).toEqual([]);
    await due();
    await Promise.all([run(), run()]);
    await due();
    await run();
    expect(platforms.calls("PUT www.googleapis.com/upload")).toHaveLength(2);
  });

  it("never writes a token into the log", async () => {
    const lines: string[] = [];
    const spies = (["log", "warn", "error"] as const).map((name) => vi.spyOn(console, name).mockImplementation((...args) => void lines.push(args.join(" "))));
    try {
      const who = await account();
      const id = await connected(who, "youtube");
      const one = await made(who, id, forYouTube);
      platforms.next("PUT www.googleapis.com/upload", () => {
        throw new Error("lost yt-access-1");
      });
      await run();
      expect(one.id).toBeTruthy();
    } finally {
      spies.forEach((spy) => spy.mockRestore());
    }
    expect(lines.join("\n")).not.toMatch(/yt-access|yt-refresh|yt-client-secret|upload_id|the-code/);
  });
});

describe("after the security review", () => {
  it("counts a day's uploads for retries too, and for all of a person's YouTube channels", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    platforms.youtube.upload = "rejected";
    const first = await made(who, id, forYouTube);
    await run();
    await due();
    await run();
    expect((await stateOf(who, first.id)).state).toBe("failed");
    const more = Array.from({ length: 9 }, () => env.DB.prepare("INSERT INTO social_uploads (platform, external_id, user_id, at) VALUES ('youtube', 'UCother', ?1, unixepoch())").bind(who.id));
    await env.DB.batch(more);
    expect((await ask(who, "POST", `/api/posts/${first.id}/retry`)).status).toBe(429);
    expect((await post(who, id, await clip(who), forYouTube)).status).toBe(429);
  });

  it("does not count a start the platform refused without spending anything", async () => {
    const counted = async (who: Account, platform: string, when: string, status: number, body: object) => {
      await made(who, await connected(who, platform), platform === "tiktok" ? forTikTok : platform === "youtube" ? forYouTube : { ...words, privacy: "public" });
      platforms.next(when, () => Response.json(body, { status }));
      await run();
      await env.DB.prepare("DELETE FROM social_posts").run();
      return (await env.DB.prepare("SELECT COUNT(*) AS n FROM social_uploads WHERE user_id = ?1 AND platform = ?2").bind(who.id, platform).first<{ n: number }>())!.n;
    };
    const youtube = "POST www.googleapis.com/upload";
    expect(await counted(await account(), "youtube", youtube, 403, { error: { errors: [{ reason: "quotaExceeded" }] } })).toBe(0);
    expect(await counted(await account(), "youtube", youtube, 401, {})).toBe(0);
    // An invalid request is charged to the shared quota.
    expect(await counted(await account(), "youtube", youtube, 400, { error: { errors: [{ reason: "invalidMetadata" }] } })).toBe(1);
    expect(await counted(await account(), "tiktok", "POST open.tiktokapis.com/v2/post/publish/video/init/", 403, { error: { code: "spam_risk_too_many_posts" } })).toBe(0);
    expect(await counted(await account(), "facebook", "POST graph.facebook.com", 400, { error: { code: 100 } })).toBe(0);
  });

  it("lets a post that is waiting to try again be cancelled", async () => {
    const who = await account();
    const { id } = await made(who, await connected(who, "youtube"), forYouTube);
    platforms.next("POST www.googleapis.com/upload", () => new Response("", { status: 503 }));
    await run();
    expect(await stateOf(who, id)).toMatchObject({ state: "waiting", note: expect.stringContaining("Trying again") });
    expect((await ask(who, "DELETE", `/api/posts/${id}`)).status).toBe(200);
  });

  it("does not post one that is days overdue", async () => {
    const who = await account();
    const { id } = await made(who, await connected(who, "youtube"), forYouTube);
    await env.DB.prepare("UPDATE social_posts SET post_at = unixepoch() - 3 * 86400 WHERE id = ?1").bind(id).run();
    await run();
    expect(await stateOf(who, id)).toMatchObject({ state: "failed", note: "It could not be posted in time." });
    expect(platforms.calls("upload")).toEqual([]);
  });

  it("is unsure, not failed, when YouTube shows no video after the upload", async () => {
    const who = await account();
    const { id } = await made(who, await connected(who, "youtube"), forYouTube);
    await run();
    platforms.next("GET www.googleapis.com/youtube/v3/videos", () => Response.json({ items: [] }));
    await due();
    await run();
    expect((await stateOf(who, id)).state).toBe("unsure");
  });

  it("counts a YouTube description in bytes", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const long = await post(who, id, await clip(who), { ...forYouTube, text: "न".repeat(1700) });
    expect(long.status).toBe(400);
  });

  it("renews an ended TikTok token before taking it back", async () => {
    const who = await account();
    const id = await connected(who, "tiktok");
    vi.setSystemTime(Date.now() + 2 * 86400_000);
    try {
      expect((await ask(who, "DELETE", `/api/social/accounts/${id}`)).status).toBeLessThan(500);
      await vi.waitFor(() => expect(platforms.calls("/oauth/revoke/")).toHaveLength(1));
      expect(platforms.tiktok.refreshed).toBe(1);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("what is kept", () => {
  it("is in the export without tokens, and goes with the account", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    await made(who, id, forYouTube);
    const data = await read(await ask(who, "POST", "/api/me/export"));
    expect(data.connectedAccounts).toMatchObject([{ platform: "youtube", name: "My Channel" }]);
    expect(data.posts).toMatchObject([{ platform: "youtube", title: "Why sleep matters", state: "waiting", hashtags: ["sleep", "health", "नींद"] }]);
    expect(JSON.stringify(data)).not.toMatch(/yt-access|yt-refresh|sealed|v1\./);
    expect((await ask(who, "DELETE", "/api/me", {})).status).toBe(200);
    expect(platforms.calls("/revoke")).toHaveLength(1);
    expect(await env.DB.prepare("SELECT COUNT(*) AS n FROM social_accounts WHERE user_id = ?1").bind(who.id).first()).toEqual({ n: 0 });
  });

  it("drops finished posts after 30 days and accounts the platform dropped after 14", async () => {
    const who = await account();
    const id = await connected(who, "youtube");
    const one = await made(who, id, forYouTube);
    const count = async (table: string) => (await env.DB.prepare(`SELECT COUNT(*) AS n FROM ${table}`).first<{ n: number }>())!.n;
    await env.DB.prepare("UPDATE social_posts SET state = 'posted', finished_at = unixepoch() - 31 * 86400 WHERE id = ?1").bind(one.id).run();
    await maintain(env);
    expect([await count("social_posts"), await count("social_accounts")]).toEqual([0, 1]);
    await env.DB.prepare("UPDATE social_accounts SET broken = 1, checked_at = unixepoch() - 15 * 86400").run();
    await maintain(env);
    expect(await count("social_accounts")).toBe(0);
  });

  it("looks at an old login again, and marks one the platform dropped", async () => {
    const who = await account();
    await connected(who, "youtube");
    await env.DB.prepare("UPDATE social_accounts SET checked_at = 0, name = 'Old name'").run();
    await run();
    expect((await read(await ask(who, "GET", "/api/social"))).accounts).toMatchObject([{ name: "My Channel", reconnect: false }]);
    await env.DB.prepare("UPDATE social_accounts SET checked_at = 0").run();
    platforms.next("/channels", () => new Response("{}", { status: 401 }));
    await run();
    expect((await read(await ask(who, "GET", "/api/social"))).accounts).toMatchObject([{ reconnect: true }]);
  });
});
