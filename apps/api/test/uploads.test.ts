import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import type { Env } from "../src/env";
import { uploadSeconds } from "../src/probe";
import { cleanName, looksLikeVideo } from "../src/uploads";
import { account, call, fakeOutside, grant, outside, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(() => outside.reset());

/** The start of an MP4 file, padded to `size`. */
function video(size: number): Uint8Array {
  const bytes = new Uint8Array(size);
  bytes.set([0, 0, 0, 24, ...new TextEncoder().encode("ftypisom")]);
  return bytes;
}

const start = async (who: Account, size: number, name = "talk.mp4", type = "video/mp4") =>
  call("POST", "/api/uploads", { name, size, type }, { cookie: who.cookie });

/** What the browser does with a part link, done through the bucket binding. */
async function put(key: string, part: number, bytes: Uint8Array): Promise<string> {
  const row = await env.DB.prepare("SELECT r2_upload_id FROM uploads WHERE key = ?1").bind(key).first<{ r2_upload_id: string }>();
  return (await env.FILES.resumeMultipartUpload(key, row!.r2_upload_id).uploadPart(part, bytes)).etag;
}

describe("uploads", () => {
  it("signs one link per part, with the part's size and a short life", async () => {
    const who = await account();
    const size = 40 * 1024 * 1024;
    const made = await read(await start(who, size, "../../My Talk (final).MP4"));
    // The file's name is kept for the person, and is in no key: the engine would send it on as the video's title.
    expect(made.key).toBe(`u/${who.id}/uploads/${made.uploadId}/video.mp4`);
    const kept = await env.DB.prepare("SELECT name FROM uploads WHERE id = ?1").bind(made.uploadId).first<{ name: string }>();
    expect(kept!.name).toBe("My-Talk-final-.MP4");
    expect(made.parts).toHaveLength(3);
    const url = new URL(made.parts[2].url);
    expect(url.host).toBe("r2.test");
    expect(url.searchParams.get("partNumber")).toBe("3");
    expect(url.searchParams.get("X-Amz-Expires")).toBe("3600");
    expect(url.searchParams.get("X-Amz-SignedHeaders")).toBe("content-length;host");

    const again = await read(await call("GET", `/api/uploads/${made.uploadId}`, undefined, { cookie: who.cookie }));
    expect(again.parts).toHaveLength(3);
    expect((await call("DELETE", `/api/uploads/${made.uploadId}`, undefined, { cookie: who.cookie })).status).toBe(200);
    expect((await call("GET", `/api/uploads/${made.uploadId}`, undefined, { cookie: who.cookie })).status).toBe(404);
  });

  it("takes only videos of an allowed size", async () => {
    const who = await account();
    expect((await start(who, 10, "a.exe", "video/mp4")).status).toBe(400);
    expect((await start(who, 10, "a.mp4", "text/html")).status).toBe(400);
    expect((await start(who, -1)).status).toBe(400);
    expect((await start(who, 6 * 1024 ** 3)).status).toBe(413);
    expect((await call("POST", "/api/uploads", { name: "a.mp4", size: 10, type: "video/mp4" })).status).toBe(401);
  });

  it("keeps one person's stored uploads within a total", async () => {
    const who = await account();
    const size = 5 * 1024 ** 3;
    for (let n = 0; n < 4; n++) {
      expect((await start(who, size)).status).toBe(200);
      await env.DB.prepare("UPDATE uploads SET status = 'complete' WHERE user_id = ?1").bind(who.id).run();
    }
    expect((await start(who, size)).status).toBe(429);
  });

  it("completes, checks what arrived, and keeps it to its owner", async () => {
    const who = await account();
    const other = await account();
    const made = await read(await start(who, 4096));
    const etag = await put(made.key, 1, video(4096));
    const body = { parts: [{ n: 1, etag: `"${etag}"` }] };
    const path = `/api/uploads/${made.uploadId}/complete`;
    expect((await call("POST", path, body, { cookie: other.cookie })).status).toBe(404);
    expect((await call("POST", path, body, { cookie: who.cookie })).status).toBe(200);
    expect((await call("POST", path, body, { cookie: who.cookie })).status).toBe(200);
    expect((await env.FILES.head(made.key))!.size).toBe(4096);
  });

  it("throws away a file that is not a video or not the size announced", async () => {
    const who = await account();
    for (const bytes of [new Uint8Array(100), video(99)]) {
      const made = await read(await start(who, 100));
      const etag = await put(made.key, 1, bytes);
      const response = await call("POST", `/api/uploads/${made.uploadId}/complete`, { parts: [{ n: 1, etag }] }, { cookie: who.cookie });
      expect(response.status).toBe(400);
      expect(await env.FILES.head(made.key)).toBeNull();
    }
  });

  it("cleans names and knows a video by its first bytes", () => {
    expect(cleanName("..")).toBe("video");
    expect(cleanName("My talk (final).mov")).toBe("My-talk-final-.mov");
    // Nothing of a name in another script is left: not the file's ending alone.
    expect(cleanName("मेरा इंटरव्यू.mp4")).toBe("video.mp4");
    expect(cleanName(`${"x".repeat(200)}.mp4`)).toHaveLength(100);
    expect(looksLikeVideo(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3]))).toBe(true);
    expect(looksLikeVideo(new TextEncoder().encode("<html><body>"))).toBe(false);
  });
});

