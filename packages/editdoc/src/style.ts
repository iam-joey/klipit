// A template: the part of a document that is a matter of taste and can be put on any clip (how the captions look, the colour look, how close the close-ups
// go, the ending, and whether there is a title). Nothing in it says anything about one video: no times, words, paths or assets.

import { isPlainObject, Issues, num, obj, oneOf, str, type Check, type Issue } from './schema.ts';
import type { Patch } from './patch.ts';
import type { Captions, EditDoc, Ending } from './types.ts';
import { ANIMATIONS, endingShape, LOOKS, PLACES } from './validate.ts';

export interface TemplateStyle {
  captions?: Pick<Captions, 'style' | 'anim' | 'place' | 'off'>;
  /** `none`: no colour look. */
  look?: { name: string; strength?: number };
  /** How far the close-ups a clip already has go in; 1 takes them away. A template cannot add one: it does not know the moments. */
  zoom?: number;
  /** In place of the clip's whole ending; `{}` is none. */
  ending?: Ending;
  /** A clip's title cannot be made up, only taken off. */
  title?: 'off';
}

const captions = obj({ style: str(40, { pattern: /^[a-z0-9_]+$/ }) }, { anim: oneOf(...ANIMATIONS), place: oneOf(...PLACES), off: (value, path, issues) => {
  if (typeof value !== 'boolean') issues.add(path, 'must be true or false');
} });
const look: Check = obj({ name: oneOf('none', ...LOOKS) }, { strength: num(0.05, 1) });
const style = obj({}, { captions, look, zoom: num(1, 2), ending: endingShape, title: oneOf('off') });

export type ParsedStyle = { ok: true; style: TemplateStyle } | { ok: false; errors: Issue[] };

/** A template's style from outside (a browser, the database). It never throws. A good one comes back as a copy of its own. */
export function parseStyle(input: unknown): ParsedStyle {
  const issues = new Issues();
  style(input, '', issues);
  if (issues.list.length) return { ok: false, errors: issues.list };
  const made = JSON.parse(JSON.stringify(input)) as TemplateStyle;
  return Object.keys(made).length ? { ok: true, style: made } : { ok: false, errors: [{ path: '', message: 'says nothing' }] };
}

/** The merge patch that turns `was` into `next`; undefined when there is nothing to change. */
function replacing(was: unknown, next: unknown): unknown {
  if (next === undefined) return was === undefined ? undefined : null;
  if (!isPlainObject(next) || !isPlainObject(was)) return JSON.stringify(was) === JSON.stringify(next) ? undefined : next;
  const patch = given(Object.fromEntries([...new Set([...Object.keys(was), ...Object.keys(next)])].map((key) => [key, replacing(was[key], next[key])])));
  return Object.keys(patch).length ? patch : undefined;
}

const given = <T extends object>(value: T): T => Object.fromEntries(Object.entries(value).filter(([, v]) => v !== undefined)) as T;

/** The most any close-up of this zoom goes in. */
const peak = (zoom: { keys: { scale: number }[] }) => Math.max(...zoom.keys.map((key) => key.scale));

/** The change that puts `style` on `doc`: one patch, so one step to undo. Empty when the document already looks so. */
export function stylePatch(doc: EditDoc, style: TemplateStyle): Patch {
  const patch: Record<string, unknown> = {};
  if (style.captions) {
    const { style: name, anim, place, off } = style.captions;
    const next = { style: name, anim, place, off: off || undefined };
    // Only what a template says of the captions: the words, the keywords and how swearing is shown stay.
    patch.captions = replacing({ style: doc.captions.style, anim: doc.captions.anim, place: doc.captions.place, off: doc.captions.off }, next);
  }
  if (style.look) {
    patch.look = replacing(doc.look, style.look.name === 'none' ? undefined : style.look);
    // One look over all of it, or looks for stretches, never both.
    const own = Object.entries(doc.effects ?? {}).filter(([, effect]) => effect.kind === 'look');
    if (own.length) patch.effects = Object.fromEntries(own.map(([id]) => [id, null]));
  }
  if (style.zoom !== undefined) {
    const changes: Record<string, unknown> = {};
    for (const [id, zoom] of Object.entries(doc.zooms ?? {})) {
      if (style.zoom <= 1) {
        changes[id] = null;
        continue;
      }
      const most = peak(zoom);
      // A moving zoom keeps its shape, stretched to the new depth.
      const keys = most > 1 ? zoom.keys.map((key) => ({ ...key, scale: Math.round((1 + ((key.scale - 1) * (style.zoom! - 1)) / (most - 1)) * 1000) / 1000 })) : zoom.keys;
      if (JSON.stringify(keys) !== JSON.stringify(zoom.keys)) changes[id] = { keys };
    }
    if (Object.keys(changes).length) patch.zooms = changes;
  }
  if (style.ending) patch.ending = replacing(doc.ending, Object.keys(style.ending).length ? style.ending : undefined);
  if (style.title === 'off' && doc.title) patch.title = null;
  return given(patch);
}

/** The style of a clip as it is, to be saved as a template. What the clip does not have is left unsaid, so that applying it leaves that alone. */
export function styleOf(doc: EditDoc): TemplateStyle {
  const { style, anim, place, off } = doc.captions;
  const zooms = Object.values(doc.zooms ?? {});
  return given({
    captions: given({ style, anim, place, off }),
    look: doc.look,
    zoom: zooms.length ? Math.min(2, Math.max(1, ...zooms.map(peak))) : undefined,
    ending: doc.ending,
    title: doc.title ? undefined : ('off' as const),
  });
}
