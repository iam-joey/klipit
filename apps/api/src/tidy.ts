// "Remove the ums" and "cut the pauses" need no model and cost nothing: the engine's own rules (crates/engine/src/aiedit,
// `quick` and `cut`), over the edit document. The patch goes through the validator like any other.
import type { Anchor, EditDoc, Patch, Segment, Word } from "../../../packages/editdoc/src/index.ts";
import fillerWords from "../../../crates/engine/src/clips/fillers.json";

export interface Asked {
  fillers: boolean;
  pauses: boolean;
}

/** A pause longer than this is cut: shorter than what making a clip already takes out. */
const PAUSE = 0.6;
/** The silence kept beside a word at a cut. */
const MARGIN = 0.12;
/** A piece shorter than this with no word in it is not worth keeping. */
const SLIVER = 0.25;
const SHORTEST_SEGMENT = 0.1;

const SKIPPED = new Set(["please", "can", "you", "the", "all", "and", "of", "my", "from", "video", "clip", "this"]);
const FILLERS = new Set(["um", "ums", "umm", "umms", "uh", "uhs", "uhm", "uhms", "er", "erm", "filler", "fillers"]);
const PAUSES = new Set(["silence", "silences", "pause", "pauses", "gaps"]);

/** The plain asks: taking out filler words, pauses, or both, and nothing else. Null when it is anything more. */
export function quick(instruction: string): Asked | null {
  const spoken = instruction.toLowerCase().replace(/[^\p{Alphabetic}\p{N}]/gu, " ");
  const words = spoken
    .replaceAll("dead air", "silence")
    .replaceAll("take out", "remove")
    .replaceAll("get rid of", "remove")
    .split(/\s+/)
    .filter((word) => word && !SKIPPED.has(word));
  if (!["remove", "cut", "delete", "drop"].includes(words[0] ?? "")) return null;
  const asked = { fillers: false, pauses: false };
  let before = "";
  for (const word of words.slice(1)) {
    if (FILLERS.has(word)) asked.fillers = true;
    else if (PAUSES.has(word)) asked.pauses = true;
    else if (!(word === "words" && before === "filler")) return null;
    before = word;
  }
  return asked.fillers || asked.pauses ? asked : null;
}

const plain = (text: string) => text.replace(/[^\p{Alphabetic}\p{N}]/gu, "").toLowerCase();
const ms = (seconds: number) => Math.round(seconds * 1000) / 1000;
const counted = (count: number, what: string) => `${count} ${what}${count === 1 ? "" : "s"}`;

