// The clip as it is played when its style opens with its best moment: the moment (the lead) first, then the clip from its own first frame.
//
// The clip file keeps the clip as it always was and names the moment (`best_moment`, seconds of the source video, inside the clip). `leadOf` is the one
// rule for whether the moment plays first; it is the twin of `ClipFile::lead` in the engine (`crates/engine/src/clips/best_first.rs`), and both are held to
// the cases in `test/fixtures/lead.json`, so the words drawn and the picture cut can never disagree about it. `played` turns the clip into one in which
// the lead is an ordinary kept part before the first, so that everything the scene draws (words, title, badge, card) follows the longer clock by itself.

import type { ClipFile, Effect, Part } from './clipfile.ts';
import { timeline } from './timeline.ts';

/** The numbers of the rule: the same as the engine's `settings.json` (`best_first`), which the shared cases check. All are seconds. */
export const LEAD_NUMBERS = {
  /** A clip shorter than this is not opened with its best moment. */
  shortest_clip: 20,
  /** A moment shorter or longer than these is not shown first: the lead is five seconds at least. A moment that begins less far into the clip than it is long is not shown first either. */
  plays_from: 5,
  plays_to: 8,
  /** How far a moment may reach outside the kept part it is in and still count as inside it. */
  edge: 0.05,
  /** The most the video runs with its lead in front of the clip (the lead counts in the length): a clip longer than this with it plays without it. */
  longest_total: 60,
} as const;

/** The floor is compared with this much leeway: a moment made five seconds long by adding seconds is, to the last bit, a hair under it. */
const FLOOR = 1e-6;

/** Where the copy of the best moment is put in the made-up seconds of `played`: this long before the clip's first moment. */
const GAP = 10;
/** A word, an effect or a part that begins a hair before what it belongs to still belongs to it. */
const EARLY = 0.02;
const START = 0.05;

export interface Lead {
  start: number;
  end: number;
}

/** The stretch of the source video that plays before the clip, or null when the clip plays from its beginning: the engine's `ClipFile::lead`, rule for rule. */
export function leadOf(clip: ClipFile): Lead | null {
  const moment = clip.best_moment;
  if (!clip.recipe?.best_first || !moment) return null;
  const { shortest_clip, plays_from, plays_to, edge, longest_total } = LEAD_NUMBERS;
  const total = clip.kept.reduce((seconds, part) => seconds + (part.end - part.start), 0);
  if (total < shortest_clip) return null;
  // Seconds of the clip before the kept part looked at.
  let before = 0;
  for (const part of clip.kept) {
    if (part.start - edge <= moment.start && moment.end <= part.end + edge) {
      // A kept part under the floor has no room for a lead.
      if (part.end - part.start < plays_from - FLOOR) return null;
      const lead = { start: Math.max(moment.start, part.start), end: Math.min(moment.end, part.end) };
      const seconds = lead.end - lead.start;
      if (seconds < plays_from - FLOOR || seconds > plays_to) return null;
      // It must begin at least as far into the clip as it is long: else the viewer is about to see it anyway.
      if (before + lead.start - part.start < seconds) return null;
      // The hook counts in the video's length.
      return total + seconds > longest_total + FLOOR ? null : lead;
    }
    before += part.end - part.start;
  }
  return null;
}

/** The effects that last the whole clip and so the whole video: the look and the progress bar. A pop of words or a sticker that happens to be at the clip's start is not one. */
const WHOLE_VIDEO = ['look', 'progress_bar'];
/** The effect, begun with the clip or not: a look or a bar that starts with the clip starts with the video. */
const startsWithClip = (effect: Effect, first: number) => WHOLE_VIDEO.includes(effect.kind) && Math.abs(effect.start - first) <= START;

/**
 * The clip as it is played. A clip with no lead is returned as it is (the same object), so that nothing changes for it. With a lead of `T` seconds, the
 * clip returned has the lead as a kept part placed `GAP` seconds of made-up source before the first (the seconds are only inside this function), the words
 * and parts and zooms of the best moment moved with it, the look and the bar that start with the clip started with the lead, the emphasis over the moment copied
 * onto it, and `lead` set to `T`.
 */
export function played(clip: ClipFile): ClipFile {
  if (clip.lead !== undefined) return clip;
  const lead = leadOf(clip);
  if (!lead) return clip;
  // The first moment of the source the clip uses (not where it starts playing: parts may have been moved), so that the made-up seconds lie before all of it.
  const first = Math.min(...clip.kept.map((part) => part.start));
  const shift = first - GAP - lead.end;
  const moved = { start: lead.start + shift, end: lead.end + shift };
  const seconds = lead.end - lead.start;
  // Where the moment is on the clip's own clock (the matte is told in the clip's seconds).
  const at = timeline(clip.kept).outTime(lead.start);

  const words = clip.words.filter((word) => word.start >= lead.start - EARLY && word.start < lead.end).map((word) => ({ ...word, start: word.start + shift, end: word.end + shift }));

  // The parts on screen during the moment; the lead's own first begins with it, and the clip's first (in the source) begins at the clip's first moment there so that it comes after.
  const shown = clip.parts.flatMap((part, index): Part[] => {
    const next = clip.parts[index + 1]?.start ?? Infinity;
    if (part.start >= lead.end || next <= lead.start) return [];
    return [{ ...part, start: Math.max(part.start, lead.start) + shift, ...(part.backdrop ? { backdrop: { ...part.backdrop, from: part.backdrop.from + shift } } : {}) }];
  });
  const parts = [...shown, ...clip.parts.map((part, index) => (index === 0 && part.start < first ? { ...part, start: first } : part))];

  // The close-up in force at the start of the moment, the ones that begin inside it, and then the one in force at the clip's first moment.
  const zoomAt = (source: number) => (clip.zooms ?? []).reduce((zoom, entry) => (entry.at <= source + 1e-6 ? entry.zoom : zoom), 1);
  const zooms = clip.zooms?.length
    ? [
        { at: moved.start, zoom: zoomAt(lead.start) },
        ...clip.zooms.filter((entry) => entry.at > lead.start && entry.at < lead.end).map((entry) => ({ ...entry, at: entry.at + shift })),
        { at: first, zoom: zoomAt(first) },
        ...clip.zooms,
      ]
    : clip.zooms;

  const effects = clip.effects?.flatMap((effect): Effect[] => {
    if (startsWithClip(effect, first)) return [{ ...effect, start: moved.start }];
    const over = effect.kind === 'emphasis' && effect.start < lead.end && effect.end > lead.start;
    return over ? [{ ...effect, start: effect.start + shift, end: effect.end + shift }, effect] : [effect];
  });

  // The matte's poor stretches are seconds of the clip: the clip's are now later, and the lead's are those of the moment it is a copy of.
  const matte = clip.matte && {
    poor: [
      ...clip.matte.poor.filter(([from, to]) => from < at + seconds && at < to).map(([from, to]): [number, number] => [Math.max(from, at) - at, Math.min(to, at + seconds) - at]),
      ...clip.matte.poor.map(([from, to]): [number, number] => [from + seconds, to + seconds]),
    ],
  };

  return {
    ...clip,
    kept: [moved, ...clip.kept],
    words: [...words, ...clip.words],
    parts,
    ...(zooms ? { zooms } : {}),
    ...(effects ? { effects } : {}),
    ...(matte ? { matte } : {}),
    lead: seconds,
  };
}
