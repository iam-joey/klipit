// The only way in for a document that came from outside (a browser, a model, a database): its version, its shape and bounds, and then what the shape
// cannot say (that the things it names are there, and that the video it describes is one the engine can make).

import { FONT_PAIRS, MOTION_LOOKS } from '../../captions/src/pairs.ts';
import { arr, bool, isPlainObject, Issues, map, num, obj, oneOf, str, type Check, type Issue } from './schema.ts';
import { at, layout, overlaySpans, range, sourceSpans, type Layout } from './timeline.ts';
import type { Anchor, EditDoc } from './types.ts';

export const FORMAT = 'clipkit.edit';
/** Raised only for a change that older readers would get wrong. An older document is brought up to it here when it is read; a newer one is refused. */
export const VERSION = 1;
/** The most a document may be as JSON: a database row holds 2 MB. About three hours of speech. */
export const MAX_BYTES = 1_900_000;
/** The shortest segment, in seconds. */
export const SHORTEST_SEGMENT = 0.1;
/** The longest finished video, in seconds. */
export const MOST_SECONDS = 600;
/**
 * How far segments may be moved about. Each step back in the source is a join the export cannot read straight through, and each reading it must have open at
 * once is a decoder of its own (about 28 MB at 1080p). The engine holds a clip file to the same two numbers (`clips/check.rs`).
 */
export const MOST_STEPS_BACK = 20;
export const MOST_READINGS = 8;
/** The most stretches of the source that the effects, and the close-ups, of a document may come to: over moved segments one item is several. */
export const MOST_LOWERED = 2000;
/**
 * The most colour looks on parts of the video, and the most stretches of the source they may come to (over moved segments one is two): each is work on every
 * frame it covers. A look over the whole video is `look`, and then there are no others. The engine holds a clip file to the same (`clips/effects.rs`).
 */
export const MOST_LOOK_ITEMS = 8;
export const MOST_LOOK_STRETCHES = 9;
/** The most that may begin within any one second (segments, effects and sounds on the finished video; words as said in the source). */
export const PER_SECOND = { segments: 5, words: 20, effects: 8, sounds: 4 };
/** The most that may be on the picture at once. */
/** The text item that holds the hook's words, and its limits. */
export const HOOK_TEXT = 'hook';
export const MOST_HOOK_WORDS = 8;
export const MOST_HOOK_CHARS = 60;
export const HOOK_SECONDS = { least: 0.5, most: 3 };
/** The longest stretch a video can open with, in seconds. */
const MOST_OPENING = 20;

export const AT_ONCE = { effects: 8, zooms: 8, stickers: 4, overlays: 4, texts: 8, motion: 1 };
/**
 * What is dear to draw, by an estimate of its cost. A sticker (with its shadow) is drawn anew for every picture it is on, about a third of a second each on a
 * busy machine, so they are counted in pictures: this many is under ten minutes of the fifteen a render may take. An overlay is a second video to read.
 */
