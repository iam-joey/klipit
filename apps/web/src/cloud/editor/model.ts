// What the editor's buttons mean, as changes (JSON Merge Patches) to the document, and what the preview draws from it. Nothing here touches the page.

import { layout, MOST_SECONDS, PER_SECOND, segmentAt, toClipFile, type Anchor, type EditDoc, type Patch, type Placed, type Segment, type Word } from "@editdoc/index.ts";
import type { PreviewClip } from "../../lib/studio";
import type { EditMedia } from "./edits";

/** The shortest a part is left by these buttons, in seconds (the document itself allows a little less). */
export const LEAST = 0.2;

const round = (seconds: number) => Math.round(seconds * 1000) / 1000;
/** Down to the millisecond: a cut must never land after the moment it was made at. */
const down = (seconds: number) => Math.floor(seconds * 1000 + 1e-6) / 1000;
/** A player this close before a cut counts as after it (a video does not say its time to the last digit). */
const HAIR = 0.02;

/** The parts of the clip as they play: each with where it is in the finished video. */
export const parts = (doc: EditDoc): Placed[] => layout(doc, { frames: false }).segments;

/** The part the player is in at `t` seconds of the clip. */
export const partAt = (doc: EditDoc, t: number): Placed => segmentAt(layout(doc, { frames: false }), t + HAIR)!;

/** The moment of the source the player shows at `t`: it stays the same moment whatever is changed before the change is made. */
export function momentAt(doc: EditDoc, t: number): number {
  const part = partAt(doc, t);
  return part.in + Math.max(0, t - part.start);
}

/** The part a moment of the source is in now, and where the player is in the clip when it shows it; null when it was taken out. */
export function partOf(doc: EditDoc, moment: number): { part: Placed; t: number } | null {
  const all = parts(doc);
  const part = all.find((one) => one.in - HAIR <= moment && moment < one.out - HAIR) ?? all.find((one) => one.in <= moment && moment <= one.out);
  return part ? { part, t: part.start + Math.max(0, moment - part.in) } : null;
}

type Recipe = NonNullable<PreviewClip["recipe"]>;

/** The style the export draws the edit in: that of the clip as it was made, but for what the document says (clipkit-step `edit.rs` `style`). */
function exported(made: Recipe, said: Recipe): Recipe {
  const title = said.title?.mode === "off" ? said.title : made.title?.mode === "off" ? undefined : made.title;
  const captions = { ...made.captions, off: said.captions?.off, anim: said.captions?.anim, place: said.captions?.place };
  return { ...made, name: said.name, captions, title, brand: said.brand, ending: said.ending, size: said.size, cuts: said.cuts, best_first: said.best_first };
}

/** The clip the preview draws: the document through the same lowering the export uses, in the style of the clip it was made from (`made`). */
export function lowerForPreview(doc: EditDoc, made?: Recipe): { clip: PreviewClip; motion: string[] } {
  const main = doc.assets[parts(doc)[0]!.asset]!;
  // `file`: the inserts and the logo are lowered too, for the preview to draw; one with no link is left out there.
  const { clip, motion } = toClipFile(doc, { key: doc.id, origin: "preview", title: "Clip", language: "en", transcript: "preview", width: main.width!, height: main.height!, duration: main.duration!, file: () => true });
  const drawn = clip as unknown as PreviewClip;
  return { clip: made ? { ...drawn, recipe: exported(made, drawn.recipe!) } : drawn, motion };
}

export const previewClip = (doc: EditDoc): PreviewClip => lowerForPreview(doc).clip;

/** Where footage added now goes: the start of the word said at `t`, or of the next one, and that word; `t` itself when none is left. */
export function wordAt(doc: EditDoc, t: number): { t: number; word: string | null } {
  const moment = momentAt(doc, t);
  const main = parts(doc)[0]!.asset;
  const words = Object.values(doc.captions.words)
    .filter((word) => (word.asset ?? main) === main && word.e > moment + HAIR)
    .sort((a, b) => a.s - b.s);
  for (const word of words) {
    const found = partOf(doc, word.s);
    if (found) return { t: found.t, word: word.show ?? word.text };
  }
  return { t, word: null };
}

export function freeId(taken: Record<string, unknown>, prefix: string): string {
  let n = Object.keys(taken).length + 1;
  while (Object.hasOwn(taken, `${prefix}${n}`)) n++;
  return `${prefix}${n}`;
}

