import { applyPatch, toClipFile, type EditDoc, type Patch } from "@editdoc/index.ts";
import { describe, expect, it } from "vitest";
import { lookStretches, setLookStrength, setStretchLook, setWholeLook } from "./looks";
import { limitSaid, move } from "./model";
import { sampleDoc } from "./sample";

const doc = () => sampleDoc("a-clip");
/** The document with a change made to it, which has to be one the check takes. */
function after(from: EditDoc, patch: Patch | null): EditDoc {
  expect(patch).not.toBeNull();
  const made = applyPatch(from, patch, { reorder: true });
  if (!made.ok) throw new Error(JSON.stringify(made.errors));
  return made.doc;
}
const where = (from: EditDoc) => lookStretches(from).map((one) => [one.name, Math.round(one.start * 10) / 10, Math.round(one.end * 10) / 10, one.strength]);

describe("the colour look", () => {
  it("goes over the whole video, keeps its strength when it is changed for another, and comes off", () => {
    const warm = after(doc(), setWholeLook(doc(), "warm_film"));
    expect(warm.look).toEqual({ name: "warm_film" });
    const softer = after(warm, setLookStrength(warm, null, 0.5));
    const other = after(softer, setWholeLook(softer, "vintage"));
    expect(other.look).toEqual({ name: "vintage", strength: 0.5 });
    expect(setWholeLook(other, "vintage")).toBeNull();
    expect(after(other, setWholeLook(other, null)).look).toBeUndefined();
    expect(setWholeLook(doc(), null)).toBeNull();
  });

  it("goes over a stretch, across a cut, and replaces what it overlaps", () => {
    const one = after(doc(), setStretchLook(doc(), 2, 6, "cinema"));
    // One more, that starts where the first ends: neighbours are both kept.
    const two = after(one, setStretchLook(one, 6, 12, "mono"));
    expect(where(two)).toEqual([["cinema", 2, 6, 1], ["mono", 6, 12, 1]]);
    // (Over the cut at 9.4 s, and ending at it.)
    expect(where(after(doc(), setStretchLook(doc(), 5, 9.4, "clean")))).toEqual([["clean", 5, 9.4, 1]]);
    const over = after(two, setStretchLook(two, 4, 8, "moody"));
    expect(where(over)).toEqual([["moody", 4, 8, 1]]);
    expect(setStretchLook(over, 4, 8, "moody")).toBeNull();
    expect(setStretchLook(over, 4, 4.2, "mono")).toBeNull();
    expect(where(after(over, setStretchLook(over, 0, 19, null)))).toEqual([]);
    const softer = after(over, setLookStrength(over, lookStretches(over)[0]!.id, 0.4));
    expect(where(softer)).toEqual([["moody", 4, 8, 0.4]]);
  });

  it("is over all of the video or over parts of it, never both", () => {
    const whole = after(doc(), setWholeLook(doc(), "vintage"));
    const part = after(whole, setStretchLook(whole, 1, 5, "mono"));
    expect(part.look).toBeUndefined();
    expect(where(part)).toEqual([["mono", 1, 5, 1]]);
    const back = after(part, setWholeLook(part, "clean"));
    expect(back.effects ?? {}).toEqual({});
    expect(back.look).toEqual({ name: "clean" });
  });

  it("works where the parts have been moved, and reaches the export's clip file", () => {
    const moved = after(doc(), move(doc(), "s2", 0));
    const made = after(moved, setStretchLook(moved, 5, 14, "warm_film"));
    expect(where(made)).toEqual([["warm_film", 5, 14, 1]]);
    const { clip } = toClipFile(made, { key: "k", origin: "t", title: "Clip", language: "en", transcript: "t", width: 1920, height: 1080, duration: 120 });
    expect((clip as { effects: { kind: string }[] }).effects.filter((effect) => effect.kind === "look").length).toBeGreaterThan(0);
  });

  it("says in plain words that there are too many", () => {
    let now = doc();
    for (let n = 0; n < 8; n++) now = after(now, setStretchLook(now, n * 2, n * 2 + 1, "mono"));
    const made = applyPatch(now, setStretchLook(now, 17, 18, "mono"), { reorder: true });
    expect(made.ok).toBe(false);
    if (!made.ok) expect(limitSaid(made.errors[0]!.message)).toMatch(/too many parts with their own colour look/);
  });
});
