import { beforeEach, describe, expect, it, vi } from "vitest";
import { CloudError, createCloudApi } from "./cloudApi";
import { createMockCloud, MOCK_USER, type MockCloud } from "./cloudMock";
import { mockTransport } from "./cloudMockTransport";
import { checkVideo, expired, forgetUploads, MAX_UPLOAD_BYTES, PartError, uploadVideo, videoType, type PartTransport, type UploadDeps, type UploadStatus } from "./cloudUpload";

/** Node's own `localStorage` hides jsdom's, so the tests bring their own. */
const kept = new Map<string, string>();
const storage = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) };

const file = () => new File([new Uint8Array(10_000)], "talk.mp4", { type: "video/mp4", lastModified: 5 });

/** The mock's transport, noting what got through. `trouble` may refuse a part. */
const transportTo = (mock: MockCloud, sent: number[], trouble: (n: number) => number | null = () => null): PartTransport => {
  const real = mockTransport(mock);
  return async (part) => {
    const n = Number(/(\d+)\?/.exec(part.url)![1]);
    const status = trouble(n);
    if (status !== null) throw new PartError(status);
    const etag = await real(part);
    sent.push(n);
    return etag;
  };
};

async function setup(mockOptions = {}) {
  const mock = createMockCloud({ partSize: 1000, ...mockOptions });
  const api = createCloudApi({ fetch: mock.fetch });
  await api.signin(MOCK_USER.email, MOCK_USER.password);
  const sent: number[] = [];
  const seen: UploadStatus[] = [];
  const deps = (over: Partial<UploadDeps> = {}): UploadDeps => ({ api, userId: "u", transport: transportTo(mock, sent), storage, retryDelayMs: 1, ...over });
  const run = (with_: UploadDeps = deps()) => uploadVideo(file(), with_, { signal: new AbortController().signal, onStatus: (s) => seen.push(s) });
  return { mock, api, sent, seen, deps, run };
}

describe("uploading a video", () => {
  beforeEach(() => kept.clear());

  it("says no to what is not a video, or is too big", () => {
    expect(checkVideo({ name: "a.txt", size: 5, type: "text/plain" })?.code).toBe("bad_type");
    expect(checkVideo({ name: "a.mp4", size: MAX_UPLOAD_BYTES + 1, type: "video/mp4" })?.code).toBe("too_big");
    expect(checkVideo({ name: "a.mp4", size: 0, type: "video/mp4" })?.code).toBe("empty_file");
    expect(videoType({ name: "A.MKV" })).toBe("video/x-matroska");
    expect(checkVideo({ name: "a.avi", size: 5, type: "video/avi" })?.code).toBe("bad_type");
  });

  it("sends every part, completes, and forgets", async () => {
    const { sent, seen, run, api } = await setup();
    const done = await run();
    expect(sent.sort((a, b) => a - b)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    expect(seen.at(-1)).toMatchObject({ phase: "finishing", sent: 10_000, total: 10_000 });
    expect(kept.size).toBe(0);
    // The API takes it as a source.
    await expect(api.estimate({ source: { type: "upload", key: done.key }, options: { contentType: "auto", language: "auto", maxClips: 10 } })).resolves.toMatchObject({ credits: 8 });
  });

  it("waits out a dropped connection and goes on", async () => {
    const { seen, run, deps, mock, sent } = await setup();
    let drops = 4;
    await run(deps({ transport: transportTo(mock, sent, (n) => (n === 4 && drops-- > 0 ? 0 : null)) }));
    expect(seen.some((s) => s.phase === "waiting")).toBe(true);
    expect(sent).toHaveLength(10);
  });

  it("stops after too many failures, and resumes with only what is left", async () => {
    const { run, deps, mock, sent } = await setup();
    await expect(run(deps({ transport: transportTo(mock, sent, (n) => (n === 5 ? 500 : null)) }))).rejects.toMatchObject({ code: "upload_interrupted" });
    const first = [...sent];
    expect(first).not.toContain(5);
    sent.length = 0;
    await run();
    expect(sent).toContain(5);
    expect(sent.filter((n) => first.includes(n))).toEqual([]);
    expect(first.length + sent.length).toBe(10);
  });

  it("starts over when the server has dropped the kept upload", async () => {
    const { run, deps, mock, sent, api } = await setup();
    await expect(run(deps({ transport: transportTo(mock, sent, (n) => (n === 5 ? 500 : null)) }))).rejects.toThrow();
    const saved = JSON.parse([...kept.values()][0]);
    await api.abortUpload(saved.uploadId);
    sent.length = 0;
    await run();
    expect(new Set(sent).size).toBe(10);
  });

  it("asks for fresh links when the kept ones have run out, and keeps what was sent", async () => {
    const { run, deps, mock, sent, api } = await setup();
    await expect(run(deps({ transport: transportTo(mock, sent, (n) => (n === 5 ? 500 : null)) }))).rejects.toThrow();
    const first = sent.length;
    const fresh = vi.spyOn(api, "refreshUpload");
    await run(deps({ now: () => Date.now() + 2 * 86_400_000 }));
    expect(fresh).toHaveBeenCalled();
    expect(sent).toHaveLength(10);
    expect(first).toBeGreaterThan(0);
  });

  it("asks for fresh links when a part is refused", async () => {
    const { run, deps, mock, sent, api } = await setup();
    const fresh = vi.spyOn(api, "refreshUpload");
    let refusals = 1;
    await run(deps({ transport: transportTo(mock, sent, (n) => (n === 2 && refusals-- > 0 ? 403 : null)) }));
    expect(fresh).toHaveBeenCalledTimes(1);
    expect(sent).toHaveLength(10);
  });

  it("keeps no file name, account or link, and forgets it all on sign out", async () => {
    const { run, deps, mock, sent } = await setup();
    await expect(run(deps({ userId: "user-77", transport: transportTo(mock, sent, (n) => (n === 5 ? 500 : null)) }))).rejects.toThrow();
    const written = [...kept].flat().join();
    for (const secret of ["talk.mp4", "user-77", "X-Amz", "/parts/"]) expect(written).not.toContain(secret);
    kept.set("something.else", "stays");
    forgetUploads({ ...storage, key: (i) => [...kept.keys()][i] ?? null, get length() { return kept.size; } });
    expect([...kept.keys()]).toEqual(["something.else"]);
  });

  it("an upload that was already put together is taken up, not sent again", async () => {
    const { run, deps, sent, api } = await setup();
    // The answer to `complete` is lost on the way back.
    const lost = { ...api, completeUpload: async (...args: Parameters<typeof api.completeUpload>) => (await api.completeUpload(...args), Promise.reject(new CloudError(418, "lost", "lost", ""))) };
    await expect(run(deps({ api: lost }))).rejects.toMatchObject({ code: "lost" });
    sent.length = 0;
    await expect(run()).resolves.toMatchObject({ key: expect.stringContaining("talk.mp4") });
    expect(sent).toEqual([]);
  });

  it("reads when a presigned link stops working", () => {
    const url = "https://x/y?X-Amz-Date=20260101T000000Z&X-Amz-Expires=3600";
    expect(expired(url, Date.UTC(2026, 0, 1, 0, 30))).toBe(false);
    expect(expired(url, Date.UTC(2026, 0, 1, 1, 0))).toBe(true);
    expect(expired("https://x/y", Date.now())).toBe(false);
  });
});
