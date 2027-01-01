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
/** The most parts a document may hold (packages/editdoc/src/validate.ts, `video.order`). */
export const MOST_PARTS = 500;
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
    // With more parts than a document may hold it is refused whatever else is in it: no more is made of it, and the document is not checked, which is what
    // takes the time at thousands of cuts.
    const tooMany = () => tried.order.length > MOST_PARTS;
    for (const { asset, words, pieces } of batch) {
      for (const piece of pieces) takeOut(tried, doc.video.segments, asset, piece, words, moved);
      if (tooMany()) break;
    }
    const next = tooMany() ? null : videoPatch(doc, tried);
    if (next && fits(doc, next)) {
      video = tried;
      patch = next;
    } else if ((next || tooMany()) && batch.length > 1) {
      take(batch.slice(0, batch.length >> 1));
      take(batch.slice(batch.length >> 1));
    }
  };
  if (taken.length) take(taken);
  return { ...patch, cutStrength: strength };
}

/** Puts these records' stretches back, each with the quiet leftovers beside it, and remembers that they are to stay. One change, however many. */
export function bringBackAll(doc: EditDoc, ids: string[], heard: Heard[] = []): Patch | null {
  const video = copy(doc.video);
  const records: Record<string, { keep: true }> = {};
  const added: Record<string, Word> = {};
  // (Sorted once for each video: a kind may have hundreds of cuts, and a recording thousands of words.)
  const sorted = new Map<string, Word[]>();
  for (const id of ids) {
    const cut = doc.cuts?.[id];
    if (!cut) continue;
    const asset = cut.asset ?? mainAsset(doc);
    const words = sorted.get(asset) ?? wordsIn(doc, asset);
    sorted.set(asset, words);
    const shown = shownOf(video, asset);
    const end = doc.assets[asset]!.duration!;
    const from = [0, ...shown.map((segment) => segment.out)].find((edge) => edge < cut.in - HAIR && quiet(words, edge, cut.in)) ?? cut.in;
    const to = [...shown.map((segment) => segment.in), end].find((edge) => edge > cut.out + HAIR && quiet(words, cut.out, edge)) ?? cut.out;
    putBack(video, doc.video.segments, asset, { in: from, out: to }, true, cut.atStart);
    // (The words found for the ones before are there too by now.)
    Object.assign(added, newWords({ ...doc, captions: { ...doc.captions, words: { ...doc.captions.words, ...added } } }, asset, cut.in, cut.out, heard));
    records[id] = { keep: true };
  }
  if (!Object.keys(records).length) return null;
  return { ...videoPatch(doc, video), cuts: records, ...(Object.keys(added).length ? { captions: { words: added } } : {}) };
}

export const bringBack = (doc: EditDoc, id: string, heard: Heard[] = []): Patch | null => bringBackAll(doc, [id], heard);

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

/** The kinds of cut, in the order they are told: the heading of each, and what one and several of them are called. */
export const CUT_KINDS: { reason: SpeechCut["reason"]; heading: string; one: string; many: string }[] = [
  { reason: "filler", heading: "Filler words", one: "filler", many: "fillers" },
  { reason: "pause", heading: "Long pauses", one: "long pause", many: "long pauses" },
  { reason: "retake", heading: "Repeated takes", one: "retake", many: "retakes" },
  { reason: "false_start", heading: "False starts", one: "false start", many: "false starts" },
  { reason: "hand", heading: "Cut by you", one: "cut by you", many: "cuts by you" },
];

/** How many seconds of the source the cuts that are out now take out of the video, each moment counted once. */
function savedSeconds(doc: EditDoc, out: SpeechCut[]): number {
  const main = mainAsset(doc);
  let total = 0;
  for (const asset of new Set(out.map((cut) => cut.asset ?? main))) {
    const shown = shownOf(doc.video, asset);
    let reached = 0;
    for (const cut of out.filter((one) => (one.asset ?? main) === asset).sort((a, b) => a.in - b.in)) {
      for (const piece of minus({ in: Math.max(cut.in, reached), out: cut.out }, shown)) total += Math.max(0, piece.out - piece.in);
      reached = Math.max(reached, cut.out);
    }
  }
  return total;
}

/** What was taken out, in one line: "Removed 23 fillers, 14 long pauses, 2 retakes. Saved 1:12." */
export function cutSummary(doc: EditDoc): string {
  const out = cutsTold(doc).filter((told) => told.out).map((told) => told.cut);
  if (!out.length) return "Nothing is removed from the talk.";
  const counted = CUT_KINDS.flatMap(({ reason, one, many }) => {
    const n = out.filter((cut) => cut.reason === reason).length;
    return n ? [`${n} ${n === 1 ? one : many}`] : [];
  });
  const saved = Math.round(savedSeconds(doc, out));
  return `Removed ${counted.join(", ")}. Saved ${Math.floor(saved / 60)}:${String(saved % 60).padStart(2, "0")}.`;
}

/** How much of the talk is played on each side of a cut to judge it by. */
const AROUND = 1;

/**
 * What to play to judge one cut, in seconds of the source: `cut`, the video as it is now around that place (the second before and the second after that
 * it shows), and `original`, the recording as it was said, straight through.
 */
export function heardAround(doc: EditDoc, id: string): { cut: [number, number][]; original: [number, number][] } | null {
  const record = doc.cuts?.[id];
  if (!record) return null;
  const asset = record.asset ?? mainAsset(doc);
  const shown = shownOf(doc.video, asset);
  /** The last (or first) `AROUND` seconds shown of the stretch, in the order of the source. */
  const beside = (stretch: Stretch, last: boolean) => {
    const pieces = shown.map((one) => ({ in: Math.max(one.in, stretch.in), out: Math.min(one.out, stretch.out) })).filter((one) => one.out - one.in > 0.01);
    const found: [number, number][] = [];
    let left = AROUND;
    for (const piece of last ? pieces.reverse() : pieces) {
      if (left <= 0.01) break;
      const length = Math.min(left, piece.out - piece.in);
      found.push(last ? [piece.out - length, piece.out] : [piece.in, piece.in + length]);
      left -= length;
    }
    return last ? found.reverse() : found;
  };
  // A cut that was brought back plays as part of the video it is in.
  const out = leftOut(record, shown);
  const around = out
    ? [...beside({ in: 0, out: record.in }, true), ...beside({ in: record.out, out: Infinity }, false)]
    : [...beside({ in: 0, out: record.in }, true), [record.in, record.out] as [number, number], ...beside({ in: record.out, out: Infinity }, false)];
  // (Stretches that run on into each other are one: no jump is made between them.)
  const joined: [number, number][] = [];
  for (const [from, to] of around) {
    const last = joined.at(-1);
    if (last && from - last[1] <= 0.01) last[1] = to;
    else joined.push([from, to]);
  }
  return { cut: joined, original: [[Math.max(0, record.in - AROUND), Math.min(doc.assets[asset]!.duration!, record.out + AROUND)]] };
}
