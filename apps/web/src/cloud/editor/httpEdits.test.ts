import { describe, expect, it, vi } from "vitest";
import { createRequest } from "../../bridge/cloudApi";
import { createHttpEdits } from "./httpEdits";
import { sampleDoc } from "./sample";

const DOC = sampleDoc("e1");
const EDIT = { id: "e1", jobId: "job1", clip: 2, rev: 0, doc: DOC, canUndo: false, canRedo: false };

/** The adapter over a server that gives these answers in turn, and what it was asked. */
function over(...answers: (Response | Error)[]) {
  const asked: { method: string; path: string; body: unknown; credentials: unknown }[] = [];
  const send = vi.fn(async (url: RequestInfo | URL, init?: RequestInit) => {
    asked.push({ method: init!.method!, path: String(url), body: init!.body ? JSON.parse(String(init!.body)) : undefined, credentials: init!.credentials });
    const answer = answers.shift()!;
    if (answer instanceof Error) throw answer;
    return answer;
  });
  const signedOut = vi.fn();
  return { asked, signedOut, edits: createHttpEdits(createRequest({ fetch: send as typeof fetch, onSignedOut: signedOut })) };
}
const ok = (body: unknown) => Response.json(body);
const problem = (status: number, body: object) => Response.json({ fix: null, subject: null, detail: null, ...body }, { status });

