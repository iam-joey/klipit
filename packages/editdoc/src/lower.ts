// The one reading of an edit document: it is lowered to the clip file that the captions library draws and the engine renders. The browser calls this for
// the preview and the server calls it before an export, so the two cannot read a document differently. It takes a document that passed `parseEditDoc`.

import type { ClipFile } from '../../captions/src/clipfile.ts';
import { FONT_PAIRS } from '../../captions/src/pairs.ts';
import type { Issue } from './schema.ts';
import { layout, overlaySpans, range, sourceRun, sourcePieces, sourceSpans, type Layout, type Span } from './timeline.ts';
import type { Anchor, EditDoc } from './types.ts';
import { HOOK_TEXT, LUT_LOOKS, MOTION_SECONDS, SHORTEST_SEGMENT } from './validate.ts';

/** What the server knows about the source video and the document does not say (a document holds ids, never paths or links). */
export interface Source {
  /** The video's work folder, its link or path, title, language and the speech model its words come from. */
  key: string;
  origin: string;
  title: string;
  language: string;
  transcript: string;
  /** As measured from the file. What the document says of these is for the editor's screen only. */
  width: number;
  height: number;
  duration: number;
  /** The sound file or library track an audio asset of the document stands for. */
  track?: (asset: string) => string | undefined;
  /** Whether the server holds the file of a video or picture asset, to give the render (b-roll, the brand logo). An overlay of one it does not hold cannot be exported. */
  file?: (asset: string) => boolean;
}

export interface Cue {
  at: number;
  name: string;
  volume?: number;
}

/** The whole clip file as the engine reads it (`crates/engine/src/clips`, version 2), which refuses fields it does not know. */
export type EngineClip = ClipFile & {
  version: 2;
  video: { key: string; origin: string; title: string; duration: number; width: number; height: number; language: string; transcript: string };
  cuts: { reason: 'hand'; earliest: number; latest: number; hide: 'zoom' }[];
  words: { text: string; start: number; end: number; confidence: number; fix?: { change: 'removed' } | { change: 'text'; text: string } }[];
  captions: { style: string; keywords: string[]; swears: string };
  zooms: { at: number; zoom: number }[];
  sounds: { on: boolean; volume: number; auto: boolean; cues: Cue[] };
  voice?: { clean: 'off' | 'light' | 'strong'; level: boolean };
  music?: { track: string; offset?: number; level?: number; duck?: number; swell?: number; fade_in_ms?: number; fade_out_ms?: number };
  steps: [];
};

export interface Lowered {
  clip: EngineClip;
  /** The ids of the document's motion moments, in the order they have in `clip.motion`. */
  motion: string[];
  /** What the document asks for that the engine cannot draw yet. An export must not go ahead in silence without it. */
  unsupported: string[];
}

/** The document asks for more of the source than there is. */
export class SourceMismatch extends Error {
  issues: Issue[];
  constructor(issues: Issue[]) {
    super(`the document does not fit its source video: ${issues[0]!.path}: ${issues[0]!.message}`);
    this.issues = issues.slice(0, 30);
  }
}

/** The entries of a map by id. A map's own order is not kept by undo, so nothing that is drawn may follow it. */
const byId = <T>(map: Record<string, T> = {}): [string, T][] => Object.entries(map).sort(([a], [b]) => (a < b ? -1 : 1));

/** Refuses what reaches past the measured source. */
function fits(doc: EditDoc, lay: Layout, { width, height, duration }: Source): void {
  if (!(Number.isInteger(width) && width > 0 && Number.isInteger(height) && height > 0 && Number.isFinite(duration) && duration > 0)) throw new Error('the source video has not been measured');
  const issues: Issue[] = [];
  for (const s of lay.segments) {
    if (s.out > duration + 0.05 || s.in > duration - SHORTEST_SEGMENT + 1e-9) issues.push({ path: `video.segments.${s.id}`, message: 'reaches past the end of the source video' });
  }
  const framing = byId(doc.framing).filter(([, f]) => f.asset === lay.asset);
  for (const [id, f] of framing) {
    if (Object.values(f.crop ?? {}).some((r) => r.x + r.width > width || r.y + r.height > height)) issues.push({ path: `framing.${id}.crop`, message: 'reaches outside the picture of the source video' });
  }
  if (!framing.some(([, f]) => f.at <= duration)) issues.push({ path: 'framing', message: 'does not say how the source video is framed' });
  if (issues.length) throw new SourceMismatch(issues);
}