export const MOST_STICKER_PICTURES = 1800;
export const MOST_OVERLAY_SECONDS = MOST_SECONDS;
/** The most motion moments, and the longest one is drawn for, in seconds (a longer one is cut short when it is lowered). The engine holds a clip file to the same. */
export const MOST_MOTION = 12;
export const MOTION_SECONDS = 10;
export const MOTION_KINDS = ['side_text', 'count', 'gauge', 'quote', 'pop'] as const;
export const MOTION_PREFIXES = ['$', '€', '£'];
export const MOTION_SUFFIXES = ['%', 'x', '+', 'K', 'M', 'B'];
/** The most characters of each motion moment's words, by kind. */
export const MOTION_TEXT = { side_text: 40, count: 30, gauge: 30, quote: 140 };
export const MOTION_SUB = 60;
/** The sticker pictures there are (`packages/captions/stickers/index.json`, which a test holds this to): what a `pop` may be. */
export const STICKERS = [
  'clap', 'crying', 'exclamation', 'eyes', 'fire', 'heart', 'hundred', 'laughing', 'mindblown', 'money', 'question', 'raised-hands', 'rocket', 'shocked',
  'skull', 'surprised', 'thinking', 'zap',
];
/** The looks that are our lookup tables (`crates/engine/src/export/looks`): they have a strength, and are drawn whole when none is said. */
export const LUT_LOOKS = ['warm_film', 'teal_orange', 'clean', 'moody', 'mono', 'vintage', 'cinema'];
/** Every look a document may name: the engine's filter looks, which have no strength, and the lookup tables. */
export const LOOKS = ['warm', 'cool', 'punchy', 'bw', 'film', 'dark', 'teal', ...LUT_LOOKS];
/** Records of cuts: far more than the talk of the longest video has fillers and pauses. */
export const MOST_CUTS = 2000;
/** The most files a video is joined from (`crates/engine/limits.json`, `mostTakes`). */
export const MOST_TAKES = 10;
/** The shortest stretch a cut's record may name, in seconds. */
export const SHORTEST_CUT = 0.01;
export const CUT_REASONS = ['filler', 'pause', 'false_start', 'retake', 'hand'];
export const CUT_STRENGTHS = ['light', 'normal', 'strong'];
/** The fonts a brand look may name: those that come with the captions (`packages/captions/fonts/fonts.json`, which a test holds this to). */
export const FONTS = [
  'Inter Bold', 'Inter Medium', 'Nunito Sans SemiBold', 'Nunito Sans Bold', 'Nunito Sans ExtraBold', 'League Gothic', 'Anton', 'Gelasio Bold', 'Gelasio SemiBold Italic',
  'Great Vibes', 'Barlow Condensed Light', 'Quicksand Light', 'Noto Serif Condensed Bold',
];
/** The most stretches of the source that the overlays of a document may come to: each is one more file the export reads. The engine holds a clip file to the same. */
export const MOST_OVERLAY_PIECES = 40;
export const ANIMATIONS = ['onebyone', 'twoatatime', 'popin', 'popline', 'buildup', 'highlight', 'fullline', 'softin', 'lightup'];
export const PLACES = ['below', 'over', 'middle', 'top', 'low', 'chest', 'beside', 'banner', 'behind'];
const DAY = 86_400;

export interface Options {
  /** Lets segments play in another order than the source has them. Off until the editor offers it: everything under it works. */
  reorder?: boolean;
}

const id = str(64, { pattern: /^(?!(?:__proto__|constructor|prototype)$)[A-Za-z0-9_-]{1,64}$/ });
const time = num(0, DAY);
const share = num(0, 1);
export const colour = str(7, { pattern: /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/ });
const name = str(64, { pattern: /^[A-Za-z0-9_-]+$/ });

/** A rectangle of a source picture, in whole pixels. */
const crop = obj({ x: num(0, 16_384, true), y: num(0, 16_384, true), width: num(1, 16_384, true), height: num(1, 16_384, true) });
/** A rectangle of the frame, in whole pixels (that it is inside the canvas of this document is checked with the rest). */
const rect = obj({ x: num(0, 1080, true), y: num(0, 1920, true), width: num(1, 1080, true), height: num(1, 1920, true) });

const anchor: Check = (value, path, issues) => {
  if (!isPlainObject(value)) return issues.add(path, 'must be an object');
  if (Object.hasOwn(value, 't')) obj({ t: time })(value, path, issues);
  else if (Object.hasOwn(value, 'end')) obj({ end: time })(value, path, issues);
  else obj({ src: time }, { asset: id, seg: id })(value, path, issues);
};

const effectParams: Record<string, [required: Record<string, Check>, optional: Record<string, Check>]> = {
  shake: [{}, {}],
  flash: [{}, { mode: oneOf('fade', 'cut'), frames: num(1, 4, true) }],
  whip: [{}, { direction: oneOf('left', 'right') }],
  emphasis: [{}, { colour, scale: num(0.05, 3), line: bool }],
  sticker: [{ emoji: name }, { at: arr(share, 2, 2), size: num(0.05, 3), on: oneOf('chest'), glow: colour }],
  progress_bar: [{}, { colour, position: oneOf('top', 'bottom') }],
  look: [{ name: oneOf(...LOOKS) }, {}],
};

