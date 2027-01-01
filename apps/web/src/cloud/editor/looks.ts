// The colour look: over the whole video (the document's `look`), or on stretches of it (`effects` of kind "look"), never both. What the buttons mean as
// changes to the document. Only the looks that are the export's lookup tables are offered: they are the ones with a strength.

import { anchorAt, layout, range, type Anchor, type EditDoc, type Patch } from "@editdoc/index.ts";
import { freeId } from "./model";

export const LOOK_CHOICES: [name: string, label: string][] = [
  ["warm_film", "Warm film"],
  ["teal_orange", "Teal and orange"],
  ["clean", "Clean and bright"],
  ["moody", "Moody"],
  ["mono", "Black and white"],
  ["vintage", "Vintage"],
  ["cinema", "Cinema"],
];

export const lookLabel = (name: string): string => LOOK_CHOICES.find(([one]) => one === name)?.[1] ?? "From a template";

/** The shortest stretch a look is put on, in seconds. */
export const LEAST_STRETCH = 0.5;

/** A look on a stretch: where it is in the video. */
export interface LookStretch {
  id: string;
  name: string;
  strength: number;
  start: number;
  end: number;
}

export function lookStretches(doc: EditDoc): LookStretch[] {
  const lay = layout(doc, { frames: false });
  return Object.entries(doc.effects ?? {})
    .flatMap(([id, effect]) => {
      const on = effect.kind === "look" ? range(lay, effect.from, effect.to) : null;
      return on ? [{ id, name: String(effect.params?.name), strength: effect.strength ?? 1, start: on.start, end: on.end }] : [];
    })
    .sort((a, b) => a.start - b.start);
}

const without = (ids: string[]) => Object.fromEntries(ids.map((id) => [id, null]));
const lookEffects = (doc: EditDoc) => Object.entries(doc.effects ?? {}).filter(([, effect]) => effect.kind === "look").map(([id]) => id);

/** Puts `name` over the whole video (null: takes every look off). The strength that was chosen stays. */
export function setWholeLook(doc: EditDoc, name: string | null): Patch | null {
  const stretched = lookEffects(doc);
  if (!stretched.length && (name === null ? !doc.look : doc.look?.name === name)) return null;
  return { look: name === null ? null : { name }, ...(stretched.length ? { effects: without(stretched) } : {}) };
}

/** The anchors of a stretch of the video: tied to the picture under it where that says the same stretch, and to the seconds where it does not (moved parts). */
function anchors(doc: EditDoc, start: number, end: number): { from: Anchor; to: Anchor } {
  const lay = layout(doc, { frames: false });
  const from = anchorAt(lay, start);
  // (A millisecond in, so that an end at a cut belongs to the part before it.)
  const to = anchorAt(lay, end - 0.001);
  const on = range(lay, from, to);
  return on && Math.abs(on.start - start) < 0.05 && Math.abs(on.end - end) < 0.05 ? { from, to } : { from: { t: start }, to: { t: end } };
}

/** Puts `name` on the video from `start` to `end` seconds (null: takes the looks there off). A look it overlaps is replaced; one over all of it goes. */
export function setStretchLook(doc: EditDoc, start: number, end: number, name: string | null): Patch | null {
  const under = lookStretches(doc).filter((one) => one.start < end - 0.01 && one.end > start + 0.01);
  if (name === null) return under.length ? { effects: without(under.map((one) => one.id)) } : null;
  if (end - start < LEAST_STRETCH - 1e-6) return null;
  const [same] = under;
  if (under.length === 1 && same!.name === name && Math.abs(same!.start - start) < 0.05 && Math.abs(same!.end - end) < 0.05) return null;
  return {
    ...(doc.look ? { look: null } : {}),
    effects: {
      ...without(under.map((one) => one.id)),
      [freeId(doc.effects ?? {}, "look")]: { kind: "look", ...anchors(doc, start, end), strength: same?.strength ?? doc.look?.strength ?? 1, params: { name } },
    },
  };
}

/** The strength (0.05 to 1) of the look over the whole video (`id` null) or of one stretch's. */
export function setLookStrength(doc: EditDoc, id: string | null, strength: number): Patch | null {
  const value = Math.round(Math.min(1, Math.max(0.05, strength)) * 100) / 100;
  if (id === null) return !doc.look || (doc.look.strength ?? 1) === value ? null : { look: { strength: value } };
  const effect = doc.effects?.[id];
  return !effect || (effect.strength ?? 1) === value ? null : { effects: { [id]: { strength: value } } };
}
