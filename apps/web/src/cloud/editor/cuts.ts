// Cutting by the words: taking words out of the video, bringing back what was cut, and cutting harder or more gently. The video is what the document's
// segments say; a record in `doc.cuts` says what was taken out and why. Each change here moves the two together, in one patch.

import { applyPatch, SHORTEST_SEGMENT, type CutStrength, type EditDoc, type Patch, type Placed, type Segment, type SpeechCut, type Word } from "@editdoc/index.ts";
import { firstFrom, freeId, movedLike, newWords, parts, sections, unpin, type Heard } from "./model";

/** The silence kept beside a word at a cut. */
const MARGIN = 0.12;
/** A piece shorter than this with no word in it is not worth keeping. */
const SLIVER = 0.25;
/** A quiet stretch shorter than this beside a cut was left out with it (the engine's cutting of a whole recording drops them). */
const LEFTOVER = 0.6;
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

/** `of` without what `taken` covers. `taken` is in the order of the source. */
function minus(of: Stretch, taken: Stretch[]): Stretch[] {
  const left: Stretch[] = [];
  let from = of.in;
  for (const one of taken) {
    if (one.out <= from || one.in >= of.out) continue;
    if (one.in - from > 0.001) left.push({ in: from, out: one.in });
    from = Math.max(from, one.out);
  }
  if (of.out - from > 0.001) left.push({ in: from, out: of.out });
  return left;
}

const shownOf = (video: Video, asset: string) =>
  Object.values(video.segments)
    .filter((segment) => segment.asset === asset)
    .sort((a, b) => a.in - b.in);

const leftOut = (cut: Stretch, shown: Stretch[]) => minus(cut, shown).reduce((sum, one) => sum + one.out - one.in, 0) > (cut.out - cut.in) / 2;

/** Whether the video leaves this record's stretch out now (most of it, at least). */
export const isOut = (doc: EditDoc, cut: SpeechCut): boolean => leftOut(cut, shownOf(doc.video, cut.asset ?? mainAsset(doc)));

/** The words of one video, in the order they are said. */
const wordsIn = (doc: EditDoc, asset: string): Word[] =>
  Object.values(doc.captions.words)
    .filter((word) => (word.asset ?? asset) === asset)
    .sort((a, b) => a.s - b.s);

/** Those of `words` said (their middles) from `stretch.in` to `stretch.out`. */
function saidIn(words: Word[], stretch: Stretch): Word[] {
  const found: Word[] = [];
  // (No word is ten seconds long, so none that matters starts further back.)
  for (let at = firstFrom(words, stretch.in - 10, (word) => word.s); at < words.length && words[at]!.s < stretch.out; at++) {
    if (middle(words[at]!) >= stretch.in && middle(words[at]!) < stretch.out) found.push(words[at]!);
  }
  return found;
}

const quiet = (words: Word[], from: number, to: number) => to - from < LEFTOVER && !saidIn(words, { in: from, out: to }).length;