const effect: Check = (value, path, issues) => {
  if (!isPlainObject(value)) return issues.add(path, 'must be an object');
  const kind = typeof value.kind === 'string' && Object.hasOwn(effectParams, value.kind) ? value.kind : null;
  if (!kind) return issues.add(`${path}.kind`, `must be one of ${Object.keys(effectParams).join(', ')}`);
  const [required, optional] = effectParams[kind]!;
  const params = obj(required, { ...optional, sfx: name, sfx_volume: num(0, 2) });
  const needed = Object.keys(required).length > 0;
  obj({ kind: str(20), from: anchor, to: anchor, ...(needed ? { params } : {}) }, { strength: num(0.05, 1), ...(needed ? {} : { params }) })(value, path, issues);
};

const motionFields: Record<string, [required: Record<string, Check>, optional: Record<string, Check>]> = {
  side_text: [{ text: str(MOTION_TEXT.side_text) }, { sub: str(MOTION_SUB) }],
  count: [{ value: num(0, 1e12) }, { text: str(MOTION_TEXT.count), prefix: oneOf(...MOTION_PREFIXES), suffix: oneOf(...MOTION_SUFFIXES) }],
  gauge: [{ value: num(0, 100) }, { text: str(MOTION_TEXT.gauge) }],
  quote: [{ text: str(MOTION_TEXT.quote) }, {}],
  pop: [{ emoji: oneOf(...STICKERS) }, {}],
};

const motionMoment: Check = (value, path, issues) => {
  if (!isPlainObject(value)) return issues.add(path, 'must be an object');
  const kind = typeof value.kind === 'string' && Object.hasOwn(motionFields, value.kind) ? value.kind : null;
  if (!kind) return issues.add(`${path}.kind`, `must be one of ${MOTION_KINDS.join(', ')}`);
  const [required, optional] = motionFields[kind]!;
  obj({ kind: str(20), from: anchor, to: anchor, ...required }, optional)(value, path, issues);
};

const framing = obj({ asset: id, at: time, layout: id }, { crop: map(crop, 8), speaker: str(40), faces: arr(rect, 8) });
const layoutSettings = obj({}, { placement: map(rect, 16), safe_zones: map(rect, 16), corners: map(num(0, 1080), 16), measures: map(num(-1920, 1920), 64), enlargement: num(0, 100) });
const word = obj({ s: time, e: time, text: str(100) }, { asset: id, show: str(100), hidden: bool });
const speechCut = obj({ in: time, out: time, reason: oneOf(...CUT_REASONS) }, { asset: id, level: oneOf(...CUT_STRENGTHS), keep: bool, atStart: bool });
const zoomKey = obj({ at: time, scale: num(1, 4) }, { ease: oneOf('linear', 'in', 'out', 'smooth', 'hold') });

export const endingShape = obj(
  {},
  {
    fade_out: num(0.05, 3),
    audio_fade: num(0.05, 0.6),
    card: obj({ seconds: num(0.5, 6) }, { text: str(80), colour }),
    follow: obj({}, { text: str(40), seconds: num(0.8, 6) }),
    logo: obj({ text: str(30) }, { place: oneOf('top_left', 'top_right', 'bottom_left', 'bottom_right', 'bottom_centre') }),
  },
);