/** The patch that takes out what was asked, and it in words. `patch` is null when there is nothing of the kind. */
export function tidy(doc: EditDoc, language: string, asked: Asked): { patch: Patch | null; summary: string } {
  const { order, segments } = doc.video;
  const lists = fillerWords as Record<string, string[]>;
  const fillers = new Set(asked.fillers ? (lists[language.split("-")[0]!] ?? []) : []);
  const main = segments[order[0]!]!.asset;
  // Cuts move as the cuts there already are, so that the export can draw them.
  const joins = order.slice(1).map((id) => JSON.stringify(segments[id]!.transition));
  const moved = joins.every((join) => join === joins[0]) ? segments[order[1] ?? ""]?.transition : undefined;

  // What the person brought back after it was cut stays: no filler in it goes, and no cut reaches into it.
  const kept = Object.values(doc.cuts ?? {})
    .filter((cut) => cut.keep)
    .sort((a, b) => a.in - b.in);

  const pieces: { id: string; segment: Segment }[] = [];
  let [next, filled, paused, seconds] = [0, 0, 0, 0];
  for (const id of order) {
    const segment = segments[id]!;
    const words: Word[] = Object.entries(doc.captions.words)
      .filter(([, word]) => (word.asset ?? main) === segment.asset && (word.s + word.e) / 2 >= segment.in && (word.s + word.e) / 2 < segment.out)
      .sort(([a, one], [b, other]) => one.s - other.s || (a < b ? -1 : 1))
      .map(([, word]) => word);
    const stays = kept.filter((cut) => (cut.asset ?? main) === segment.asset);
    const gone = words.map((word) => fillers.has(plain(word.text)) && !stays.some((cut) => (word.s + word.e) / 2 >= cut.in && (word.s + word.e) / 2 < cut.out));
    filled += gone.filter(Boolean).length;
    const holes: [number, number][] = [];
    const hole = (from: number, to: number): boolean => {
      const had = holes.length;
      let open = ms(Math.max(from, segment.in));
      const end = ms(Math.min(to, segment.out));
      for (const cut of [...stays, { in: end, out: end }]) {
        const upTo = Math.min(ms(cut.in), end);
        if (upTo - open >= 0.05) holes.push([open, upTo]);
        open = Math.max(open, ms(cut.out));
      }
      return holes.length > had;
    };
    for (let first = 0; first < words.length; first++) {
      const before = words[first - 1];
      if (gone[first]) {
        let last = first;
        while (gone[last + 1]) last++;
        const after = words[last + 1];
        hole(
          before ? Math.max(Math.min(before.e + MARGIN, words[first]!.s), before.e) : segment.in,
          after ? Math.min(Math.max(after.s - MARGIN, words[last]!.e), after.s) : segment.out,
        );
        first = last;
        continue;
      }
      // The pause before this word, unless what is before it goes (its cut takes the pause with it).
      if (asked.pauses && !gone[first - 1] && words[first]!.s - (before?.e ?? segment.in) > PAUSE) {
        if (hole(before ? before.e + MARGIN : segment.in, words[first]!.s - MARGIN)) paused++;
      }
    }
    const final = words.at(-1);
    if (asked.pauses && final && !gone.at(-1) && segment.out - final.e > PAUSE && hole(final.e + MARGIN, segment.out)) paused++;
    if (!holes.length) {
      pieces.push({ id, segment });
      continue;
    }
    holes.sort((a, b) => a[0] - b[0]);
    let open = segment.in;
    let number = 0;
    seconds += segment.out - segment.in;
    for (const [from, to] of [...holes, [segment.out, segment.out] as const]) {
      const holds = words.some((word, at) => !gone[at] && (word.s + word.e) / 2 >= open && (word.s + word.e) / 2 < from);
      if (from - open >= SHORTEST_SEGMENT - 1e-9 && (holds || from - open >= SLIVER)) {
        let name = id;
        if (number++) do name = `cut${++next}`;
        while (Object.hasOwn(segments, name));
        const { transition, ...rest } = segment;
        const join = number === 1 ? transition : moved;
        pieces.push({ id: name, segment: { ...rest, in: ms(open), out: ms(from), ...(join && { transition: join }) } });
        seconds -= from - open;
      }
      open = Math.max(open, to);
    }
  }

  const nothing = { patch: null, summary: "There were no filler words or pauses to remove." };
  if (!pieces.length) return { patch: null, summary: "That would leave nothing of the video." };
  const changed: Record<string, unknown> = {};
  for (const { id, segment } of pieces) {
    const old = Object.hasOwn(segments, id) ? segments[id]! : null;
    if (!old) changed[id] = segment;
    else if (old.in !== segment.in || old.out !== segment.out) changed[id] = { in: segment.in, out: segment.out };
  }
  const ids = pieces.map((piece) => piece.id);
  const removed = order.filter((id) => !ids.includes(id));
  for (const id of removed) changed[id] = null;
  if (!Object.keys(changed).length) return nothing;
  const video: Record<string, unknown> = { segments: changed };
  if (ids.length !== order.length || ids.some((id, at) => id !== order[at])) video.order = ids;
  const patch: Record<string, unknown> = { video };

  // Things pinned to a part that is gone are pinned to the moment alone.
  const unpinned = (anchor: Anchor) => "seg" in anchor && removed.includes(anchor.seg!);
  for (const name of ["overlays", "texts", "zooms", "effects", "motion"] as const) {
    for (const [id, item] of Object.entries(doc[name] ?? {})) {
      for (const end of ["from", "to"] as const) {
        if (!unpinned(item[end])) continue;
        const items = (patch[name] ??= {}) as Record<string, Record<string, unknown>>;
        (items[id] ??= {})[end] = { seg: null };
      }
    }
  }
  const sounds = Object.entries(doc.audio?.sfx ?? {}).filter(([, sound]) => unpinned(sound.at));
  if (sounds.length) patch.audio = { sfx: Object.fromEntries(sounds.map(([id]) => [id, { at: { seg: null } }])) };

  const said = [filled && `removed ${counted(filled, "filler word")}`, paused && `cut ${counted(paused, "pause")}`, `${seconds.toFixed(1)} seconds shorter`]
    .filter(Boolean)
    .join(", ");
  return { patch: patch as Patch, summary: `${said.slice(0, 1).toUpperCase()}${said.slice(1)}.` };
}