/** `value` without its `undefined` fields: a field is there or it is not. */
const given = <T extends object>(value: T): T => Object.fromEntries(Object.entries(value).filter(([, v]) => v !== undefined)) as T;

export function toClipFile(doc: EditDoc, source: Source): Lowered {
  const unsupported: string[] = [];
  // Exact seconds, as the clip file and the engine count: `layout`'s whole frames are for what is shown.
  const lay = layout(doc, { frames: false });
  const main = lay.asset;
  fits(doc, lay, source);
  const { width, height, duration } = source;
  const inside = (time: number) => Math.min(duration, Math.max(0, time));

  // Segments that carry straight on from the one before are one kept part (a split alone changes nothing).
  const kept: Span[] = [];
  const joins: (string | undefined)[] = [];
  for (const segment of lay.segments) {
    const last = kept.at(-1);
    if (last && segment.in === last.end && !segment.transition) last.end = inside(segment.out);
    else {
      if (last) joins.push(segment.transition?.kind);
      kept.push({ start: inside(segment.in), end: inside(segment.out) });
    }
    if (segment.volume !== undefined && segment.volume !== 1) unsupported.push(`video.segments.${segment.id}.volume`);
  }
  const first = Math.min(...kept.map((part) => part.start));
  const last = Math.max(...kept.map((part) => part.end));
  // The engine has one move for all of a clip's cuts.
  const moves = new Set(joins);
  const cuts = moves.size === 1 ? joins[0] : undefined;
  if (moves.size > 1) unsupported.push('video.segments: the cuts do not all move the same way');

  const words = byId(doc.captions.words)
    .map(([, w]) => w)
    .filter((w) => (w.asset ?? main) === main && w.s <= duration)
    .sort((a, b) => a.s - b.s || a.e - b.e)
    .map((w) => ({
      text: w.text,
      start: w.s,
      end: inside(w.e),
      confidence: 1,
      ...(w.hidden ? { fix: { change: 'removed' as const } } : w.show !== undefined ? { fix: { change: 'text' as const, text: w.show } } : {}),
    }));

  const parts = Object.values(doc.framing)
    .filter((f) => f.asset === main && f.at <= duration)
    .sort((a, b) => a.at - b.at)
    .map((f) => given({ start: f.at, layout: f.layout, crop: f.crop, speaker: f.speaker, faces: f.faces }));
  // The engine wants the first to hold from the start of what is used.
  parts[0]!.start = Math.min(parts[0]!.start, first);

  /** The stretches of the source under an item from one anchor to another; none when all of it was cut out. */
  const stretches = (from: Anchor, to: Anchor): Span[] => {
    const run = range(lay, from, to);
    return run ? sourceSpans(lay, run.source).map((s) => ({ start: inside(s.start), end: inside(s.end) })).filter((s) => s.end - s.start >= 1e-3) : [];
  };

  // (The clip file takes half a strength for one that is not said; a lookup table look is meant whole.)
  const lookStrength = (name: unknown, strength: number | undefined) => strength ?? (LUT_LOOKS.includes(name as string) ? 1 : undefined);

  const effects: NonNullable<ClipFile['effects']> = [];
  for (const [id, effect] of byId(doc.effects)) {
    let spans = stretches(effect.from, effect.to);
    if (effect.kind === 'progress_bar' && spans.length > 1) {
      unsupported.push(`effects.${id}: a progress bar over moved segments that does not cover the video`);
      spans = [];
    }
    // (Over moved segments one item may be two stretches of the source. A flash or a whip happens once, where it first shows; so does an item's sound.)
    if (effect.kind === 'flash' || effect.kind === 'whip') spans = spans.slice(0, 1);
    for (const [index, span] of spans.entries()) {
      const params = index && effect.params ? given({ ...effect.params, sfx: undefined, sfx_volume: undefined }) : effect.params;
      const strength = effect.kind === 'look' ? lookStrength(effect.params?.name, effect.strength) : effect.strength;
      effects.push(given({ kind: effect.kind, start: span.start, end: span.end, strength, params }));
    }
  }
  if (doc.look) effects.push(given({ kind: 'look', start: first, end: last, strength: lookStrength(doc.look.name, doc.look.strength), params: { name: doc.look.name } }));

  // Held close-ups are steps on the source's clock: at each edge of one, the close-up that started last of those that are on.
  const held: (Span & { scale: number; order: number })[] = [];
  for (const [id, zoom] of byId(doc.zooms)) {
    if (zoom.keys.length !== 1) unsupported.push(`zooms.${id}: a moving zoom`);
    else {
      if (zoom.focus) unsupported.push(`zooms.${id}.focus`);
      for (const span of stretches(zoom.from, zoom.to)) held.push({ ...span, scale: zoom.keys[0]!.scale, order: range(lay, zoom.from, zoom.to)!.start });
    }
  }
  const zooms: { at: number; zoom: number }[] = [];
  for (const edge of [...new Set(held.flatMap((h) => [h.start, h.end]))].sort((a, b) => a - b)) {
    const on = held.filter((h) => h.start <= edge && edge < h.end).sort((a, b) => a.start - b.start || a.order - b.order);
    const zoom = on.at(-1)?.scale ?? 1;
    if (zoom !== (zooms.at(-1)?.zoom ?? 1)) zooms.push({ at: edge, zoom });
  }

  // A motion moment is drawn once, where it first shows.
  const moments: { id: string; moment: NonNullable<ClipFile['motion']>[number] }[] = [];
  for (const [id, moment] of doc.motionOff ? [] : byId(doc.motion)) {
    const [span] = stretches(moment.from, moment.to);
    if (!span) continue;
    const { kind, text, sub, value, prefix, suffix, emoji } = moment;
    moments.push({ id, moment: given({ kind, start: span.start, end: Math.min(span.end, span.start + MOTION_SECONDS), text, sub, value, prefix, suffix, emoji }) });
  }
  moments.sort((a, b) => a.moment.start - b.moment.start);
  const motion = moments.map(({ moment }) => moment);

  const cues: Cue[] = [];
  for (const [, sound] of byId(doc.audio?.sfx)) {
    const { at } = sound;
    let moment: number | undefined;
    if ('src' in at) moment = sourceRun(lay, at.asset ?? main, at.src, at.src, at.seg) ? at.src : undefined;
    else moment = momentAt(lay, 't' in at ? at.t : lay.duration - at.end);
    if (moment !== undefined) cues.push(given({ at: inside(moment), name: sound.name, volume: sound.volume }));
  }

  let music: EngineClip['music'];
  const bed = doc.audio?.music;
  if (bed) {
    const track = source.track?.(bed.asset);
    if (track) music = given({ track, offset: bed.offset, level: bed.level, duck: bed.duck, swell: bed.swell, fade_in_ms: bed.fadeInMs, fade_out_ms: bed.fadeOutMs });
    else unsupported.push('audio.music: no track is known for it');
  }
  if (doc.audio?.voice?.gain) unsupported.push('audio.voice.gain');
  const { clean = 'off', level = false } = doc.audio?.voice ?? {};
  const voice = clean !== 'off' || level ? { clean, level } : undefined;
  // Overlays: one entry for each stretch of the source, the asset carrying on where the last stretch stopped.
  const overlays: NonNullable<ClipFile['overlays']> = [];
  for (const [id, overlay] of byId(doc.overlays)) {
    const kind = doc.assets[overlay.asset]?.kind;
    if ((kind !== 'video' && kind !== 'image') || !source.file?.(overlay.asset)) {
      unsupported.push(`overlays.${id}`);
      continue;
    }
    if (overlay.volume) unsupported.push(`overlays.${id}.volume`);
    const run = range(lay, overlay.from, overlay.to);
    let from = overlay.in ?? 0;
    for (const span of run ? overlaySpans(lay, run) : []) {
      const [start, end] = [inside(span.start), inside(span.end)];
      if (end - start < 1e-3) continue;
      overlays.push(given({ asset: overlay.asset, kind, start, end, from: kind === 'video' && from ? from : undefined, fit: overlay.fit, rect: overlay.rect, opacity: overlay.opacity }));
      from += end - start;
    }
  }
  // Of the text items, the export draws the hook's words.
  const hook = doc.texts?.[HOOK_TEXT];
  const hookWords = hook?.kind === 'text' && hook.text && 't' in hook.to ? { text: hook.text.trim(), seconds: hook.to.t } : undefined;
  for (const [id] of byId(doc.texts)) if (id !== HOOK_TEXT || !hookWords) unsupported.push(`texts.${id}`);
  // Opening with the best moment (`played.ts` and the engine decide whether the moment can still be shown first).
  const opening = doc.opening?.first ? { start: inside(doc.opening.start), end: inside(doc.opening.end), by: 'manual' as const } : undefined;

  const { off, anim, place } = doc.captions;
  // (608 tall in the 1080 wide frame is 16:9, exported at 1920 x 1080.)
  const size = doc.canvas.height === 1080 ? '1:1' : doc.canvas.height === 1350 ? '4:5' : doc.canvas.height === 608 ? '16:9' : undefined;
  // The motion design's accent and first font are the words' too; what the brand kit says comes first. The clean look's words
  // have their own, in their caption style.
  const design = doc.motionStyle;
  const brand = { ...(design && design.look !== 'clean' && { font: FONT_PAIRS[design.fonts][0], accent: design.accent }), ...doc.brand };
  const recipe = given({
    name: 'edit',
    tightened: doc.tightened || undefined,
    captions: given({ off, anim, place }),
    // With no title of its own the clip file still has to name one (the engine asks), and the style says not to draw it.
    title: doc.title ? undefined : { mode: 'off' as const },
    ending: doc.ending,
    size,
    cuts,
    brand: Object.keys(brand).length ? brand : undefined,
    best_first: opening ? true : undefined,
  }) as NonNullable<ClipFile['recipe']>;
  const fallback = [...source.title.replace(/[\u0000-\u001f\u007f-\u009f]+/g, ' ').trim()].slice(0, 60).join('') || 'Clip';

  const clip: EngineClip = {
    version: 2,
    id: doc.id,
    video: { key: source.key, origin: source.origin, title: source.title, duration, width, height, language: source.language, transcript: source.transcript },
    kept,
    // (A cut's room is where the parts on its two sides end and begin, whichever comes first in the source.)
    cuts: kept.slice(1).map((part, index) => ({ reason: 'hand', earliest: kept[index]!.end, latest: part.start, hide: 'zoom' })),
    words,
    hook: doc.title ? given({ lines: doc.title.lines, highlight: doc.title.highlight, short: doc.title.short }) : { lines: [fallback], highlight: [] },
    parts,
    layout_settings: doc.layouts as EngineClip['layout_settings'],
    captions: { style: doc.captions.style, keywords: doc.captions.keywords, swears: doc.captions.swears ?? 'show' },
    zooms,
    ...(effects.length ? { effects } : {}),
    ...(overlays.length ? { overlays } : {}),
    ...(motion.length ? { motion } : {}),
    ...(design ? { motion_style: design } : {}),
    recipe,
    ...(opening ? { best_moment: opening } : {}),
    ...(hookWords ? { hook_words: hookWords } : {}),
    sounds: { on: cues.length > 0, volume: 1, auto: false, cues },
    ...(voice ? { voice } : {}),
    ...(music ? { music } : {}),
    steps: [],
  };
  return { clip, motion: moments.map(({ id }) => id), unsupported };
}

/** The moment of the source that plays at output time `t`. */
const momentAt = (lay: Layout, t: number): number | undefined => sourcePieces(lay, Math.max(0, Math.min(t, lay.duration - 0.01)), lay.duration)[0]?.start;