const document = obj(
  {
    format: oneOf(FORMAT),
    version: oneOf(VERSION),
    id,
    rev: num(0, Number.MAX_SAFE_INTEGER, true),
    canvas: obj({ width: oneOf(1080), height: oneOf(1920, 1080, 1350, 608), fps: num(1, 120) }),
    assets: map(obj({ kind: oneOf('video', 'image', 'audio') }, { width: num(1, 16_384, true), height: num(1, 16_384, true), duration: time, fps: num(1, 240) }), 100, 1),
    video: obj({
      order: arr(id, 500, 1),
      segments: map(obj({ asset: id, in: time, out: time }, { volume: num(0, 2), transition: obj({ kind: oneOf('dissolve', 'slide', 'dip', 'leak') }) }), 500, 1),
    }),
    framing: map(framing, 2000, 1),
    layouts: map(layoutSettings, 40, 1),
    captions: obj(
      { style: str(40, { pattern: /^[a-z0-9_]+$/ }), keywords: arr(str(60), 100), words: map(word, 30_000) },
      { off: bool, anim: oneOf(...ANIMATIONS), place: oneOf(...PLACES), swears: oneOf('show', 'star', 'star_mute', 'star_bleep') },
    ),
  },
  {
    title: obj({ lines: arr(str(120), 6, 1), highlight: arr(num(0, 500, true), 100) }, { short: str(60) }),
    opening: obj({ start: time, end: time }, { first: bool }),
    overlays: map(obj({ asset: id, from: anchor, to: anchor }, { in: time, fit: oneOf('cover', 'contain'), rect, opacity: share, volume: num(0, 2) }), 200),
    texts: map(obj({ kind: oneOf('text', 'image'), from: anchor, to: anchor, x: share, y: share }, { text: str(200), style: name, asset: id, width: share }), 200),
    zooms: map(obj({ from: anchor, to: anchor, keys: arr(zoomKey, 20, 1) }, { focus: obj({ x: share, y: share }) }), 500),
    effects: map(effect, 500),
    motion: map(motionMoment, MOST_MOTION),
    motionOff: bool,
    motionStyle: obj({ look: oneOf(...MOTION_LOOKS), accent: colour, fonts: oneOf(...Object.keys(FONT_PAIRS)) }),
    look: obj({ name: oneOf(...LOOKS) }, { strength: num(0.05, 1) }),
    cuts: map(speechCut, MOST_CUTS),
    cutStrength: oneOf(...CUT_STRENGTHS),
    takes: arr(time, MOST_TAKES, 2),
    tightened: bool,
    brand: obj({}, { font: oneOf(...FONTS), text: colour, accent: colour }),
    audio: obj(
      {},
      {
        voice: obj({}, { gain: num(-40, 12), clean: oneOf('off', 'light', 'strong'), level: bool }),
        music: obj({ asset: id }, { offset: time, level: num(-40, 6), duck: num(0, 18), swell: num(0, 12), fadeInMs: num(0, 10_000, true), fadeOutMs: num(0, 10_000, true) }),
        sfx: map(obj({ name, at: anchor }, { volume: num(0, 2) }), 200),
      },
    ),
    ending: endingShape,
  },
);

/** Whether more than `most` of these moments lie within one second of each other. */
function crowded(times: number[], most: number): boolean {
  const sorted = [...times].sort((a, b) => a - b);
  return sorted.some((t, index) => index >= most && t - sorted[index - most]! < 1 - 1e-6);
}

/** The most of these stretches that are on at one moment. */
function atOnce(stretches: { start: number; end: number }[]): number {
  // An end before a start at the same moment: stretches that only touch are not on together.
  const edges = stretches.flatMap(({ start, end }) => [[start, 1], [end - 1e-6, -1]] as const).sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  let [on, most] = [0, 0];
  for (const [, step] of edges) most = Math.max(most, (on += step));
  return most;
}

/** How many readings of the source are needed to play stretches starting at `starts` in this order, each reading going forward only (the export's rule). */
function readings(starts: number[]): number {
  const reached: number[] = [];
  for (const start of starts) {
    // The one that has the least to pass over.
    let near = -1;
    reached.forEach((last, index) => {
      if (last <= start && (near < 0 || last > reached[near]!)) near = index;
    });
    if (near < 0) reached.push(start);
    else reached[near] = start;
  }
  return reached.length;
}