/** Cuts the part at `t` in two. Nothing changes in the video until one of the two is deleted or trimmed. */
export function split(doc: EditDoc, t: number): Patch | null {
  const part = partAt(doc, t);
  const at = down(part.in + (t - part.start));
  if (at - part.in < LEAST || part.out - at < LEAST) return null;
  const id = freeId(doc.video.segments, "s");
  const { volume } = doc.video.segments[part.id]!;
  return {
    video: {
      order: doc.video.order.flatMap((one) => (one === part.id ? [one, id] : [one])),
      segments: { [part.id]: { out: at }, [id]: { asset: part.asset, in: at, out: part.out, ...(volume === undefined ? {} : { volume }) } },
    },
  };
}

/** The changes that unpin from parts that are gone whatever said it meant one of two showings of a moment: it cannot name a part that is not there. */
export function unpin(doc: EditDoc, gone: string[]): Patch {
  const patch: Patch = {};
  const unhinted = (items: Record<string, object> | undefined, ends: string[]) => {
    const changes = Object.entries(items ?? {}).flatMap(([key, item]) => {
      const lost = ends.filter((end) => {
        const seg = (item as Record<string, { seg?: string } | undefined>)[end]?.seg;
        return seg !== undefined && gone.includes(seg);
      });
      return lost.length ? [[key, Object.fromEntries(lost.map((end) => [end, { seg: null }]))] as const] : [];
    });
    return changes.length ? Object.fromEntries(changes) : null;
  };
  for (const name of ["effects", "zooms", "overlays", "texts", "motion"] as const) {
    const changes = unhinted(doc[name], ["from", "to"]);
    if (changes) patch[name] = changes;
  }
  const sounds = unhinted(doc.audio?.sfx, ["at"]);
  if (sounds) patch.audio = { sfx: sounds };
  return patch;
}

/** The move the clip's cuts make, when they all make the same one: a new cut makes it too, or the export could not draw it. */
export function movedLike(video: { order: string[]; segments: Record<string, Segment> }): Segment["transition"] {
  const joins = video.order.slice(1).map((id) => JSON.stringify(video.segments[id]!.transition));
  return joins.every((join) => join === joins[0]) ? video.segments[video.order[1] ?? ""]?.transition : undefined;
}

/** Puts a part in another place of the video: `to` is where it is among the parts afterwards, from 0. */
export function move(doc: EditDoc, id: string, to: number): Patch | null {
  const from = doc.video.order.indexOf(id);
  const at = Math.max(0, Math.min(doc.video.order.length - 1, to));
  if (from < 0 || at === from) return null;
  const order = doc.video.order.filter((one) => one !== id);
  order.splice(at, 0, id);
  // Where every cut makes the same move, the part that is no longer first makes it too, or the export could not draw them.
  const transition = movedLike(doc.video);
  const bare = transition ? order.slice(1).filter((one) => !doc.video.segments[one]!.transition) : [];
  return { video: { order, ...(bare.length ? { segments: Object.fromEntries(bare.map((one) => [one, { transition }])) } : {}) } };
}

/** What a refusal of the document's check means to the person, when it is one of the limits they can run into; null for any other. */
export function limitSaid(message: string): string | null {
  if (/moved back more than|moved about too much/i.test(message)) return "The parts have been moved around too much for one video. Undo a move, or put a part back where it was.";
  if (/segments can begin in one second/i.test(message)) return "Too many very short parts are next to each other. Make one of them longer, or delete one.";
  if (/words can begin in one second/i.test(message)) return "That would put too many words in one second. Cut or hide some of them.";
  if (/colour looks/i.test(message)) return "That is too many parts with their own colour look. Remove one, or choose one look for the whole video.";
  if (/video must be at most/i.test(message)) return `The video can be at most ${MOST_SECONDS / 60} minutes long. Trim or delete a part first.`;
  return null;
}

/** Takes a part out. The last one stays: a clip is something. */
export function remove(doc: EditDoc, id: string): Patch | null {
  if (doc.video.order.length < 2 || !doc.video.segments[id]) return null;
  return { video: { order: doc.video.order.filter((one) => one !== id), segments: { [id]: null } }, ...unpin(doc, [id]) };
}

/** How far a part's start and end can go: to the parts next to it in the source, or to the ends of the video. */
export function bounds(doc: EditDoc, id: string): { low: number; high: number } {
  const part = doc.video.segments[id]!;
  const others = Object.entries(doc.video.segments).filter(([key, other]) => key !== id && other.asset === part.asset).map(([, other]) => other);
  return {
    low: Math.max(0, ...others.filter((other) => other.out <= part.in + 1e-9).map((other) => other.out)),
    high: Math.min(doc.assets[part.asset]!.duration!, ...others.filter((other) => other.in >= part.out - 1e-9).map((other) => other.in)),
  };
}

/** A word of the transcript around the clip, which the document may not have. */
export type Heard = NonNullable<EditMedia["words"]>[number];

