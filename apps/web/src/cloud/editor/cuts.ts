// Cutting by the words: taking words out of the video, bringing back what was cut, and cutting harder or more gently. The video is what the document's
// segments say; a record in `doc.cuts` says what was taken out and why. Each change here moves the two together, in one patch.

import { applyPatch, SHORTEST_SEGMENT, type CutStrength, type EditDoc, type Patch, type Placed, type Segment, type SpeechCut, type Word } from "@editdoc/index.ts";
import { freeId, newWords, parts, unpin, wordsOf, type Heard } from "./model";

/** The silence kept beside a word at a cut. */
const MARGIN = 0.12;
/** A piece shorter than this with no word in it is not worth keeping. */
const SLIVER = 0.25;
/** Two moments of the source this close are one. */
const HAIR = 0.02;
const RANK: Record<CutStrength, number> = { light: 0, normal: 1, strong: 2 };

interface Stretch {
  in: number;
  out: number;
}
interface Video {
  order: string[];
  segments: Record<string, Segment>;
}

const ms = (seconds: number) => Math.round(seconds * 1000) / 1000;
const mainAsset = (doc: EditDoc) => doc.video.segments[doc.video.order[0]!]!.asset;
const middle = (word: Word) => (word.s + word.e) / 2;

export const strengthOf = (doc: EditDoc): CutStrength => doc.cutStrength ?? "normal";
/** Whether this record's stretch is one to leave out at a strength. */
const wanted = (cut: SpeechCut, strength: CutStrength) => !cut.keep && (cut.level === undefined || RANK[cut.level] <= RANK[strength]);

/** `of` without what `taken` covers. */
function minus(of: Stretch, taken: Stretch[]): Stretch[] {
  const left: Stretch[] = [];
  let from = of.in;
  for (const one of [...taken].sort((a, b) => a.in - b.in)) {
    if (one.out <= from || one.in >= of.out) continue;
    if (one.in - from > 0.001) left.push({ in: from, out: one.in });
    from = Math.max(from, one.out);
  }
  if (of.out - from > 0.001) left.push({ in: from, out: of.out });
  return left;
}

const shownOf = (video: Video, asset: string) => Object.values(video.segments).filter((segment) => segment.asset === asset);

/** Whether the video leaves this record's stretch out now (most of it, at least). */
export function isOut(doc: EditDoc, cut: SpeechCut): boolean {
  const left = minus(cut, shownOf(doc.video, cut.asset ?? mainAsset(doc)));
  return left.reduce((sum, one) => sum + one.out - one.in, 0) > (cut.out - cut.in) / 2;
}

/** The move the clip's cuts make, when they all make the same one: a new cut makes it too, or the export could not draw it. */
function movedLike(video: Video): Segment["transition"] {
  const joins = video.order.slice(1).map((id) => JSON.stringify(video.segments[id]!.transition));
  return joins.every((join) => join === joins[0]) ? video.segments[video.order[1] ?? ""]?.transition : undefined;
}

/** Takes a stretch of a video out of the segments. `words` says what is worth keeping of a short piece that is left. */
function takeOut(video: Video, taken: Record<string, unknown>, asset: string, stretch: Stretch, words: Word[]): void {
  const moved = movedLike(video);
  for (const id of [...video.order]) {
    const segment = video.segments[id]!;
    if (segment.asset !== asset || segment.out <= stretch.in + 0.001 || segment.in >= stretch.out - 0.001) continue;
    const pieces = [
      { in: segment.in, out: ms(stretch.in) },
      { in: ms(stretch.out), out: segment.out },
    ].filter((piece) => {
      const length = piece.out - piece.in;
      // What was a whole side of the segment before is kept however short; a shaving is not.
      return length >= SHORTEST_SEGMENT - 1e-9 && (length >= SLIVER || words.some((word) => middle(word) >= piece.in && middle(word) < piece.out));
    });
    const at = video.order.indexOf(id);
    if (!pieces.length) {
      video.order.splice(at, 1);
      delete video.segments[id];
      continue;
    }
    video.segments[id] = { ...segment, ...pieces[0]! };
    if (pieces[1]) {
      const next = freeId({ ...taken, ...video.segments }, "s");
      const { transition: _own, ...rest } = segment;
      video.segments[next] = { ...rest, ...pieces[1], ...(moved ? { transition: moved } : {}) };
      video.order.splice(at + 1, 0, next);
    }
  }
}

/**
 * Puts a stretch that no segment shows back into the video: the segment that ends where it starts, or starts where it ends, grows over it (two that it
 * joins become one). With neither there, it becomes a segment of its own when `alone` allows that.
 */