/** The limits on how much is on the video: what it costs to draw goes with these, not with the size of the document. */
function load(doc: EditDoc, lay: Layout, issues: Issues): void {
  if (lay.duration > MOST_SECONDS + 1e-6) issues.add('video', `the video must be at most ${MOST_SECONDS / 60} minutes long`);
  if (crowded(lay.segments.map((s) => s.start), PER_SECOND.segments)) issues.add('video.order', `at most ${PER_SECOND.segments} segments can begin in one second`);
  const starts = lay.segments.map((s) => s.in);
  if (starts.filter((start, index) => index > 0 && start < starts[index - 1]!).length > MOST_STEPS_BACK) issues.add('video.order', `segments are moved back more than ${MOST_STEPS_BACK} times`);
  else if (readings(starts) > MOST_READINGS) issues.add('video.order', 'segments are moved about too much');

  const said = new Map<string, number[]>();
  for (const w of Object.values(doc.captions.words)) {
    const key = w.asset ?? lay.asset;
    if (!said.has(key)) said.set(key, []);
    said.get(key)!.push(w.s);
  }
  if ([...said.values()].some((times) => crowded(times, PER_SECOND.words))) issues.add('captions.words', `at most ${PER_SECOND.words} words can begin in one second`);

  const items = (name: 'effects' | 'zooms' | 'overlays' | 'texts' | 'motion') => {
    const stretches: { start: number; end: number }[] = [];
    // (A look over the whole video is one more effect in the clip file.)
    let lowered = name === 'effects' && doc.look ? 1 : 0;
    for (const item of Object.values(doc[name] ?? {})) {
      const run = range(lay, item.from, item.to);
      if (!run) continue;
      stretches.push(run);
      // (Only counted until there are too many: working them all out is the very cost that is being kept out.)
      if ((name === 'effects' || name === 'zooms') && lowered <= MOST_LOWERED) lowered += sourceSpans(lay, run.source).length;
      if (name === 'overlays') lowered += overlaySpans(lay, run).length;
    }
    if (lowered > (name === 'overlays' ? MOST_OVERLAY_PIECES : MOST_LOWERED)) issues.add(name, 'there are too many of these over moved segments');
    if (atOnce(stretches) > AT_ONCE[name]) issues.add(name, `at most ${AT_ONCE[name]} can be on at once`);
    return stretches;
  };
  if (crowded(items('effects').map((s) => s.start), PER_SECOND.effects)) issues.add('effects', `at most ${PER_SECOND.effects} effects can begin in one second`);
  items('zooms');
  const seconds = (stretches: { start: number; end: number }[]) => stretches.reduce((sum, s) => sum + s.end - s.start, 0);
  if (seconds(items('overlays')) > MOST_OVERLAY_SECONDS + 1e-6) issues.add('overlays', `there can be ${MOST_OVERLAY_SECONDS} seconds of them in all`);
  items('texts');
  items('motion');
  const stickers = Object.values(doc.effects ?? {}).flatMap((e) => (e.kind === 'sticker' ? (range(lay, e.from, e.to) ?? []) : []));
  if (atOnce(stickers) > AT_ONCE.stickers) issues.add('effects', `at most ${AT_ONCE.stickers} stickers can be on at once`);
  // (The export draws at the source's rate, which may be higher than the canvas's.)
  const fps = Math.max(doc.canvas.fps, doc.assets[lay.asset]?.fps ?? 0);
  if (seconds(stickers) * fps > MOST_STICKER_PICTURES + 1e-6) issues.add('effects', `stickers can be on screen for ${Math.floor(MOST_STICKER_PICTURES / fps)} seconds in all`);
  const sounds = Object.values(doc.audio?.sfx ?? {}).flatMap((sound) => at(lay, sound.at) ?? []);
  if (crowded(sounds, PER_SECOND.sounds)) issues.add('audio.sfx', `at most ${PER_SECOND.sounds} sounds can begin in one second`);
}

