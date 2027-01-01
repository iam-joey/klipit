// Cutting on documents as the engine writes them when it makes a whole recording tight (`crates/engine/src/tighten`): fixtures/tightened.json holds
// what it made of one made-up talk at each strength. The switch here has to arrive at the engine's own parts.

import { describe, expect, it } from "vitest";
import { applyPatch, parseEditDoc, type EditDoc, type Patch } from "@editdoc/index.ts";
import { bringBack, cutAgain, cutsTold, setStrength } from "./cuts";
import made from "./fixtures/tightened.json";
import { parts, previewClip, remove, trim } from "./model";

const STRENGTHS = ["light", "normal", "strong"] as const;
const read = (strength: (typeof STRENGTHS)[number]): EditDoc => {
  const parsed = parseEditDoc(structuredClone(made[strength]), { reorder: true });
  if (!parsed.ok) throw new Error(JSON.stringify(parsed.errors));
  return parsed.doc;
};
const apply = (doc: EditDoc, patch: Patch | null): EditDoc => {
  const result = applyPatch(doc, patch!, { reorder: true });
  if (!result.ok) throw new Error(JSON.stringify(result.errors));
  return result.doc;
};
const spans = (doc: EditDoc) => parts(doc).map((part) => [part.in, part.out]);

describe("a recording the engine made tight", () => {
  it.each(STRENGTHS.flatMap((from) => STRENGTHS.filter((to) => to !== from).map((to) => [from, to] as const)))("switched from %s to %s has the engine's parts", (from, to) => {
    const doc = apply(read(from), setStrength(read(from), to));
    expect(spans(doc)).toEqual(spans(read(to)));
    expect(() => previewClip(doc)).not.toThrow();
  });

  it("comes back to where it was after every switch in turn", () => {
    let doc = read("normal");
    for (const strength of ["strong", "light", "strong", "normal", "light", "normal"] as const) doc = apply(doc, setStrength(doc, strength));
    expect(spans(doc)).toEqual(spans(read("normal")));
  });

  it("tells of every cut in force, and each can be brought back and cut again", () => {
    const doc = read("strong");
    const told = cutsTold(doc);
    expect(told).toHaveLength(Object.keys(doc.cuts!).length);
    expect(told.every((one) => one.out)).toBe(true);
    for (const { id } of told) {
      const back = apply(doc, bringBack(doc, id));
      expect(cutsTold(back).find((one) => one.id === id)).toMatchObject({ out: false });
      expect(() => previewClip(back)).not.toThrow();
      // (One that lies over another that stays may not leave the video again alone.)
      const patch = cutAgain(back, id);
      if (patch) expect(cutsTold(apply(back, patch)).find((one) => one.id === id)).toMatchObject({ out: true });
    }
  });

  it("gives nothing back beside a part that was deleted or trimmed", () => {
    for (let index = 0; index < parts(read("strong")).length; index++) {
      const start = read("strong");
      const part = parts(start)[index]!;
      for (const patch of [remove(start, part.id), trim(start, part.id, "in", part.in + 0.25), trim(start, part.id, "out", part.out - 0.25)]) {
        if (!patch) continue;
        const doc = apply(start, patch);
        for (const strength of ["normal", "light"] as const) {
          const lighter = apply(doc, setStrength(doc, strength));
          // Nothing of the part that was taken, or of what was trimmed off it, is shown again.
          const left = doc.video.segments[part.id];
          const gone = left
            ? [
                [part.in, left.in],
                [left.out, part.out],
              ]
            : [[part.in, part.out]];
          for (const [from, to] of gone) {
            for (const [a, b] of spans(lighter)) expect(Math.min(b!, to!) - Math.max(a!, from!)).toBeLessThanOrEqual(0.001);
          }
        }
      }
    }
  });
});