/** Takes a stretch of a video out of the segments. `words` says what is worth keeping of a short piece that is left. */
function takeOut(video: Video, taken: Record<string, unknown>, asset: string, stretch: Stretch, words: Word[], moved: Segment["transition"]): void {
  for (const id of [...video.order]) {
    const segment = video.segments[id]!;
    if (segment.asset !== asset || segment.out <= stretch.in + 0.001 || segment.in >= stretch.out - 0.001) continue;
    const pieces = [
      { in: segment.in, out: ms(stretch.in) },
      { in: ms(stretch.out), out: segment.out },
    ].filter((piece) => {
      const length = piece.out - piece.in;
      // What was a whole side of the segment before is kept however short; a shaving is not.
      return length >= SHORTEST_SEGMENT - 1e-9 && (length >= SLIVER || saidIn(words, piece).length > 0);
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
 * joins become one). With neither there, it becomes a segment of its own when `alone` allows that. Where the two were moved apart, it goes with the one
 * before unless `ahead` says it was taken from the start of the one after.
 */
function putBack(video: Video, taken: Record<string, unknown>, asset: string, stretch: Stretch, alone: boolean, ahead = false): void {
  for (const gap of minus(stretch, shownOf(video, asset))) {
    const find = (test: (segment: Segment) => boolean) => video.order.find((id) => video.segments[id]!.asset === asset && test(video.segments[id]!));
    const before = find((segment) => Math.abs(segment.out - gap.in) <= HAIR);
    const after = find((segment) => Math.abs(segment.in - gap.out) <= HAIR);
    const joins = before && after && video.order.indexOf(after) === video.order.indexOf(before) + 1;
    if (before && (joins || !(ahead && after))) {
      video.segments[before] = { ...video.segments[before]!, out: joins ? video.segments[after]!.out : ms(gap.out) };
      if (joins) {
        video.order.splice(video.order.indexOf(after), 1);
        delete video.segments[after];
      }
    } else if (after) {
      video.segments[after] = { ...video.segments[after]!, in: ms(gap.in) };
    } else if (alone && gap.out - gap.in >= SHORTEST_SEGMENT - 1e-9) {
      const id = freeId({ ...taken, ...video.segments }, "s");
      // After the part that comes before it in the source, wherever that was moved to; else before the one that comes after it.
      const near = shownOf(video, asset);
      const earlier = near.findLast((segment) => segment.out <= gap.in + HAIR);
      const later = near.find((segment) => segment.in >= gap.out - HAIR);
      const placeOf = (segment: Segment) => video.order.findIndex((one) => video.segments[one] === segment);
      const at = earlier ? placeOf(earlier) + 1 : later ? placeOf(later) : video.order.length;
      video.segments[id] = { asset, in: ms(gap.in), out: ms(gap.out) };
      video.order.splice(at, 0, id);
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
const fits = (doc: EditDoc, patch: Patch) => applyPatch(doc, patch, { reorder: true }).ok;

/**
 * The stretches the cuts of one video leave out together (cuts that touch, and the quiet leftovers between and beside them). `intact` when the parts
 * next to a stretch still end and start where it does: when one was trimmed or taken out since, what lies there is no longer the cuts' to give back.
 */
function blocks(doc: EditDoc, asset: string, cuts: SpeechCut[], words: Word[]): (Stretch & { intact: boolean; cuts: SpeechCut[] })[] {
  const joined: (Stretch & { cuts: SpeechCut[] })[] = [];
  for (const cut of cuts) {
    const last = joined.at(-1);
    if (last && (cut.in <= last.out + HAIR || quiet(words, last.out, cut.in))) {
      last.out = Math.max(last.out, cut.out);
      last.cuts.push(cut);
    } else joined.push({ in: cut.in, out: cut.out, cuts: [cut] });
  }
  const shown = shownOf(doc.video, asset);
  const end = doc.assets[asset]!.duration!;
  const starts = [...shown.map((segment) => segment.in), end];
  const ends = [0, ...shown.map((segment) => segment.out)].sort((a, b) => a - b);
  const near = (sorted: number[], at: number) => Math.abs((sorted[firstFrom(sorted, at - HAIR, (one) => one)] ?? Infinity) - at) <= HAIR;
  return joined.map((block) => {
    const from = quiet(words, 0, block.in) && !near(ends, block.in) ? 0 : block.in;
    const to = quiet(words, block.out, end) && !near(starts, block.out) ? end : block.out;
    return { in: from, out: to, cuts: block.cuts, intact: near(ends, from) && near(starts, to) };
  });
}

/**
 * Cuts harder or more gently. Only the switch moves: what the new strength takes and the old did not goes out, and what the old took and the new does
 * not comes back. What the person cut, trimmed, deleted or brought back stays as it is.
 */
export function setStrength(doc: EditDoc, strength: CutStrength): Patch | null {
  const old = strengthOf(doc);
  if (strength === old) return null;
  const records = Object.values(doc.cuts ?? {}).sort((a, b) => a.in - b.in);
  const main = mainAsset(doc);
  const moved = movedLike(doc.video);
  let video = copy(doc.video);
  const taken: { asset: string; words: Word[]; pieces: Stretch[] }[] = [];
  for (const asset of new Set(records.map((cut) => cut.asset ?? main))) {
    const here = records.filter((cut) => (cut.asset ?? main) === asset);
    const words = wordsIn(doc, asset);
    const shown = shownOf(doc.video, asset);
    const back = (cut: SpeechCut) => cut.level !== undefined && wanted(cut, old) && !wanted(cut, strength);
    for (const block of blocks(doc, asset, here.filter((cut) => wanted(cut, old) && leftOut(cut, shown)), words)) {
      const returning = block.cuts.filter(back);
      if (!block.intact || !returning.length) continue;
      for (const piece of minus(block, block.cuts.filter((cut) => wanted(cut, strength)))) {
        if (!returning.some((cut) => cut.in < piece.out - 0.001 && cut.out > piece.in + 0.001)) continue;
        // One with words of its own is a part again even between two cuts that stay.
        putBack(video, doc.video.segments, asset, piece, !quiet(words, piece.in, piece.out));
      }
    }
    const stays = here.filter((cut) => cut.keep);
    for (const cut of here) {
      if (cut.level === undefined || wanted(cut, old) || !wanted(cut, strength)) continue;
      taken.push({ asset, words, pieces: minus(cut, stays) });
    }
  }
  let patch = videoPatch(doc, video);
  // All at once, and checked once. Only when the document's limits refuse that (too many cuts in one second) is it halved, so that the rest can be made.
  const take = (batch: typeof taken) => {
    const tried = copy(video);
    for (const { asset, words, pieces } of batch) for (const piece of pieces) takeOut(tried, doc.video.segments, asset, piece, words, moved);
    const next = videoPatch(doc, tried);
    if (!next) return;
    if (fits(doc, next)) {
      video = tried;
      patch = next;
    } else if (batch.length > 1) {
      take(batch.slice(0, batch.length >> 1));
      take(batch.slice(batch.length >> 1));
    }
  };
  if (taken.length) take(taken);
  return { ...patch, cutStrength: strength };
}

/** Puts one record's stretch back, with the quiet leftovers beside it, and remembers that it is to stay. */
export function bringBack(doc: EditDoc, id: string, heard: Heard[] = []): Patch | null {
  const cut = doc.cuts?.[id];
  if (!cut) return null;
  const asset = cut.asset ?? mainAsset(doc);
  const words = wordsIn(doc, asset);
  const shown = shownOf(doc.video, asset);
  const end = doc.assets[asset]!.duration!;
  const from = [0, ...shown.map((segment) => segment.out)].find((edge) => edge < cut.in - HAIR && quiet(words, edge, cut.in)) ?? cut.in;
  const to = [...shown.map((segment) => segment.in), end].find((edge) => edge > cut.out + HAIR && quiet(words, cut.out, edge)) ?? cut.out;
  const video = copy(doc.video);
  putBack(video, doc.video.segments, asset, { in: from, out: to }, true, cut.atStart);
  const added = newWords(doc, asset, cut.in, cut.out, heard);
  return { ...videoPatch(doc, video), cuts: { [id]: { keep: true } }, ...(Object.keys(added).length ? { captions: { words: added } } : {}) };
}

/** Takes out again what was brought back. */
export function cutAgain(doc: EditDoc, id: string): Patch | null {
  const cut = doc.cuts?.[id];
  if (!cut) return null;
  const asset = cut.asset ?? mainAsset(doc);
  const video = copy(doc.video);
  takeOut(video, doc.video.segments, asset, cut, wordsIn(doc, asset), movedLike(doc.video));
  const patch = videoPatch(doc, video);
  return patch && { ...patch, cuts: { [id]: { keep: null } } };
}

/**
 * Takes words out of the video: each run of chosen words goes with the silence around it, up to a breath from the words that stay. `at` is where in the
 * finished video the first cut is. Null when there is nothing to take, or it would leave no video.
 */
export function cutWords(doc: EditDoc, ids: string[]): { patch: Patch; at: number } | null {
  const chosen = new Set(ids);
  const holes: (Stretch & { asset: string; at: number; atStart: boolean })[] = [];
  for (const { part, words } of sections(doc)) {
    for (let first = 0; first < words.length; first++) {
      if (!chosen.has(words[first]![0])) continue;
      let last = first;
      while (words[last + 1] && chosen.has(words[last + 1]![0])) last++;
      const [before, after] = [words[first - 1]?.[1], words[last + 1]?.[1]];
      const from = ms(before ? Math.max(Math.min(before.e + MARGIN, words[first]![1].s), before.e) : part.in);
      const to = ms(after ? Math.min(Math.max(after.s - MARGIN, words[last]![1].e), after.s) : part.out);
      const [a, b] = [Math.max(from, part.in), Math.min(to, part.out)];
      if (b - a >= 0.05) holes.push({ asset: part.asset, in: a, out: b, at: part.start + (a - part.in), atStart: !before && !!after });
      first = last;
    }
  }
  if (!holes.length) return null;
  const video = copy(doc.video);
  const moved = movedLike(doc.video);
  const records: Record<string, SpeechCut> = {};
  for (const { asset, in: from, out, atStart } of holes) {
    takeOut(video, doc.video.segments, asset, { in: from, out }, wordsIn(doc, asset), moved);
    const id = freeId({ ...doc.cuts, ...records }, "c");
    records[id] = { ...(asset === mainAsset(doc) ? {} : { asset }), in: from, out, reason: "hand", ...(atStart ? { atStart } : {}) };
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
  const assets = new Map<string, { shown: Segment[]; words: Word[]; parts: Placed[] }>();
  const of = (asset: string) => {
    let found = assets.get(asset);
    if (!found) assets.set(asset, (found = { shown: shownOf(doc.video, asset), words: wordsIn(doc, asset), parts: placed.filter((part) => part.asset === asset) }));
    return found;
  };
  return Object.entries(doc.cuts ?? {})
    .sort(([, a], [, b]) => a.in - b.in)
    .flatMap(([id, cut]) => {
      const { shown, words, parts: same } = of(cut.asset ?? main);
      const out = leftOut(cut, shown);
      if (!out && !cut.keep) return [];
      const holding = out ? undefined : same.find((part) => part.in <= cut.in + HAIR && part.out > cut.in);
      // Left out: it is where the part before it in the source ends (wherever that plays), else where the one after it starts. One taken from the start of a
      // part is where that part starts.
      const earlier = same.filter((part) => part.out <= cut.in + HAIR).sort((a, b) => b.out - a.out)[0];
      const later = same.filter((part) => part.in >= cut.out - HAIR).sort((a, b) => a.in - b.in)[0];
      const beside = cut.atStart ? (later?.start ?? earlier?.end) : (earlier?.end ?? later?.start);
      const at = holding ? holding.start + Math.max(0, cut.in - holding.in) : (beside ?? 0);
      const said = saidIn(words, cut).map((word) => word.show ?? word.text);
      return [{ id, cut, out, words: said.join(" "), at }];
    });
}