/** What the shape cannot say. Only for a document that has the right shape. */
function cross(doc: EditDoc, options: Options, issues: Issues): void {
  const asset = (path: string, key: string, ...kinds: string[]) => {
    if (!Object.hasOwn(doc.assets, key)) issues.add(path, `"${key}" is not an asset`);
    else if (!kinds.includes(doc.assets[key]!.kind)) issues.add(path, `"${key}" is not ${kinds.join(' or ')}`);
  };
  const { order, segments } = doc.video;
  const before = issues.list.length;
  if (new Set(order).size !== order.length) issues.add('video.order', 'names a segment twice');
  for (const key of order) if (!Object.hasOwn(segments, key)) issues.add('video.order', `"${key}" is not a segment`);
  for (const key of Object.keys(segments)) if (!order.includes(key)) issues.add(`video.segments.${key}`, 'is not in video.order');
  if (issues.list.length > before) return;

  // One source video for now: the clip file of the engine holds one.
  const main = segments[order[0]!]!.asset;
  asset('video.segments', main, 'video');
  const video = Object.hasOwn(doc.assets, main) ? doc.assets[main]! : null;
  if (!video) return;
  if (video.width === undefined || video.height === undefined || video.duration === undefined || video.fps === undefined) return issues.add(`assets.${main}`, 'needs width, height, duration and fps');
  const { width, height, duration } = video as Required<typeof video>;
  for (const [key, s] of Object.entries(segments)) {
    const path = `video.segments.${key}`;
    if (!Object.hasOwn(doc.assets, s.asset)) asset(`${path}.asset`, s.asset, 'video');
    else if (s.asset !== main) issues.add(`${path}.asset`, 'the video is cut from one source for now');
    if (s.out - s.in < SHORTEST_SEGMENT - 1e-9) issues.add(path, `must be at least ${SHORTEST_SEGMENT} seconds long`);
    if (s.out > duration + 0.05 || s.in > duration - SHORTEST_SEGMENT + 1e-9) issues.add(path, 'reaches past the end of its source');
  }
  // (The first file starts where the video does, and each after the one before.)
  if (doc.takes && (doc.takes[0] !== 0 || doc.takes.some((start, index) => start >= duration || (index > 0 && start <= doc.takes![index - 1]!)))) issues.add('takes', 'must start at 0 and go forward, within the source');
  const bySource = order.map((key) => segments[key]!).sort((a, b) => a.in - b.in);
  if (bySource.some((s, index) => index > 0 && s.in < bySource[index - 1]!.out)) issues.add('video.segments', 'two segments show the same moment of the source');
  if (!options.reorder && order.some((key, index) => index > 0 && segments[key]!.in < segments[order[index - 1]!]!.in)) issues.add('video.order', 'segments cannot be put in another order than the source has them');

  const starts = new Set<string>();
  for (const [key, f] of Object.entries(doc.framing)) {
    const path = `framing.${key}`;
    asset(`${path}.asset`, f.asset, 'video');
    if (!Object.hasOwn(doc.layouts, f.layout)) issues.add(`${path}.layout`, `"${f.layout}" is not a layout`);
    if (starts.has(`${f.asset} ${f.at}`)) issues.add(`${path}.at`, 'another framing starts at the same moment');
    starts.add(`${f.asset} ${f.at}`);
    if (f.asset === main) {
      if (f.at > duration) issues.add(`${path}.at`, 'is past the end of the source');
      for (const r of Object.values(f.crop ?? {})) if (r.x + r.width > width || r.y + r.height > height) issues.add(`${path}.crop`, 'reaches outside the picture');
    }
  }
  if (!Object.values(doc.framing).some((f) => f.asset === main)) issues.add('framing', 'does not say how the source of the video is framed');

  for (const [key, w] of Object.entries(doc.captions.words)) {
    const path = `captions.words.${key}`;
    if (w.asset !== undefined) asset(`${path}.asset`, w.asset, 'video', 'audio');
    if (w.e < w.s) issues.add(path, 'ends before it starts');
    if ((w.asset ?? main) === main && w.s > duration) issues.add(`${path}.s`, 'is past the end of the source');
  }
  for (const [key, c] of Object.entries(doc.cuts ?? {})) {
    const path = `cuts.${key}`;
    if (c.asset !== undefined) asset(`${path}.asset`, c.asset, 'video');
    if (c.out - c.in < SHORTEST_CUT - 1e-9) issues.add(path, `must be at least ${SHORTEST_CUT} seconds long`);
    if ((c.asset ?? main) === main && c.out > duration + 0.05) issues.add(`${path}.out`, 'is past the end of the source');
  }
  if (doc.title) {
    // (Spaces as the engine counts them: U+FEFF is not one there.)
    const words = doc.title.lines.join(' ').split(/[^\S\ufeff]+/).filter(Boolean).length;
    if (doc.title.highlight.some((n) => n >= words) || new Set(doc.title.highlight).size !== doc.title.highlight.length) issues.add('title.highlight', 'must name different words of the title');
  }

  const inCanvas = (path: string, r: { x: number; y: number; width: number; height: number }) => {
    if (r.x + r.width > doc.canvas.width || r.y + r.height > doc.canvas.height) issues.add(path, 'reaches outside the frame');
  };
  for (const [key, layoutSettings] of Object.entries(doc.layouts)) {
    for (const part of ['placement', 'safe_zones'] as const) {
      for (const [piece, r] of Object.entries(layoutSettings[part] ?? {})) inCanvas(`layouts.${key}.${part}.${piece}`, r);
    }
  }
  for (const [key, o] of Object.entries(doc.overlays ?? {})) if (o.rect) inCanvas(`overlays.${key}.rect`, o.rect);
  for (const [key, f] of Object.entries(doc.framing)) f.faces?.forEach((r, index) => inCanvas(`framing.${key}.faces.${index}`, r));

  const anchored = (path: string, a: Anchor) => {
    if (!('src' in a)) return;
    if (a.asset !== undefined) asset(`${path}.asset`, a.asset, 'video');
    if (a.seg !== undefined && !Object.hasOwn(segments, a.seg)) issues.add(`${path}.seg`, `"${a.seg}" is not a segment`);
  };
  const ends = (path: string, item: { from: Anchor; to: Anchor }) => {
    anchored(`${path}.from`, item.from);
    anchored(`${path}.to`, item.to);
  };
  for (const [key, o] of Object.entries(doc.overlays ?? {})) {
    asset(`overlays.${key}.asset`, o.asset, 'video', 'image');
    ends(`overlays.${key}`, o);
  }
  for (const [key, t] of Object.entries(doc.texts ?? {})) {
    if (t.kind === 'text' && t.text === undefined) issues.add(`texts.${key}.text`, 'is missing');
    if (t.kind === 'image' && t.asset === undefined) issues.add(`texts.${key}.asset`, 'is missing');
    if (t.asset !== undefined) asset(`texts.${key}.asset`, t.asset, 'image');
    ends(`texts.${key}`, t);
  }
  const hook = doc.texts?.[HOOK_TEXT];
  // The hook's words: a few words on the first seconds of the video.
  if (hook) {
    const path = `texts.${HOOK_TEXT}`;
    const seconds = 't' in hook.to ? hook.to.t : NaN;
    if (hook.kind !== 'text') issues.add(`${path}.kind`, 'must be text');
    else if (hook.text !== undefined && (!hook.text.trim() || [...hook.text].length > MOST_HOOK_CHARS || hook.text.trim().split(/\s+/).length > MOST_HOOK_WORDS))
      issues.add(`${path}.text`, `must be 1 to ${MOST_HOOK_WORDS} words, at most ${MOST_HOOK_CHARS} characters`);
    if (!('t' in hook.from) || hook.from.t !== 0) issues.add(`${path}.from`, 'must be the start of the video');
    if (!(seconds >= HOOK_SECONDS.least && seconds <= HOOK_SECONDS.most)) issues.add(`${path}.to`, `must be ${HOOK_SECONDS.least} to ${HOOK_SECONDS.most} seconds in`);
  }
  if (doc.opening) {
    const { start, end } = doc.opening;
    if (!(end > start && end - start <= MOST_OPENING && start <= duration)) issues.add('opening', `must be at most ${MOST_OPENING} seconds of the source video`);
  }
  for (const [key, z] of Object.entries(doc.zooms ?? {})) {
    ends(`zooms.${key}`, z);
    if (z.keys.some((k, index) => index > 0 && k.at < z.keys[index - 1]!.at)) issues.add(`zooms.${key}.keys`, 'must be in the order of their times');
  }
  for (const [key, e] of Object.entries(doc.effects ?? {})) ends(`effects.${key}`, e);
  for (const [key, m] of Object.entries(doc.motion ?? {})) ends(`motion.${key}`, m);
  if (doc.audio?.music) asset('audio.music.asset', doc.audio.music.asset, 'audio');
  for (const [key, s] of Object.entries(doc.audio?.sfx ?? {})) anchored(`audio.sfx.${key}.at`, s.at);
  if (issues.list.length > before) return;

  // The engine takes one progress bar and no two colour looks at once.
  const lay = layout(doc, { frames: false });
  load(doc, lay, issues);
  if (issues.list.length > before) return;
  const effects = Object.entries(doc.effects ?? {});
  if (effects.filter(([, e]) => e.kind === 'progress_bar').length > 1) issues.add('effects', 'a video has one progress bar at most');
  const looks = effects.filter(([, e]) => e.kind === 'look');
  if (looks.length > MOST_LOOK_ITEMS) issues.add('effects', `at most ${MOST_LOOK_ITEMS} colour looks on parts of the video`);
  else if (looks.reduce((sum, [, e]) => sum + sourceSpans(lay, range(lay, e.from, e.to)?.source ?? []).length, 0) > MOST_LOOK_STRETCHES)
    issues.add('effects', 'there are too many colour looks over moved segments');
  if (doc.look && looks.length) issues.add('effects', 'a video with a colour look over all of it has no other looks');
  const shown = looks.flatMap(([, e]) => range(lay, e.from, e.to) ?? []).sort((a, b) => a.start - b.start);
  if (shown.some((one, index) => index > 0 && one.start < shown[index - 1]!.end - 1e-6)) issues.add('effects', 'two colour looks overlap');
}

