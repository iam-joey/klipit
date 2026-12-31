import { describe, expect, it } from "vitest";
import { applyPatch, parseEditDoc, type EditDoc, type Patch, type SpeechCut } from "@editdoc/index.ts";
import { bringBack, cutAgain, cutsTold, cutWords, isOut, setStrength } from "./cuts";
import { parts } from "./model";
import { sampleDoc } from "./sample";

const sample = () => sampleDoc("e1");
const apply = (doc: EditDoc, patch: Patch | null): EditDoc => {
  expect(patch).not.toBeNull();
  const result = applyPatch(doc, patch!, { reorder: true });
  if (!result.ok) throw new Error(JSON.stringify(result.errors));
  expect(parseEditDoc(result.doc).ok).toBe(true);
  return result.doc;
};
const spans = (doc: EditDoc) => parts(doc).map((part) => [part.in, part.out]);
const id = (doc: EditDoc, text: string) => Object.entries(doc.captions.words).find(([, word]) => word.text === text)![0];
const ids = (doc: EditDoc, ...texts: string[]) => texts.map((text) => id(doc, text));
const withCuts = (cuts: Record<string, SpeechCut>): EditDoc => ({ ...sample(), cuts });

describe("cutting words", () => {
  it("takes a run of words out of the middle of a part, with a record of it", () => {
    const doc = sample();
    const made = cutWords(doc, ids(doc, "people", "think"))!;
    const cut = apply(doc, made.patch);
    expect(cut.video.order).toHaveLength(3);
    const record = Object.values(cut.cuts!).find((one) => one.reason === "hand")!;
    expect(record.level).toBeUndefined();
    expect(spans(cut)[0]).toEqual([10, record.in]);
    expect(spans(cut)[1]).toEqual([record.out, 19.4]);
    expect(isOut(cut, record)).toBe(true);
    expect(made.at).toBeCloseTo(record.in - 10);
    // The words stay in the document: only the video leaves them out.
    expect(cut.captions.words).toEqual(doc.captions.words);
  });

  it("takes words at the start of a part up to where the next word begins", () => {
    const doc = sample();
    const cut = apply(doc, cutWords(doc, ids(doc, "Most"))!.patch);
    const second = cut.captions.words[id(cut, "people")]!;
    expect(cut.video.order).toEqual(["s1", "s2"]);
    expect(cut.video.segments.s1!.in).toBeGreaterThan(10);
    expect(cut.video.segments.s1!.in).toBeLessThanOrEqual(second.s);
  });

  it("makes two runs of two records", () => {
    const doc = sample();
    const cut = apply(doc, cutWords(doc, ids(doc, "Most", "comes"))!.patch);
    expect(Object.values(cut.cuts!).filter((one) => one.reason === "hand")).toHaveLength(2);
  });

  it("never leaves no video, and takes nothing for nothing", () => {
    const doc = sample();
    expect(cutWords(doc, Object.keys(doc.captions.words))).toBeNull();
    expect(cutWords(doc, [])).toBeNull();
  });
});

describe("bringing a cut back", () => {
  it("joins the two halves again and keeps the record", () => {
    const doc = sample();
    const cut = apply(doc, cutWords(doc, ids(doc, "people", "think"))!.patch);
    const made = Object.keys(cut.cuts!).find((one) => cut.cuts![one]!.reason === "hand")!;
    const back = apply(cut, bringBack(cut, made));
    expect(back.video).toEqual(doc.video);
    expect(back.cuts![made]!.keep).toBe(true);
    const again = apply(back, cutAgain(back, made));
    expect(spans(again)).toEqual(spans(cut));
    expect(again.cuts![made]!.keep).toBeUndefined();
  });

  it("gives back the pause between two parts", () => {
    const back = apply(sample(), bringBack(sample(), "c1"));
    expect(spans(back)).toEqual([[10, 29.8]]);
  });

  it("makes a part of its own of a stretch that nothing touches", () => {
    const doc = withCuts({ c1: { in: 40, out: 42, reason: "retake" } });
    const back = apply(doc, bringBack(doc, "c1", [{ s: 40.2, e: 40.6, text: "Again" }]));
    expect(spans(back)).toEqual([
      [10, 19.4],
      [20.2, 29.8],
      [40, 42],
    ]);
    expect(Object.values(back.captions.words).map((word) => word.text)).toContain("Again");
  });
});

describe("how much to cut", () => {
  it("takes what the stronger setting takes, and gives it back", () => {
    const strong = apply(sample(), setStrength(sample(), "strong"));
    expect(strong.cutStrength).toBe("strong");
    expect(spans(strong)).toEqual([
      [10, 19.4],
      [20.2, 23.78],
      [24.8, 29.8],
    ]);
    const normal = apply(strong, setStrength(strong, "normal"));
    expect(spans(normal)).toEqual(spans(sample()));
  });

  it("leaves alone what was brought back, and what the person cut", () => {
    const doc = sample();
    const kept = apply(doc, bringBack(doc, "c1"));
    const strong = apply(kept, setStrength(kept, "strong"));
    expect(spans(strong)).toEqual([
      [10, 23.78],
      [24.8, 29.8],
    ]);
    const hand = apply(doc, cutWords(doc, ids(doc, "think"))!.patch);
    const light = apply(hand, setStrength(hand, "light"));
    expect(spans(light)).toEqual(spans(hand));
  });

  it("gives back two cuts that touch, though only one of them has a part beside it", () => {
    const doc = withCuts({ a: { in: 29.8, out: 31, reason: "filler", level: "strong" }, b: { in: 31, out: 32, reason: "pause", level: "strong" } });
    doc.cutStrength = "strong";
    doc.video.segments.s3 = { asset: "main", in: 32, out: 34 };
    doc.video.order.push("s3");
    // The first of the two is beside a pause that stays out.
    doc.cuts!.p = { in: 28, out: 29.8, reason: "pause", level: "light" };
    doc.video.segments.s2 = { asset: "main", in: 20.2, out: 28 };
    const normal = apply(doc, setStrength(doc, "normal"));
    expect(spans(normal)).toEqual([
      [10, 19.4],
      [20.2, 28],
      [29.8, 34],
    ]);
  });

  it("does nothing for the setting it is at", () => {
    expect(setStrength(sample(), "normal")).toBeNull();
  });

  it("makes what it can when a cut would be refused", () => {
    // Six cuts inside one second: more than a document may have.
    const cuts = Object.fromEntries([0, 1, 2, 3, 4, 5, 6].map((n) => [`x${n}`, { in: 11 + n * 0.14, out: 11.02 + n * 0.14, reason: "filler", level: "strong" }])) as Record<string, SpeechCut>;
    const doc = withCuts(cuts);
    const strong = apply(doc, setStrength(doc, "strong"));
    expect(strong.video.order.length).toBeGreaterThan(2);
  });
});

describe("what was cut", () => {
  it("tells of what is out and what was brought back, in order, with where it is", () => {
    const doc = sample();
    expect(cutsTold(doc).map((one) => [one.id, one.out, one.words, Math.round(one.at * 10) / 10])).toEqual([["c1", true, "", 9.4]]);
    const strong = apply(doc, setStrength(doc, "strong"));
    expect(cutsTold(strong).map((one) => [one.id, one.words])).toEqual([
      ["c1", ""],
      ["c2", "Only two."],
    ]);
  });
});
