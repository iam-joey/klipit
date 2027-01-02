// Every change, from a button, a drag or the model, is a JSON Merge Patch (RFC 7386). Its inverse is worked out as it is applied, which is the whole of
// undo. A patch is taken only when the document it makes is a good one, so a history never holds a bad state.

import { isPlainObject, type Issue } from './schema.ts';
import type { EditDoc } from './types.ts';
import { MAX_BYTES, parseEditDoc, type Options } from './validate.ts';

export type Patch = Record<string, unknown>;

/** Nothing in a document is nested deeper than this. */
const DEEPEST = 8;
/** What a change may not touch: the server counts `rev` and says how the video was made, and the rest change only when a document is brought up to a newer version. */
const OFF_LIMITS = ['format', 'version', 'id', 'rev', 'tightened'];
/** The most steps kept to undo. */
export const MOST_STEPS = 200;

/** The new value and the patch that takes it back. The old value is not changed. The patch must have passed `patchFault`. */
export function merge(doc: Record<string, unknown>, patch: Patch): { doc: Record<string, unknown>; inverse: Patch } {
  const inverse: Patch = {};
  const out = { ...doc };
  for (const [key, value] of Object.entries(patch)) {
    const old = Object.hasOwn(out, key) ? out[key] : undefined;
    if (value === null) {
      if (old !== undefined) inverse[key] = old;
      delete out[key];
    } else if (isPlainObject(value) && isPlainObject(old)) {
      const inner = merge(old, value);
      out[key] = inner.doc;
      inverse[key] = inner.inverse;
    } else {
      inverse[key] = old === undefined ? null : old;
      // (An object put where there was none still loses its nulls, as the standard says.)
      out[key] = isPlainObject(value) ? merge({}, value).doc : value;
    }
  }
  return { doc: out, inverse };
}

/** Why something cannot be a patch at all; null when it can. */
export function patchFault(patch: unknown): string | null {
  if (!isPlainObject(patch)) return 'a change must be an object';
  let left = 200_000;
  const walk = (value: unknown, depth: number): string | null => {
    if (--left < 0) return 'the change is too big';
    if (typeof value !== 'object' || value === null) return null;
    if (depth > DEEPEST) return 'the change is nested too deeply';
    for (const [key, inner] of Object.entries(value)) {
      if (key === '__proto__' || key === 'constructor' || key === 'prototype') return `"${key}" is not an id`;
      const fault = walk(inner, depth + 1);
      if (fault) return fault;
    }
    return null;
  };
  const fault = walk(patch, 0);
  if (fault) return fault;
  const off = OFF_LIMITS.find((key) => Object.hasOwn(patch, key));
  if (off) return `"${off}" cannot be changed`;
  return (JSON.stringify(patch)?.length ?? 0) > MAX_BYTES ? 'the change is too big' : null;
}

export interface Step {
  by: 'person' | 'ai';
  label: string;
  patch: Patch;
  inverse: Patch;
}

export interface History {
  doc: EditDoc;
  done: Step[];
  undone: Step[];
}

export const history = (doc: EditDoc): History => ({ doc, done: [], undone: [] });

export type Applied = { ok: true; doc: EditDoc; inverse: Patch } | { ok: false; errors: Issue[] };

/** The document with `patch` applied, as its next revision, when that is a good document. */
export function applyPatch(doc: EditDoc, patch: unknown, options: Options = {}): Applied {
  const fault = patchFault(patch);
  if (fault) return { ok: false, errors: [{ path: '', message: fault }] };
  const made = merge(doc as unknown as Record<string, unknown>, patch as Patch);
  const parsed = parseEditDoc({ ...made.doc, rev: doc.rev + 1 }, options);
  return parsed.ok ? { ok: true, doc: parsed.doc, inverse: made.inverse } : parsed;
}

export type Changed = { ok: true; history: History } | { ok: false; errors: Issue[] };

export function commit(h: History, patch: unknown, label: string, by: Step['by'] = 'person', options: Options = {}): Changed {
  const applied = applyPatch(h.doc, patch, options);
  if (!applied.ok) return applied;
  const step: Step = { by, label, patch: structuredClone(patch as Patch), inverse: applied.inverse };
  return { ok: true, history: { doc: applied.doc, done: [...h.done, step].slice(-MOST_STEPS), undone: [] } };
}

/** Takes the last step back (as a new revision). The same history when there is none. */
export function undo(h: History): History {
  const step = h.done.at(-1);
  if (!step) return h;
  // What it goes back to was a good document when it was made, so it is not checked again (the choice about order may have changed since).
  const doc = { ...(merge(h.doc as unknown as Record<string, unknown>, step.inverse).doc as unknown as EditDoc), rev: h.doc.rev + 1 };
  return { doc, done: h.done.slice(0, -1), undone: [...h.undone, step] };
}

export function redo(h: History): History {
  const step = h.undone.at(-1);
  if (!step) return h;
  const doc = { ...(merge(h.doc as unknown as Record<string, unknown>, step.patch).doc as unknown as EditDoc), rev: h.doc.rev + 1 };
  return { doc, done: [...h.done, step], undone: h.undone.slice(0, -1) };
}