export type Parsed = { ok: true; doc: EditDoc } | { ok: false; errors: Issue[] };

/** Reads a document, from its JSON text or from parsed JSON. It never throws. A good one comes back as a copy of its own. */
export function parseEditDoc(input: unknown, options: Options = {}): Parsed {
  const fail = (message: string, path = ''): Parsed => ({ ok: false, errors: [{ path, message }] });
  let value = input;
  if (typeof input === 'string') {
    if (input.length > MAX_BYTES) return fail('the document is too big');
    try {
      value = JSON.parse(input);
    } catch {
      return fail('is not JSON');
    }
  }
  try {
    if (!isPlainObject(value) || value.format !== FORMAT) return fail(`is not an edit document`, 'format');
    if (typeof value.version === 'number' && value.version > VERSION) return fail('was made by a newer version of Clipkit', 'version');
    const issues = new Issues();
    document(value, '', issues);
    if (issues.list.length) return { ok: false, errors: issues.list };
    // The shape is bounded now, so it can be written out; what is kept is what that says.
    const text = JSON.stringify(value);
    if (new TextEncoder().encode(text).length > MAX_BYTES) return fail('the document is too big');
    const doc = JSON.parse(text) as EditDoc;
    cross(doc, options, issues);
    return issues.list.length ? { ok: false, errors: issues.list } : { ok: true, doc };
  } catch (error) {
    // (A value made by hand with a getter that throws, or the like: a fault of the document all the same.)
    return fail(`could not be read: ${error instanceof Error ? error.message.slice(0, 100) : 'unknown fault'}`);
  }
}