function putBack(video: Video, taken: Record<string, unknown>, asset: string, stretch: Stretch, alone: boolean): void {
  for (const gap of minus(stretch, shownOf(video, asset))) {
    const find = (test: (segment: Segment) => boolean) => video.order.find((id) => video.segments[id]!.asset === asset && test(video.segments[id]!));
    const before = find((segment) => Math.abs(segment.out - gap.in) <= HAIR);
    const after = find((segment) => Math.abs(segment.in - gap.out) <= HAIR);
    if (before) {
      const joins = after && video.order.indexOf(after) === video.order.indexOf(before) + 1;
      video.segments[before] = { ...video.segments[before]!, out: joins ? video.segments[after]!.out : ms(gap.out) };
      if (joins) {
        video.order.splice(video.order.indexOf(after), 1);
        delete video.segments[after];
      }
    } else if (after) {
      video.segments[after] = { ...video.segments[after]!, in: ms(gap.in) };
    } else if (alone && gap.out - gap.in >= SHORTEST_SEGMENT - 1e-9) {
      const id = freeId({ ...taken, ...video.segments }, "s");
      const later = video.order.findIndex((one) => video.segments[one]!.asset === asset && video.segments[one]!.in >= gap.out - HAIR);
      video.segments[id] = { asset, in: ms(gap.in), out: ms(gap.out) };
      video.order.splice(later < 0 ? video.order.length : later, 0, id);
    }
  }
}

/** The patch that makes the document's segments these; null when they are what it has, or nothing would be left. */
function videoPatch(doc: EditDoc, video: Video): Patch | null {
  if (!video.order.length) return null;
  const old = doc.video.segments;
  const changed: Record<string, unknown> = {};
  for (const [id, segment] of Object.entries(video.segments)) {
    const was = Object.hasOwn(old, id) ? old[id]! : null;
    if (!was) changed[id] = segment;
    else if (was.in !== segment.in || was.out !== segment.out) changed[id] = { in: segment.in, out: segment.out };
  }
  const gone = doc.video.order.filter((id) => !Object.hasOwn(video.segments, id));
  for (const id of gone) changed[id] = null;
  const moved = video.order.length !== doc.video.order.length || video.order.some((id, at) => id !== doc.video.order[at]);
  if (!Object.keys(changed).length && !moved) return null;
  return { video: { segments: changed, ...(moved ? { order: video.order } : {}) }, ...unpin(doc, gone) };
}

const copy = (video: Video): Video => ({ order: [...video.order], segments: { ...video.segments } });
const captionWords = (doc: EditDoc, asset: string) => Object.values(doc.captions.words).filter((word) => (word.asset ?? asset) === asset);
const fits = (doc: EditDoc, patch: Patch) => applyPatch(doc, patch, { reorder: true }).ok;

/** Cuts harder or more gently: what the new strength takes goes out, what it does not comes back. What the person cut or brought back stays as it is. */
export function setStrength(doc: EditDoc, strength: CutStrength): Patch | null {
  if (strength === strengthOf(doc)) return null;
  const records = Object.entries(doc.cuts ?? {}).sort(([, a], [, b]) => a.in - b.in);
  const main = mainAsset(doc);
  const of = (cut: SpeechCut) => cut.asset ?? main;
  const video = copy(doc.video);
  const stays = records.map(([, cut]) => cut).filter((cut) => cut.keep);
  const out = records.map(([, cut]) => cut).filter((cut) => wanted(cut, strength));
  // What comes back, stretches that touch made one: each alone may have no part beside it to grow from.
  const back: (Stretch & { asset: string })[] = [];
  for (const [, cut] of records) {
    if (cut.keep || cut.level === undefined || wanted(cut, strength)) continue;
    for (const piece of minus(cut, out.filter((other) => of(other) === of(cut)))) {
      const last = back.at(-1);
      if (last && last.asset === of(cut) && piece.in <= last.out + HAIR) last.out = Math.max(last.out, piece.out);
      else back.push({ asset: of(cut), ...piece });
    }
  }
  for (const stretch of back) putBack(video, doc.video.segments, stretch.asset, stretch, false);
  let patch = videoPatch(doc, video);
  for (const [, cut] of records) {
    if (cut.level === undefined || !wanted(cut, strength)) continue;
    const tried = copy(video);
    for (const piece of minus(cut, stays.filter((other) => of(other) === of(cut)))) takeOut(tried, doc.video.segments, of(cut), piece, captionWords(doc, of(cut)));
    const next = videoPatch(doc, tried);
    // One that the document's limits would refuse (too many cuts in one second) stays in, so that the rest can still be made.
    if (!next || !fits(doc, next)) continue;
    Object.assign(video, tried);
    patch = next;
  }
  return { ...patch, cutStrength: strength };
}