describe("the edit API's adapter", () => {
  it("asks each route as docs/design/edit-api.md says", async () => {
    const { edits, asked } = over(ok(EDIT), ok(EDIT), ok(EDIT), ok(EDIT), ok(EDIT), ok({ ok: true }), ok({ jobId: "made", credits: 12 }), ok({ videoUrl: "https://files.example/v.mp4", start: 3, end: 40, words: [{ s: 1, e: 2, text: "a" }, { s: "x" }] }));
    expect(await edits.open("job1", 2)).toEqual(EDIT);
    await edits.get("e1");
    await edits.patch("e1", 0, { title: null }, "Title");
    await edits.undo("e1", 1);
    await edits.redo("e1", 2);
    await edits.reset("e1");
    expect(await edits.render("e1", 3)).toEqual({ jobId: "made", credits: 12 });
    expect(await edits.media(EDIT)).toEqual({ videoUrl: "https://files.example/v.mp4", start: 3, words: [{ s: 1, e: 2, text: "a" }] });
    expect(asked.map(({ method, path, body }) => [method, path, body])).toEqual([
      ["POST", "/api/edits", { jobId: "job1", clip: 2 }],
      ["GET", "/api/edits/e1", undefined],
      ["PATCH", "/api/edits/e1", { rev: 0, patch: { title: null }, label: "Title" }],
      ["POST", "/api/edits/e1/undo", { rev: 1 }],
      ["POST", "/api/edits/e1/redo", { rev: 2 }],
      ["DELETE", "/api/edits/e1", { rev: 0 }],
      ["POST", "/api/edits/e1/render", { rev: 3 }],
      ["GET", "/api/edits/e1/media", undefined],
    ]);
    expect(asked.every((one) => one.credentials === "include")).toBe(true);
  });

  it("keeps the style the clip was made in, which is said only when the edit is opened", async () => {
    const recipe = { name: "podcast_punch", title: { mode: "bar", emoji: "skull" } };
    const { edits } = over(ok({ ...EDIT, recipe }), ok({ ...EDIT, rev: 1 }));
    expect((await edits.open("job1", 2)).recipe).toEqual(recipe);
    expect((await edits.patch("e1", 0, { title: null }, "Title")).recipe).toEqual(recipe);
  });

  it("asks the b-roll routes, sends a video of one's own to where the server says, and reads only web links", async () => {
    const clip = { asset: "broll_up_1", source: "upload", author: "", page: "", duration: 4, previewUrl: "https://files.example/b.mp4" };
    const put = vi.fn(async () => new Response(null));
    const answers = [
      { ...EDIT, broll: true },
      { results: [{ source: "pixabay", id: 7, words: "city", author: "Ann", page: "javascript:alert(1)", duration: 5, previewUrl: "https://api.example/p" }, { source: "pixabay", id: 8, duration: 5, previewUrl: "javascript:alert(1)" }] },
      clip,
      { asset: "broll_up_1", url: "https://files.example/put", headers: { "content-type": "video/mp4" } },
      clip,
      { ...EDIT, broll: true, rev: 1, files: { broll_up_1: "https://files.example/b.mp4", other: "javascript:alert(1)" }, credits: { broll_pexels_7: { source: "pexels", author: "Bo", page: "javascript:alert(1)" }, odd: "x" } },
      { jobId: "j9", credits: 12, rev: 1 },
      { jobId: "j9", status: "ready", summary: "Found 0 b-roll inserts.", clips: [] },
      {},
    ];
    const asked: unknown[] = [];
    const edits = createHttpEdits(
      async (method, path, body) => {
        asked.push([method, path, body]);
        return answers.shift() as never;
      },
      async () => {},
      put as unknown as typeof fetch,
    );
    expect(edits.broll).toBeUndefined();
    await edits.get("e1");
    const broll = edits.broll!;
    const found = await broll.search("city at night");
    expect(found).toEqual([{ source: "pixabay", id: 7, words: "city", author: "Ann", page: "", duration: 5, previewUrl: "https://api.example/p" }]);
    await broll.add(found[0]!, "city at night");
    const file = new File(["x"], "a.mp4", { type: "video/mp4" });
    await broll.upload(file);
    expect(put).toHaveBeenCalledWith("https://files.example/put", { method: "PUT", headers: { "content-type": "video/mp4" }, body: file, credentials: "omit" });
    const made = await broll.insert("e1", 0, { asset: "broll_up_1", at: 2, corner: false });
    expect(made.files).toEqual({ broll_up_1: "https://files.example/b.mp4" });
    expect(made.credits).toEqual({ broll_pexels_7: { source: "pexels", author: "Bo", page: "" } });
    expect(await broll.find("e1")).toEqual({ jobId: "j9", rev: 1, summary: "Found 0 b-roll inserts.", clips: [] });
    await broll.discard("e1", "j9");
    expect(asked).toEqual([
      ["GET", "/api/edits/e1", undefined],
      ["GET", "/api/broll/search?q=city%20at%20night", undefined],
      ["POST", "/api/broll/clips", { source: "pixabay", id: 7, q: "city at night" }],
      ["POST", "/api/broll/upload", { type: "video/mp4", size: 1 }],
      ["POST", "/api/broll/upload/broll_up_1/complete", {}],
      ["POST", "/api/edits/e1/inserts", { rev: 0, asset: "broll_up_1", at: 2, corner: false }],
      ["POST", "/api/edits/e1/broll", { rev: 1 }],
      ["GET", "/api/edits/e1/broll/j9", undefined],
      ["DELETE", "/api/edits/e1/broll/j9", undefined],
    ]);
  });

  it("throws the API's own errors, with the first fault of a refused change said", async () => {
    const { edits, signedOut } = over(
      problem(409, { code: "stale_edit", message: "This edit was changed somewhere else.", rev: 4 }),
      problem(400, { code: "bad_edit", message: "That change cannot be made.", errors: [{ path: "video", message: "a part is too short" }] }),
      new TypeError("no network"),
      problem(401, { code: "not_signed_in", message: "Sign in to use Clipkit." }),
    );
    await expect(edits.patch("e1", 0, {}, "")).rejects.toMatchObject({ status: 409, code: "stale_edit", extra: { rev: 4 } });
    await expect(edits.patch("e1", 0, {}, "")).rejects.toMatchObject({ code: "bad_edit", fix: "A part is too short." });
    await expect(edits.get("e1")).rejects.toMatchObject({ status: 0, code: "offline" });
    await expect(edits.get("e1")).rejects.toMatchObject({ status: 401 });
    expect(signedOut).toHaveBeenCalledTimes(1);
  });

  it("refuses an answer that is not an edit, and follows no link that is not a web address", async () => {
    const { edits } = over(ok({}), ok({ ...EDIT, doc: { format: "something" } }), ok({ videoUrl: "javascript:alert(1)", start: 0, words: "no" }), ok({}));
    await expect(edits.get("e1")).rejects.toMatchObject({ status: 502 });
    await expect(edits.get("e1")).rejects.toMatchObject({ status: 502 });
    expect(await edits.media(EDIT)).toEqual({ videoUrl: null, start: 0, words: [] });
    await expect(edits.render("e1", 0)).rejects.toMatchObject({ status: 502 });
  });
});

