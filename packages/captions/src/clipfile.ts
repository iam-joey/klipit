// The part of a clip file (crates/engine/src/clips) that captions are drawn from.
// All times in the file are seconds of the source video.

import { Problem } from './problem.ts';

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ClipWord {
  text: string;
  start: number;
  end: number;
  fix?: { change: 'text'; text: string } | { change: 'removed' };
}

export interface Part {
  start: number;
  layout: string;
  speaker?: string;
}

/** Something that makes the clip look edited (`crates/engine/src/clips/effects.rs`). Times are seconds of the source video. */
export interface Effect {
  kind: string;
  start: number;
  end: number;
  strength?: number;
  params?: Record<string, unknown>;
}

export interface Zones {
  title: Rect;
  captions: Rect;
}

export interface ClipFile {
  id: string;
  kept: { start: number; end: number }[];
  words: ClipWord[];
  hook: { lines: string[]; highlight: number[] };
  parts: Part[];
  layout_settings: Record<string, { safe_zones?: Zones } | undefined>;
  captions: { style: string; keywords: string[] };
  /** Only the emphasis and sticker effects are drawn here; the rest is the video's. */
  effects?: Effect[];
}

/** The frame every layout is planned on. */
export const CANVAS = { width: 1080, height: 1920 } as const;

export const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** A clip file as parsed JSON, checked for what drawing needs. */
export function readClipFile(value: unknown, source = 'This clip file'): ClipFile {
  const broken = (reason: string) =>
    new Problem('bad_file', `${source} is broken: ${reason}.`, { fix: 'Make the clip again, or put back an earlier copy of the file.' });
  if (!isObject(value)) throw broken('it is not an object');
  const { id, kept, words, hook, parts, layout_settings: settings, captions } = value;
  if (typeof id !== 'string' || !id) throw broken('it has no name');
  // The id names the clip's caption folder (`<out>/<id>`), so it must not be a path.
  if (id === '.' || id === '..' || id.length > 200 || /[\u0000-\u001f\u007f/\\:]/.test(id)) throw broken('its name is not a plain name (it has a slash or an odd character in it)');
  if (!Array.isArray(kept) || kept.length === 0) throw broken('it keeps nothing of the video');
  if (!Array.isArray(words)) throw broken('it has no words');
  if (!isObject(hook) || !Array.isArray(hook.lines) || !Array.isArray(hook.highlight)) throw broken('it has no hook title');
  if (!Array.isArray(parts) || parts.length === 0) throw broken('it has no parts');
  if (!isObject(settings)) throw broken('it has no layout settings');
  if (!isObject(captions) || typeof captions.style !== 'string' || !Array.isArray(captions.keywords)) throw broken('it has no caption style');
  return value as unknown as ClipFile;
}
