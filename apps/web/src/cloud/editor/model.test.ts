import { applyPatch, hookPatch, hookSeconds, insertBrollPatch, type EditDoc, type Patch } from "@editdoc/index.ts";
import { describe, expect, it } from "vitest";
import { bounds, clock, highlight, highlighted, limitSaid, lowerForPreview, momentAt, move, partAt, partOf, parts, previewClip, punches, punchIn, PUNCH, remove, setTitle, setWord, split, trim, wordAt, wordsOf } from "./model";
import { sampleDoc } from "./sample";

const doc = () => sampleDoc("a-clip");
/** The document with a change made to it, which has to be one the check takes. */
function after(from: EditDoc, patch: Patch | null): EditDoc {
  expect(patch).not.toBeNull();
  const made = applyPatch(from, patch, { reorder: true });
  if (!made.ok) throw new Error(JSON.stringify(made.errors));
  return made.doc;
}
const spans = (from: EditDoc) => parts(from).map((part) => [part.in, part.out]);

describe("the editor's changes to a document", () => {
  it("cuts a part in two where the player is, without changing the video", () => {
    const made = after(doc(), split(doc(), 4));
    expect(spans(made)).toEqual([[10, 14], [14, 19.4], [20.2, 29.8]]);
    expect(previewClip(made).kept).toEqual(previewClip(doc()).kept);
  });

  it("leaves the player in the second half, so that deleting right after cutting takes that one", () => {
    // Rounded to the nearest millisecond this cut would land after the player.
    const t = 4.0006;
    const made = after(doc(), split(doc(), t));
    expect(partAt(made, t).id).toBe("s3");
    expect(partOf(made, momentAt(doc(), t))!.part.id).toBe("s3");
    expect(spans(after(made, remove(made, partAt(made, t).id)))).toEqual([[10, 14], [20.2, 29.8]]);
    // A player that says it is a hair before the cut is still after it.
    expect(partAt(made, 3.999).id).toBe("s3");
    expect(partAt(made, 3.9).id).toBe("s1");
  });

  it("finds the part a moment of the source is in, after other changes", () => {
    const made = after(doc(), remove(doc(), "s1"));
    expect(partOf(made, momentAt(doc(), 12))).toMatchObject({ part: { id: "s2" } });
    expect(partOf(made, momentAt(doc(), 4))).toBeNull();
  });

  // What the media endpoint answers: the transcript around the clip. The sample's own words start at 10.2.
  const heard = [
    { s: 8.6, e: 8.9, text: "so" },
    { s: 9.3, e: 9.7, text: "listen" },
    { s: 9.75, e: 9.9, text: "\u0007" },
    { s: 10.21, e: 10.5, text: "Most" },
    { s: 29.9, e: 30.3, text: "right" },
    { s: 31, e: 31.4, text: "after" },
  ];

  it("gives a part made longer the words heard there, in the preview and the export", () => {
    const earlier = after(doc(), trim(doc(), "s1", "in", 9, heard));
    expect(wordsOf(earlier, parts(earlier)[0]!).slice(0, 2).map(([, word]) => word.text)).toEqual(["listen", "Most"]);
    // The clip's own "Most" is not said twice, and what was not stretched over is left out.
    expect(Object.keys(earlier.captions.words)).toHaveLength(Object.keys(doc().captions.words).length + 1);
    expect((previewClip(earlier) as unknown as { words: { text: string }[] }).words.map((word) => word.text)).toContain("listen");

    const later = after(doc(), trim(doc(), "s2", "out", 30.5, heard));
    expect(wordsOf(later, parts(later)[1]!).at(-1)![1]).toEqual({ s: 29.9, e: 30.3, text: "right" });
    expect(later.captions.words.h31000).toBeUndefined();

    // Cut back and stretched again: they are there already. Made shorter: nothing is added.
    const back = after(earlier, trim(earlier, "s1", "in", 10, heard));
    expect(trim(back, "s1", "in", 9, heard)).not.toHaveProperty("captions");
    expect(trim(doc(), "s1", "out", 18, heard)).not.toHaveProperty("captions");
  });

  it("leaves out words the document would not take, instead of refusing the stretch", () => {
    const crowd = Array.from({ length: 60 }, (_, index) => ({ s: 8 + index * 0.01, e: 8 + index * 0.01, text: `w${index}` }));
    const made = after(doc(), trim(doc(), "s1", "in", 7, [...crowd, { s: 7.5, e: 7.2, text: "x".repeat(101) }]));
    expect(Object.keys(made.captions.words).filter((key) => key.startsWith("h"))).toHaveLength(20);
  });

  it("does not cut off a sliver", () => {
    expect(split(doc(), 0.1)).toBeNull();
    expect(split(doc(), 9.3)).toBeNull();
  });

  it("takes a part out, but never the last one", () => {
    const made = after(doc(), remove(doc(), "s1"));
    expect(spans(made)).toEqual([[20.2, 29.8]]);
    expect(remove(made, "s2")).toBeNull();
    expect(remove(doc(), "nothing")).toBeNull();
  });

  it("takes a part out that an item named", () => {
    const named = doc();
    named.effects = { e1: { kind: "shake", from: { src: 12, seg: "s1" }, to: { src: 13, seg: "s1" } } };
    named.audio = { sfx: { x1: { name: "pop", at: { src: 12, seg: "s1" } } } };
    const made = after(named, remove(named, "s1"));
    expect(made.effects!.e1!.from).toEqual({ src: 12 });
    expect(made.audio!.sfx!.x1!.at).toEqual({ src: 12 });
  });

  it("moves a start or an end as far as the part next to it, and no further", () => {
    expect(bounds(doc(), "s1")).toEqual({ low: 0, high: 20.2 });
    expect(spans(after(doc(), trim(doc(), "s1", "out", 25)))[0]).toEqual([10, 20.2]);
    expect(spans(after(doc(), trim(doc(), "s2", "in", 0)))[1]).toEqual([19.4, 29.8]);
    expect(spans(after(doc(), trim(doc(), "s1", "in", 12.3456)))[0]).toEqual([12.346, 19.4]);
    expect(spans(after(doc(), trim(doc(), "s1", "in", 99)))[0]).toEqual([19.2, 19.4]);
    expect(trim(doc(), "s1", "out", 19.4)).toBeNull();
  });

  it("changes what a word says, takes it out of the captions, and puts it back", () => {
    const changed = after(doc(), setWord(doc(), "w1", "  Many "));
    expect(changed.captions.words.w1).toMatchObject({ text: "Most", show: "Many" });
    const hidden = after(changed, setWord(changed, "w1", ""));
    expect(hidden.captions.words.w1!.hidden).toBe(true);
    const back = after(hidden, setWord(hidden, "w1", "Most"));
    expect(back.captions.words.w1).toEqual(doc().captions.words.w1);
    expect(setWord(doc(), "w1", "Most")).toBeNull();
    expect(setWord(doc(), "gone", "x")).toBeNull();
  });

  it("sets the title, a line for each line, and an empty box is no title", () => {
    expect(after(doc(), setTitle(doc(), "One\n\n Two words ")).title).toEqual({ lines: ["One", "Two words"], highlight: [1] });
    expect(after(doc(), setTitle(doc(), "Alone")).title!.highlight).toEqual([]);
    const none = after(doc(), setTitle(doc(), "  "));
    expect(none.title).toBeUndefined();
    expect(previewClip(none).recipe!.title).toEqual({ mode: "off" });
    expect(setTitle(doc(), "Start before you are ready")).toBeNull();
  });

  it("draws the title, and what else the document cannot say, as the clip was made: as the export does", () => {
    const made = { name: "podcast_punch", captions: { mode: "phrase", words: 3, anim: "popin" }, title: { mode: "bar", emoji: "skull" }, ending: { fade_out: 1 }, best_first: true };
    const drawn = lowerForPreview(doc(), made as never).clip.recipe!;
    expect(drawn.title).toEqual({ mode: "bar", emoji: "skull" });
    expect(drawn.captions).toMatchObject({ mode: "phrase", words: 3 });
    // What the document says wins.
    expect([drawn.name, drawn.captions!.anim, drawn.ending, drawn.best_first]).toEqual(["edit", undefined, undefined, undefined]);
    const none = after(doc(), setTitle(doc(), " "));
    expect(lowerForPreview(none, made as never).clip.recipe!.title).toEqual({ mode: "off" });
    // A clip made with no title that is given one has the caption style's own.
    expect(lowerForPreview(doc(), { ...made, title: { mode: "off" } } as never).clip.recipe!.title).toBeUndefined();
  });

  it("lists the words of each part", () => {
    const [first, second] = parts(doc());
    expect(wordsOf(doc(), first!)[0]![1].text).toBe("Most");
    expect(wordsOf(doc(), second!)[0]![1].text).toBe("Do");
  });

  it("does not list a word that starts where a part ends, also a hair before it", () => {
    const made = doc();
    made.captions.words.edge = { s: 19.4 - 1e-14, e: 19.8, text: "like," };
    expect(wordsOf(made, parts(made)[0]!).map(([id]) => id)).not.toContain("edge");
  });

  it("puts a part in another place, and the captions and the export follow", () => {
    const moved = after(doc(), move(doc(), "s2", 0));
    expect(parts(moved).map((part) => [part.id, Math.round(part.start * 10) / 10])).toEqual([["s2", 0], ["s1", 9.6]]);
    expect(previewClip(moved).kept).toEqual([{ start: 20.2, end: 29.8 }, { start: 10, end: 19.4 }]);
    expect(wordsOf(moved, parts(moved)[0]!)[0]![1].text).toBe("Do");
    // Moved back, it is the clip it was.
    expect(previewClip(after(moved, move(moved, "s2", 1))).kept).toEqual(previewClip(doc()).kept);
    // A place past an end is that end; where it already is, or a part that is not there, is no change.
    expect(move(doc(), "s1", 9)).toEqual({ video: { order: ["s2", "s1"] } });
    expect([move(doc(), "s1", 0), move(doc(), "s1", -3), move(doc(), "s9", 1)]).toEqual([null, null, null]);
  });

  it("gives the part that is no longer first the move every cut makes", () => {
    const made = doc();
    made.video.segments.s2!.transition = { kind: "dissolve" };
    const moved = after(made, move(made, "s2", 0));
    expect(moved.video.segments.s1!.transition).toEqual({ kind: "dissolve" });
    expect(previewClip(moved).recipe!.cuts).toBe("dissolve");
  });

  it("says the document's limits in plain words", () => {
    // 22 parts, every one before the one that was said earlier: more moves back than a video may have.
    const many = doc();
    many.assets.main!.duration = 200;
    const ids = Array.from({ length: 22 }, (_, at) => `m${at}`);
    many.video = { order: [...ids].reverse(), segments: Object.fromEntries(ids.map((id, at) => [id, { asset: "main", in: 10 + at * 2, out: 11 + at * 2 }])) };
    const refused = applyPatch(many, { title: null }, { reorder: true });
    expect(refused.ok).toBe(false);
    expect(refused.ok ? "" : limitSaid(refused.errors[0]!.message)).toMatch(/moved around too much/);
    expect(limitSaid("at most 5 segments can begin in one second")).toMatch(/very short parts/);
    expect(limitSaid("the video must be at most 10 minutes long")).toMatch(/at most 10 minutes/);
    expect(limitSaid("must be a number")).toBeNull();
  });

  it("writes times as a player does", () => {
    expect([clock(0), clock(7.34), clock(61.25), clock(-1)]).toEqual(["0:00.0", "0:07.3", "1:01.3", "0:00.0"]);
  });
});

