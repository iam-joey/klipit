import { describe, expect, it, vi } from "vitest";
import { createMockEdits } from "./mockEdits";

const api = () => ({ createJob: vi.fn(async () => ({ jobId: "made" })) });
const storage = () => {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) };
};
const failure = (status: number, code: string) => expect.objectContaining({ status, code });

describe("the stand-in for the edit API", () => {
  it("keeps each clip's document, with a rev that a change has to name", async () => {
    const kept = storage();
    const edits = createMockEdits(api(), { storage: kept });
    const first = await edits.open("job1", 2);
    expect(first).toMatchObject({ jobId: "job1", clip: 2, rev: 0, canUndo: false, canRedo: false });
    const next = await edits.patch(first.id, 0, { captions: { style: "box" } }, "Caption style");
    expect(next).toMatchObject({ rev: 1, canUndo: true });
    await expect(edits.patch(first.id, 0, { captions: { style: "soft" } }, "late")).rejects.toEqual(failure(409, "stale_edit"));
    // Another window of the same browser sees it.
    expect((await createMockEdits(api(), { storage: kept }).open("job1", 2)).doc.captions.style).toBe("box");
  });

  it("undoes and redoes as new revs, and starts over", async () => {
    const edits = createMockEdits(api());
    const { id } = await edits.open("job1", 1);
    await edits.patch(id, 0, { title: null }, "Title");
    const back = await edits.undo(id, 1);
    expect([back.rev, back.doc.title?.lines.length, back.canRedo]).toEqual([2, 1, true]);
    const again = await edits.redo(id, 2);
    expect([again.rev, again.doc.title]).toEqual([3, undefined]);
    await expect(edits.redo(id, 3)).rejects.toEqual(failure(409, "bad_edit"));
    await edits.reset(id);
    await expect(edits.get(id)).rejects.toEqual(failure(404, "not_found"));
    expect((await edits.open("job1", 1)).rev).toBe(0);
  });

  it("refuses a broken change and one to what the source is", async () => {
    const edits = createMockEdits(api());
    const { id } = await edits.open("job1", 1);
    for (const patch of [{ assets: { main: { duration: 9999 } } }, { canvas: { fps: 60 } }, { video: { order: ["s2", "s2"] } }, { extra: 1 }]) await expect(edits.patch(id, 0, patch, "x")).rejects.toEqual(failure(400, "bad_edit"));
    expect((await edits.get(id)).rev).toBe(0);
  });

  it("puts the parts in another order, and keeps them so", async () => {
    const edits = createMockEdits(api());
    const { id } = await edits.open("job1", 1);
    await edits.patch(id, 0, { video: { order: ["s2", "s1"] } }, "Move a part");
    // Read again from what was kept: a document with moved parts is a good one.
    expect((await edits.open("job1", 1)).doc.video.order).toEqual(["s2", "s1"]);
    expect(await edits.render(id, 1)).toEqual({ jobId: "made", credits: 1 });
  });

  it("exports the rev asked for, and nothing that cannot be drawn", async () => {
    const jobs = api();
    const edits = createMockEdits(jobs);
    const { id } = await edits.open("job1", 1);
    await expect(edits.render(id, 4)).rejects.toEqual(failure(409, "stale_edit"));
    expect(await edits.render(id, 0)).toEqual({ jobId: "made", credits: 1 });
    await edits.patch(id, 0, { zooms: { z1: { from: { src: 11 }, to: { src: 12 }, keys: [{ at: 0, scale: 1 }, { at: 1, scale: 2 }] } } }, "zoom");
    await expect(edits.render(id, 1)).rejects.toEqual(failure(422, "unsupported"));
    expect(jobs.createJob).toHaveBeenCalledTimes(1);
  });
});