describe("the adapter's AI edit", () => {
  const patch = { title: { lines: ["New"], highlight: [] } };
  const WITH_AI = { ...EDIT, ai: true };
  /** The adapter with no waiting between looks, its edit already open. */
  async function open(...answers: Response[]) {
    const asked: string[] = [];
    const send = vi.fn(async (url: RequestInfo | URL, init?: RequestInit) => {
      asked.push(`${init!.method} ${String(url)}`);
      return (answers.length > 1 ? answers.shift()! : answers[0]!.clone());
    });
    const edits = createHttpEdits(createRequest({ fetch: send as typeof fetch, onSignedOut: vi.fn() }), async () => {});
    await edits.get("e1");
    asked.length = 0;
    return { edits, asked };
  }

  it("is offered only where the server says it does it", async () => {
    expect((await open(ok(EDIT))).edits.aiEdit).toBeUndefined();
    expect((await open(ok(WITH_AI))).edits.aiEdit).toBeTypeOf("function");
  });

  it("waits for the job and gives its patch", async () => {
    const { edits, asked } = await open(ok(WITH_AI), ok({ jobId: "j1", credits: 15, rev: 0 }), ok({ status: "working" }), ok({ status: "ready", patch, summary: "Wrote a new title." }));
    expect(await edits.aiEdit!("e1", "a new title")).toEqual({ patch, summary: "Wrote a new title.", rev: EDIT.rev, jobId: "j1" });
    expect(asked).toEqual(["POST /api/edits/e1/ai", "GET /api/edits/e1/ai/j1", "GET /api/edits/e1/ai/j1"]);
  });

  it("takes an answer at once when no model was needed", async () => {
    const { edits, asked } = await open(ok(WITH_AI), ok({ patch, summary: "Removed 2 filler words.", credits: 0, rev: 0 }));
    expect(await edits.aiEdit!("e1", "remove the ums")).toEqual({ patch, summary: "Removed 2 filler words.", rev: 0, jobId: null });
    expect(asked).toEqual(["POST /api/edits/e1/ai"]);
  });

  it("says why there is no change", async () => {
    const nothing = await open(ok(WITH_AI), ok({ patch: {}, summary: "There were no filler words or pauses to remove.", credits: 0 }));
    await expect(nothing.edits.aiEdit!("e1", "remove the ums")).rejects.toMatchObject({ code: "ai_unsure", message: "There were no filler words or pauses to remove." });
    const failed = await open(ok(WITH_AI), ok({ jobId: "j1" }), ok({ status: "failed", error: { code: "bad_reply", message: "The AI could not make that change.", fix: "Try again." } }));
    await expect(failed.edits.aiEdit!("e1", "do it")).rejects.toMatchObject({ code: "bad_reply", fix: "Try again." });
  });

  it("stops the job when told to, and discards a suggestion", async () => {
    const { edits, asked } = await open(ok(WITH_AI), ok({ jobId: "j1" }), ok({ ok: true }));
    const stop = new AbortController();
    const asking = edits.aiEdit!("e1", "do it", stop.signal);
    stop.abort();
    await expect(asking).rejects.toMatchObject({ code: "stopped" });
    expect(asked).toEqual(["POST /api/edits/e1/ai", "DELETE /api/edits/e1/ai/j1"]);
    await edits.discardAi!("e1", "j2");
    expect(asked.at(-1)).toBe("DELETE /api/edits/e1/ai/j2");
  });

  it("stops a job with a request that outlives the page, and sends nothing when stopped before asking", async () => {
    const inits: RequestInit[] = [];
    const send = vi.fn(async (_url: RequestInfo | URL, init?: RequestInit) => {
      inits.push(init!);
      return init!.method === "POST" ? ok({ jobId: "j1" }) : ok(WITH_AI);
    });
    let looked!: () => void;
    const waiting = new Promise<void>((resolve) => (looked = resolve));
    const edits = createHttpEdits(createRequest({ fetch: send as typeof fetch, onSignedOut: vi.fn() }), () => (looked(), new Promise(() => {})));
    await edits.get("e1");
    const stop = new AbortController();
    const asking = edits.aiEdit!("e1", "do it", stop.signal).catch((error) => error.code);
    await waiting;
    stop.abort();
    // In the same turn as the abort: a closing tab has no later one.
    expect(inits.at(-1)).toMatchObject({ method: "DELETE", keepalive: true });
    expect(await asking).toBe("stopped");
    expect(inits.filter((init) => init.method === "DELETE")).toHaveLength(1);
    const sent = inits.length;
    await expect(edits.aiEdit!("e1", "again", stop.signal)).rejects.toMatchObject({ code: "stopped" });
    expect(inits).toHaveLength(sent);
  });

  it("gives up after a while and stops the job", async () => {
    const answers = [ok(WITH_AI), ok({ jobId: "j1" }), ...Array.from({ length: 150 }, () => ok({ status: "working" })), ok({ ok: true })];
    const { edits, asked } = await open(...answers);
    await expect(edits.aiEdit!("e1", "do it")).rejects.toMatchObject({ code: "took_too_long" });
    expect(asked.at(-1)).toBe("DELETE /api/edits/e1/ai/j1");
  });
});