describe("the length of an upload", () => {
  /** A finished upload through the routes. */
  async function finished(who: Account, over: Partial<Env> = {}) {
    const made = await read(await start(who, 4096));
    const etag = await put(made.key, 1, video(4096));
    const response = await call("POST", `/api/uploads/${made.uploadId}/complete`, { parts: [{ n: 1, etag }] }, { cookie: who.cookie, env: over });
    return { key: made.key as string, uploadId: made.uploadId as string, response };
  }
  const ask = (who: Account, path: "" | "/estimate", key: string, over: Partial<Env> = {}) =>
    call("POST", `/api/jobs${path}`, { source: { type: "upload", key, durationSeconds: 1 } }, { cookie: who.cookie, env: over });
  const kept = (key: string) => env.DB.prepare("SELECT duration_seconds AS seconds FROM uploads WHERE key = ?1").bind(key).first<{ seconds: number | null }>();
  const held = async (who: Account) => (await read(await call("GET", "/api/credits", undefined, { cookie: who.cookie }))).held;

  it("is asked of the engine when the upload is complete, and is what is held, whatever the browser says", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 120 };
    const { key, response } = await finished(who);
    expect(response.status).toBe(200);
    expect(outside.probed).toEqual([{ authorization: `Bearer ${env.MODAL_START_TOKEN}`, body: { source: { type: "upload", key }, userId: who.id } }]);
    expect(await kept(key)).toEqual({ seconds: 120 });

    expect(await read(await ask(who, "/estimate", key))).toMatchObject({ credits: 17 });
    expect((await ask(who, "", key)).status).toBe(200);
    expect(await held(who)).toBe(17);
    expect(outside.started[0]!.body).not.toHaveProperty("videoId");
    expect(outside.probed).toHaveLength(1);
  });

  it("is refused with what it needs when the credits do not cover it", async () => {
    const who = await account();
    outside.probeAnswer = { durationSeconds: 3600 };
    const { key } = await finished(who);
    const refused = await ask(who, "", key);
    expect(refused.status).toBe(402);
    expect(await read(refused)).toMatchObject({ code: "out_of_credits", needed: 162 });
    expect(await held(who)).toBe(0);
  });

  it("is asked again at the price when the engine could not say, and nothing is held until it can", async () => {
    const who = await account();
    outside.probeStatus = 500;
    const { key, response } = await finished(who);
    expect(response.status).toBe(200);
    expect(await kept(key)).toEqual({ seconds: null });
    for (const path of ["", "/estimate"] as const) expect(await read(await ask(who, path, key))).toMatchObject({ code: "service_down" });
    expect(await held(who)).toBe(0);
    outside.probeStatus = 200;
    outside.probeAnswer = { durationSeconds: 60 };
    expect((await ask(who, "", key)).status).toBe(200);
    expect(await held(who)).toBe(15);
  });

  it("is not asked while paused", async () => {
    const who = await account();
    const { key, response } = await finished(who, { ADMISSION_PAUSED: "1" });
    expect(response.status).toBe(200);
    expect((await ask(who, "/estimate", key, { ADMISSION_PAUSED: "1" })).status).toBe(503);
    expect(outside.probed).toEqual([]);
  });

  it("throws away a file the engine cannot read, and says why", async () => {
    const who = await account();
    outside.probeStatus = 422;
    outside.probeAnswer = { code: "bad_file" };
    const { key, uploadId, response } = await finished(who);
    expect(response.status).toBe(400);
    expect(await read(response)).toMatchObject({ code: "bad_file", message: "That file could not be read." });
    expect(await env.FILES.head(key)).toBeNull();
    expect((await call("GET", `/api/uploads/${uploadId}`, undefined, { cookie: who.cookie })).status).toBe(404);
  });

  it("is never asked about an upload that is not the person's own", async () => {
    const [who, other] = [await account(), await account()];
    // Never measured, so that a question about it would have to go to the engine.
    outside.probeStatus = 503;
    const { key, uploadId } = await finished(other);
    outside.probed.length = 0;
    outside.probeStatus = 200;
    const keys = [key, `u/${who.id}/uploads/../../${other.id}/uploads/${uploadId}/talk.mp4`, "cache/yt/dQw4w9WgXcQ/audio", `u/${other.id}/j/x/audio`];
    for (const stolen of keys) {
      for (const path of ["", "/estimate"] as const) expect((await ask(who, path, stolen)).status).toBe(404);
    }
    expect((await call("POST", `/api/uploads/${uploadId}/complete`, { parts: [] }, { cookie: who.cookie })).status).toBe(404);
    await expect(uploadSeconds(env, who.id, { id: uploadId, key, duration_seconds: null })).rejects.toMatchObject({ status: 404 });
    expect(outside.probed).toEqual([]);
  });

  it("over four hours is refused here, as the engine only says the length", async () => {
    const who = await account();
    await grant(who.id, 1000);
    outside.probeAnswer = { durationSeconds: 4 * 3600 + 1 };
    const { key, response } = await finished(who);
    expect(response.status).toBe(200);
    for (const path of ["", "/estimate"] as const) {
      const refused = await ask(who, path, key);
      expect(refused.status).toBe(400);
      expect(await read(refused)).toMatchObject({ code: "bad_input", message: "That video is more than 4 hours long, which is more than Clipkit takes." });
    }
    expect(await held(who)).toBe(0);
    expect(outside.started).toEqual([]);
  });

  it("says to try again when the engine answers 503", async () => {
    const who = await account();
    outside.probeStatus = 503;
    outside.probeAnswer = { code: "service_down" };
    const { key } = await finished(who);
    const response = await ask(who, "", key);
    expect(response.status).toBe(503);
    expect(response.headers.get("retry-after")).toBe("60");
    expect(await read(response)).toMatchObject({ code: "service_down", message: "Clipkit could not check that video just now.", fix: "Try again in a minute." });
    expect(await held(who)).toBe(0);
  });

  it("throws away a file with no sound", async () => {
    const who = await account();
    outside.probeStatus = 422;
    outside.probeAnswer = { code: "no_speech" };
    const { key, response } = await finished(who);
    expect(response.status).toBe(400);
    expect(await read(response)).toMatchObject({ code: "no_speech" });
    expect(await env.FILES.head(key)).toBeNull();
  });
});