/** The words heard from `from` to `to` (seconds of the source) that the captions do not have yet, as the document holds words. */
export function newWords(doc: EditDoc, asset: string, from: number, to: number, heard: Heard[]): Record<string, Word> {
  const have = Object.values(doc.captions.words).filter((word) => (word.asset ?? asset) === asset);
  const starts = have.map((word) => word.s);
  const added: Record<string, Word> = {};
  for (const { s, e, text } of heard) {
    if (!(s >= Math.max(0, from - 0.02) && s < to && s <= doc.assets[asset]!.duration!)) continue;
    // What the document's check would refuse is left out, so that one odd word cannot keep a part from being made longer.
    const said = text.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g, " ").trim();
    if (!said || [...said].length > 100 || starts.filter((start) => Math.abs(start - s) < 1).length >= PER_SECOND.words) continue;
    // Already there: the clip's own words were timed by the same ear, give or take.
    if (have.some((word) => Math.abs(word.s - s) < 0.05 || (s < word.e - 0.01 && word.s < e - 0.01))) continue;
    let key = `h${Math.round(s * 1000)}`;
    while (Object.hasOwn(doc.captions.words, key) || Object.hasOwn(added, key)) key += "x";
    added[key] = { s, e: Math.max(s, e), text: said };
    starts.push(s);
  }
  return added;
}

/**
 * Moves the start (`in`) or the end (`out`) of a part to a moment of the source, as far as it can go. A part made longer gets the words said in what it
 * grew by (`heard`), so that they are captioned in the preview and in the export.
 */
export function trim(doc: EditDoc, id: string, edge: "in" | "out", to: number, heard: Heard[] = []): Patch | null {
  const part = doc.video.segments[id];
  if (!part) return null;
  const { low, high } = bounds(doc, id);
  const value = round(edge === "in" ? Math.min(Math.max(to, low), part.out - LEAST) : Math.max(Math.min(to, high), part.in + LEAST));
  if (value === part[edge]) return null;
  const words = edge === "in" ? newWords(doc, part.asset, value, part.in, heard) : newWords(doc, part.asset, part.out, value, heard);
  return { video: { segments: { [id]: { [edge]: value } } }, ...(Object.keys(words).length ? { captions: { words } } : {}) };
}

/** The first of `items`, sorted by what `at` says of them, that is at `from` or later. */
export function firstFrom<T>(items: T[], from: number, at: (item: T) => number): number {
  let [low, high] = [0, items.length];
  while (low < high) {
    const half = (low + high) >> 1;
    if (at(items[half]!) < from) low = half + 1;
    else high = half;
  }
  return low;
}

export interface Section {
  part: Placed;
  /** The words said in the part, in the order they are said. */
  words: [string, Word][];
}

/**
 * The words of each part. The words are put in order once, however many parts there are. A word that starts where a part ends is not the part's, also when
 * the engine's sum of seconds puts its start a hair before that.
 */
export function sections(doc: EditDoc, of: Placed[] = parts(doc)): Section[] {
  const all = Object.entries(doc.captions.words).sort(([, a], [, b]) => a.s - b.s);
  return of.map((part) => {
    const words: [string, Word][] = [];
    for (let at = firstFrom(all, part.in - 0.02, ([, word]) => word.s); at < all.length && all[at]![1].s < part.out - 0.001; at++) {
      if ((all[at]![1].asset ?? part.asset) === part.asset) words.push(all[at]!);
    }
    return { part, words };
  });
}

/** The words said in a part, in the order they are said. */
export const wordsOf = (doc: EditDoc, part: Placed): [string, Word][] => sections(doc, [part])[0]!.words;

/** Changes what the caption says for a word. Nothing written takes the word out of the captions; the word as heard puts it back. */
export function setWord(doc: EditDoc, id: string, text: string): Patch | null {
  const word = doc.captions.words[id];
  if (!word) return null;
  const wanted = text.trim().replace(/\s+/g, " ");
  const change = !wanted ? { hidden: true } : { show: wanted === word.text ? null : wanted, hidden: null };
  const same = !wanted ? word.hidden === true : !word.hidden && wanted === (word.show ?? word.text);
  return same ? null : { captions: { words: { [id]: change } } };
}

/** Leaves words out of the captions, or puts them back. The sound is not changed. */
export function hideWords(doc: EditDoc, ids: string[], hidden: boolean): Patch | null {
  const words = ids.filter((id) => doc.captions.words[id] && !!doc.captions.words[id]!.hidden !== hidden);
  return words.length ? { captions: { words: Object.fromEntries(words.map((id) => [id, { hidden: hidden || null }])) } } : null;
}

