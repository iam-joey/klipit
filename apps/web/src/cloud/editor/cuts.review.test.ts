// Security and edge-case review of cutting by the words (SECURITY-REVIEW-transcript.md). All hold today but "M1", which
// fails until it is fixed.
import { describe, expect, it } from "vitest";
import { applyPatch, merge, parseEditDoc, type EditDoc, type Patch } from "@editdoc/index.ts";
import { bringBack, cutAgain, cutWords, isOut, setStrength } from "./cuts";
import { parts, remove, split, trim } from "./model";
import { sampleDoc } from "./sample";

const sample = () => sampleDoc("e1");
const spans = (doc: EditDoc) => parts(doc).map((part) => [part.in, part.out]);
const apply = (doc: EditDoc, patch: Patch | null): EditDoc => {
  const result = applyPatch(doc, patch!, { reorder: true });
  if (!result.ok) throw new Error(JSON.stringify(result.errors));
  return result.doc;
};

describe("M1: changing the strength brings back nothing the person removed themselves", () => {
  // The repeat at 23.78 to 24.8 is taken only at "strong": at "normal" it was never cut by the setting.
  it("after trimming the start of a part", () => {
    const doc = apply(sample(), trim(sample(), "s2", "in", 24.7));
    const lighter = apply(doc, setStrength(doc, "light"));
    expect(spans(lighter)).toEqual(spans(doc));
  });

  it("after deleting a part", () => {
    const halves = apply(sample(), split(sample(), 9.4 + (24.8 - 20.2)));
    const doc = apply(halves, remove(halves, "s2"));
    const lighter = apply(doc, setStrength(doc, "light"));
    expect(spans(lighter)).toEqual(spans(doc));
  });
});

describe("any run of cuts and switches", () => {
  it("is taken by the validator, is undone exactly, and never re-cuts by strength what was brought back", () => {
    let seed = 7;
    const random = (n: number) => (seed = (seed * 48271) % 2147483647) % n;
    for (let run = 0; run < 40; run++) {
      let doc = sample();
      const kept = new Set<string>();
      for (let step = 0; step < 12; step++) {
        const records = Object.keys(doc.cuts ?? {});
        const words = Object.keys(doc.captions.words);
        const record = records[random(records.length)]!;
        const which = random(4);
        const from = random(words.length);
        const patch =
          which === 0 ? setStrength(doc, (["light", "normal", "strong"] as const)[random(3)]!)
          : which === 1 ? bringBack(doc, record)
          : which === 2 ? cutAgain(doc, record)
          : (cutWords(doc, words.slice(from, from + 1 + random(3)))?.patch ?? null);
        if (!patch) continue;
        const result = applyPatch(doc, patch, { reorder: true });
        if (!result.ok) continue;
        expect(parseEditDoc(result.doc, { reorder: true }).ok).toBe(true);
        const undone = merge(result.doc as unknown as Record<string, unknown>, result.inverse).doc;
        expect({ ...undone, rev: doc.rev }).toEqual({ ...doc });
        if (which === 1) kept.add(record);
        if (which === 2 || which === 3) kept.clear();
        doc = result.doc;
        // What was brought back stays in through every change of strength.
        for (const id of kept) expect(isOut(doc, doc.cuts![id]!)).toBe(false);
      }
    }
  });
});

describe("limits", () => {
  it("refuses records that are out of range, too many, or under a reserved name", () => {
    const cut = { in: 12, out: 13, reason: "hand" as const };
    for (const cuts of [
      { c1: { ...cut, in: -1 } },
      { c1: { ...cut, out: 121 } },
      { c1: { ...cut, out: Number.POSITIVE_INFINITY } },
      { c1: { ...cut, asset: "constructor" } },
      Object.fromEntries(Array.from({ length: 2001 }, (_, n) => [`c${n}`, cut])),
    ]) {
      expect(parseEditDoc({ ...sample(), cuts }).ok).toBe(false);
    }
    expect(applyPatch(sample(), JSON.parse('{"cuts":{"__proto__":{"in":1,"out":2,"reason":"hand"}}}')).ok).toBe(false);
  });
});
