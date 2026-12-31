import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { cleanName, looksLikeVideo } from "../src/uploads";
import { account, call, fakeOutside, outside, read, type Account } from "./helpers";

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
    expect(made.key).toBe(`u/${who.id}/uploads/${made.uploadId}/My-Talk-final-.MP4`);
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
    expect(cleanName(`${"x".repeat(200)}.mp4`)).toHaveLength(100);
    expect(looksLikeVideo(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3]))).toBe(true);
    expect(looksLikeVideo(new TextEncoder().encode("<html><body>"))).toBe(false);
  });
});