/** The title, one line of the box for each line on the video; an empty box is no title. */
export function setTitle(doc: EditDoc, text: string): Patch | null {
  const lines = text.split("\n").map((line) => line.trim()).filter(Boolean).slice(0, 6);
  if (lines.join("\n") === (doc.title?.lines.join("\n") ?? "")) return null;
  if (!lines.length) return { title: null };
  const count = lines.join(" ").split(/\s+/).length;
  return { title: { lines, highlight: (doc.title?.highlight ?? []).filter((n) => n < count), short: null } };
}

/** Seconds as "0:07.3". */
export function clock(seconds: number): string {
  const tenths = Math.round(Math.max(0, seconds) * 10);
  return `${Math.floor(tenths / 600)}:${String(Math.floor(tenths / 10) % 60).padStart(2, "0")}.${tenths % 10}`;
}

/** A word as the captions compare it with their key words (`norm` in `packages/captions/src/scene.ts`). */
const plain = (text: string) => [...text.toLowerCase()].filter((ch) => /[\p{L}\p{N}%]/u.test(ch)).join("");

const saidAs = (doc: EditDoc, ids: string[]) => ids.flatMap((id) => (doc.captions.words[id] ? [plain(doc.captions.words[id]!.show ?? doc.captions.words[id]!.text)] : [])).filter(Boolean);

/** Whether every one of these words is among the highlighted ones. */
export function highlighted(doc: EditDoc, ids: string[]): boolean {
  const chosen = new Set(doc.captions.keywords.map(plain));
  const words = saidAs(doc, ids);
  return words.length > 0 && words.every((word) => chosen.has(word));
}

/** Highlights these words wherever they are said, or stops doing that. */
export function highlight(doc: EditDoc, ids: string[], on: boolean): Patch | null {
  const words = [...new Set(saidAs(doc, ids))];
  const rest = doc.captions.keywords.filter((word) => !words.includes(plain(word)));
  // (A document holds a hundred: the newest stay.)
  const keywords = on ? [...rest, ...words].slice(-100) : rest;
  return keywords.join(" ") === doc.captions.keywords.join(" ") ? null : { captions: { keywords } };
}

/** How close a punch-in comes (`tighten::PUNCH`), and how long one added by hand holds, in seconds. */
export const PUNCH = 1.12;
const PUNCH_HOLD = 5;

const sourceOf = (anchor: Anchor) => ("src" in anchor ? anchor.src : null);

/** The punch-ins of the video in the order they play, each with when it comes in. One on footage that was cut is left out. */
export function punches(doc: EditDoc): { id: string; t: number }[] {
  return Object.entries(doc.zooms ?? {})
    .flatMap(([id, zoom]) => {
      const from = sourceOf(zoom.from);
      // (One that begins in what was cut comes in with the first moment of it that is left.)
      const to = sourceOf(zoom.to);
      const left = from === null || to === null ? undefined : parts(doc).find((part) => part.in < to && part.out > from);
      return left ? [{ id, t: left.start + Math.max(0, from! - left.in) }] : [];
    })
    .sort((a, b) => a.t - b.t);
}

/** A punch-in from the word said at `t`, until the next one or a few seconds on; null where one is on already or no word is left. */
export function punchIn(doc: EditDoc, t: number): Patch | null {
  const found = wordAt(doc, t);
  if (found.word === null) return null;
  const from = momentAt(doc, found.t);
  const others = Object.values(doc.zooms ?? {}).flatMap((zoom) => {
    const [a, b] = [sourceOf(zoom.from), sourceOf(zoom.to)];
    return a === null || b === null ? [] : [{ from: a, to: b }];
  });
  if (others.some((one) => one.from - HAIR <= from && from < one.to - HAIR)) return null;
  const main = doc.assets[parts(doc)[0]!.asset]!;
  const to = Math.min(from + PUNCH_HOLD, main.duration!, ...others.filter((one) => one.from > from).map((one) => one.from));
  return { zooms: { [freeId(doc.zooms ?? {}, "z")]: { from: { src: from }, to: { src: to }, keys: [{ at: 0, scale: PUNCH }] } } };
}

/** How far apart the punch-ins switched on all at once are, in seconds. */
const PUNCH_EVERY = 10;

/** A punch-in every ten seconds or so, from a few seconds in, each on a word; a short video gets one. Null where there is no word. */
export function punchNowAndThen(doc: EditDoc, length: number): Patch | null {
  let made = doc;
  const first = Math.min(4, length / 2);
  for (let t = first; t === first || t < length - 1.5; t += PUNCH_EVERY) {
    const patch = punchIn(made, t) as { zooms: NonNullable<EditDoc["zooms"]> } | null;
    if (patch) made = { ...made, zooms: { ...made.zooms, ...patch.zooms } };
  }
  return made.zooms ? { zooms: made.zooms } : null;
}