/** Puts one record's stretch back, and remembers that it is to stay. */
export function bringBack(doc: EditDoc, id: string, heard: Heard[] = []): Patch | null {
  const cut = doc.cuts?.[id];
  if (!cut) return null;
  const asset = cut.asset ?? mainAsset(doc);
  const video = copy(doc.video);
  putBack(video, doc.video.segments, asset, cut, true);
  const words = newWords(doc, asset, cut.in, cut.out, heard);
  return { ...videoPatch(doc, video), cuts: { [id]: { keep: true } }, ...(Object.keys(words).length ? { captions: { words } } : {}) };
}

/** Takes out again what was brought back. */
export function cutAgain(doc: EditDoc, id: string): Patch | null {
  const cut = doc.cuts?.[id];
  if (!cut) return null;
  const asset = cut.asset ?? mainAsset(doc);
  const video = copy(doc.video);
  takeOut(video, doc.video.segments, asset, cut, captionWords(doc, asset));
  const patch = videoPatch(doc, video);
  return patch && { ...patch, cuts: { [id]: { keep: null } } };
}

/**
 * Takes words out of the video: each run of chosen words goes with the silence around it, up to a breath from the words that stay. `at` is where in the
 * finished video the first cut is. Null when there is nothing to take, or it would leave no video.
 */
export function cutWords(doc: EditDoc, ids: string[]): { patch: Patch; at: number } | null {
  const chosen = new Set(ids);
  const holes: (Stretch & { asset: string; at: number })[] = [];
  for (const part of parts(doc)) {
    const words = wordsOf(doc, part);
    for (let first = 0; first < words.length; first++) {
      if (!chosen.has(words[first]![0])) continue;
      let last = first;
      while (words[last + 1] && chosen.has(words[last + 1]![0])) last++;
      const [before, after] = [words[first - 1]?.[1], words[last + 1]?.[1]];
      const from = ms(before ? Math.max(Math.min(before.e + MARGIN, words[first]![1].s), before.e) : part.in);
      const to = ms(after ? Math.min(Math.max(after.s - MARGIN, words[last]![1].e), after.s) : part.out);
      const [a, b] = [Math.max(from, part.in), Math.min(to, part.out)];
      if (b - a >= 0.05) holes.push({ asset: part.asset, in: a, out: b, at: part.start + (a - part.in) });
      first = last;
    }
  }
  if (!holes.length) return null;
  const video = copy(doc.video);
  const records: Record<string, SpeechCut> = {};
  for (const { asset, in: from, out } of holes) {
    takeOut(video, doc.video.segments, asset, { in: from, out }, captionWords(doc, asset));
    const id = freeId({ ...doc.cuts, ...records }, "c");
    records[id] = { ...(asset === mainAsset(doc) ? {} : { asset }), in: from, out, reason: "hand" };
  }
  const patch = videoPatch(doc, video);
  return patch && { patch: { ...patch, cuts: records }, at: holes[0]!.at };
}

/** One record as the person is told of it: what was said there, and where in the finished video it is (or was). */
export interface Told {
  id: string;
  cut: SpeechCut;
  out: boolean;
  words: string;
  at: number;
}

/** What was cut and what was brought back, in the order of the video. Records that only a stronger setting takes are not told of. */
export function cutsTold(doc: EditDoc): Told[] {
  const main = mainAsset(doc);
  const placed: Placed[] = parts(doc);
  return Object.entries(doc.cuts ?? {})
    .map(([id, cut]) => ({ id, cut, out: isOut(doc, cut) }))
    .filter(({ cut, out }) => out || cut.keep)
    .sort((a, b) => a.cut.in - b.cut.in)
    .map((one) => {
      const asset = one.cut.asset ?? main;
      const words = captionWords(doc, asset)
        .filter((word) => middle(word) >= one.cut.in && middle(word) < one.cut.out)
        .sort((a, b) => a.s - b.s)
        .map((word) => word.show ?? word.text)
        .join(" ");
      const same = placed.filter((part) => part.asset === asset);
      const holding = one.out ? undefined : same.find((part) => part.in <= one.cut.in + HAIR && part.out > one.cut.in);
      const at = holding ? holding.start + Math.max(0, one.cut.in - holding.in) : (same.filter((part) => part.out <= one.cut.in + HAIR).at(-1)?.end ?? same.find((part) => part.in >= one.cut.out - HAIR)?.start ?? 0);
      return { ...one, words, at };
    });
}
