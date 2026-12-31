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