describe("b-roll on the editor's timeline", () => {
  const footage = { kind: "video" as const, width: 1080, height: 1920, duration: 6, fps: 30 };

  it("puts new footage at the start of the word being said, and lowers it for the preview", () => {
    const at = wordAt(doc(), 0.1);
    expect(at.word).not.toBeNull();
    const made = after(doc(), insertBrollPatch(doc(), "broll_a", footage, at.t));
    const [insert] = (previewClip(made) as unknown as { overlays: { asset: string; kind: string; start: number; end: number }[] }).overlays;
    expect(insert).toMatchObject({ asset: "broll_a", kind: "video" });
    // The preview places it by seconds of the source.
    expect(insert!.start).toBeCloseTo(made.video.segments.s1!.in + at.t, 2);
    expect(insert!.end - insert!.start).toBeCloseTo(2.5, 2);
  });

  it("has no word to offer after the last one", () => {
    expect(wordAt(doc(), 1000)).toEqual({ t: 1000, word: null });
  });
});

describe("the clean look's changes", () => {
  it("keeps the opening words on as long as they were, three seconds for new ones of a clean video", () => {
    const clean = after(doc(), { motionStyle: { look: "clean", accent: "#ffe23d", fonts: "bold" } });
    expect([hookSeconds(doc()), hookSeconds(clean)]).toEqual([2, 3]);
    const made = after(clean, hookPatch(clean, "Start before you are ready"));
    expect(made.texts!.hook!.to).toEqual({ t: 3 });
    expect(after(made, hookPatch(made, "Start now")).texts!.hook!.to).toEqual({ t: 3 });
  });

  it("adds a punch-in on a word, not over another, and lists them as they play", () => {
    const made = after(doc(), punchIn(doc(), 4));
    const [one] = punches(made);
    expect(Object.values(made.zooms!).at(-1)!.keys).toEqual([{ at: 0, scale: PUNCH }]);
    // (The word being said then began a little before.)
    expect(one!.t).toBeGreaterThan(3);
    expect(one!.t).toBeLessThanOrEqual(4 + 0.02);
    expect(punchIn(made, one!.t + 0.5)).toBeNull();
    // One before it ends where it begins.
    const two = after(made, punchIn(made, 1));
    expect(punches(two).map((punch) => punch.t)).toEqual([...punches(two).map((punch) => punch.t)].sort((a, b) => a - b));
    expect(punches(two)).toHaveLength(2);
    expect(previewClip(two).zooms.filter((step) => step.zoom === PUNCH).length).toBeGreaterThan(0);
  });

  it("highlights words wherever they are said and lets them go", () => {
    const made = after(doc(), highlight(doc(), Object.keys(doc().captions.words).slice(0, 2), true));
    expect(highlighted(made, Object.keys(doc().captions.words).slice(0, 2))).toBe(true);
    expect(highlight(made, Object.keys(doc().captions.words).slice(0, 2), true)).toBeNull();
    const off = after(made, highlight(made, Object.keys(doc().captions.words).slice(0, 2), false));
    expect(highlighted(off, Object.keys(doc().captions.words).slice(0, 1))).toBe(false);
  });
});
