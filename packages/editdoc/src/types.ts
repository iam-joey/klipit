// The edit document (docs/design/edit-recipe.md). Lists are maps keyed by stable ids, so that a JSON Merge Patch names exactly one thing and never a
// position; `null` is never a value, so a `null` in a patch always means "take this away". `validate.ts` holds the limits of every field.

import type { MotionStyle } from '../../captions/src/pairs.ts';

/** A moment: of the finished video (`t`), before its end (`end`), or of a source video (`src`), which moves with the picture when the edit changes. */
export type Anchor = { t: number } | { end: number } | { src: number; asset?: string; seg?: string };

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Asset {
  kind: 'video' | 'image' | 'audio';
  width?: number;
  height?: number;
  duration?: number;
  fps?: number;
}

export interface Segment {
  asset: string;
  /** Seconds of the asset. */
  in: number;
  out: number;
  volume?: number;
  /** How the picture comes into this segment. It never changes the length of the video. */
  transition?: { kind: 'dissolve' | 'slide' | 'dip' | 'leak' };
}

/** How the source is framed from `at` (seconds of the asset) until the next one. */
export interface Framing {
  asset: string;
  at: number;
  layout: string;
  crop?: Record<string, Rect>;
  speaker?: string;
  /** Where faces are on the frame: what is drawn beside a speaker keeps off them, in the preview as in the export. */
  faces?: Rect[];
}

/** A layout of the frame, as the engine planned it (`ClipFile.layout_settings`). */
export interface LayoutSettings {
  placement?: Record<string, Rect>;
  safe_zones?: Record<string, Rect>;
  corners?: Record<string, number>;
  measures?: Record<string, number>;
  enlargement?: number;
}

export interface Word {
  asset?: string;
  s: number;
  e: number;
  /** As the speech model heard it. */
  text: string;
  /** What the caption says instead. */
  show?: string;
  hidden?: boolean;
}

export interface Captions {
  off?: boolean;
  style: string;
  anim?: string;
  place?: string;
  swears?: 'show' | 'star' | 'star_mute' | 'star_bleep';
  keywords: string[];
  words: Record<string, Word>;
}

export interface Title {
  lines: string[];
  /** Words that stand out, counted from 0 over all the lines. */
  highlight: number[];
  short?: string;
}

export interface Overlay {
  asset: string;
  /** Where in the asset it starts. */
  in?: number;
  from: Anchor;
  to: Anchor;
  fit?: 'cover' | 'contain';
  /** On the canvas; the whole frame when left out. */
  rect?: Rect;
  opacity?: number;
  volume?: number;
}

export interface Zoom {
  from: Anchor;
  to: Anchor;
  /** `at`: seconds after `from`. `ease` is how this key is reached from the one before. One key is a close-up held from `from` to `to`. */
  keys: { at: number; scale: number; ease?: 'linear' | 'in' | 'out' | 'smooth' | 'hold' }[];
  /** The point that stays put, as shares of the frame. */
  focus?: { x: number; y: number };
}

/** A few seconds of drawing over the picture at a moment of the talk; how each kind looks is `packages/captions/src/motion.ts`. */
export interface MotionMoment {
  kind: 'side_text' | 'count' | 'gauge' | 'quote' | 'pop';
  from: Anchor;
  to: Anchor;
  /** The keyword of `side_text`, the words under a `count`, the title of a `gauge`, the words of a `quote`. */
  text?: string;
  /** The small line under the keyword of `side_text`. */
  sub?: string;
  /** What a `count` counts to, or where a `gauge`'s needle stops (0 to 100). */
  value?: number;
  /** Written before and after the number of a `count`. */
  prefix?: '$' | '€' | '£';
  suffix?: '%' | 'x' | '+' | 'K' | 'M' | 'B';
  /** The sticker of a `pop` (`packages/captions/stickers`). */
  emoji?: string;
}

export interface TextItem {
  kind: 'text' | 'image';
  from: Anchor;
  to: Anchor;
  /** The middle, as shares of the frame. */
  x: number;
  y: number;
  text?: string;
  style?: string;
  asset?: string;
  width?: number;
}

export interface Effect {
  kind: 'shake' | 'flash' | 'whip' | 'emphasis' | 'sticker' | 'progress_bar' | 'look';
  from: Anchor;
  to: Anchor;
  strength?: number;
  params?: Record<string, string | number | boolean | number[]>;
}

export interface Music {
  asset: string;
  offset?: number;
  level?: number;
  duck?: number;
  swell?: number;
  fadeInMs?: number;
  fadeOutMs?: number;
}

export interface SoundEffect {
  /** A sound of the sound library. */
  name: string;
  at: Anchor;
  volume?: number;
}

/** What happens at the end of the video, as the engine's style settings have it (no pictures of the person's own yet: a document holds no paths). */
export interface Ending {
  fade_out?: number;
  audio_fade?: number;
  card?: { seconds: number; text?: string; colour?: string };
  follow?: { text?: string; seconds?: number };
  logo?: { text: string; place?: 'top_left' | 'top_right' | 'bottom_left' | 'bottom_right' | 'bottom_centre' };
}

/** The best moment of the clip (seconds of the main source), and whether the video opens with it before playing from its start. */
export interface Opening {
  start: number;
  end: number;
  first?: boolean;
}

/** "Clean voice": how much background noise is taken out, and whether loud and quiet parts are evened out. Absent is off. */
export interface VoiceSettings {
  clean?: 'off' | 'light' | 'strong';
  level?: boolean;
}

/** How hard the talk is cut: a cut of the chosen strength or a gentler one is taken. */
export type CutStrength = 'light' | 'normal' | 'strong';

/**
 * A stretch of a source video that cutting the talk takes out (or would, at a stronger setting), or that the person took out by its words. A record of what
 * was cut and why: the video is what `video.segments` says, so a cut is in force when no segment shows its stretch, and whoever changes the record changes
 * the segments in the same patch. The words said in it stay in `captions.words` (not hidden), so that bringing it back brings its captions.
 */
export interface SpeechCut {
  /** The video it is of; the one the segments are cut from when left out. */
  asset?: string;
  /** Seconds of the asset. */
  in: number;
  out: number;
  /** `hand`: the person took it out. */
  reason: 'filler' | 'pause' | 'false_start' | 'retake' | 'hand';
  /** The gentlest strength that takes it. Left out: it is taken at every strength (what the person cut themselves). */
  level?: CutStrength;
  /** The person brought it back: it stays in, whatever the strength. */
  keep?: boolean;
  /** It was taken from the start of a part: it belongs with what follows it in the video it is of, not with what came before (which may be elsewhere by now). */
  atStart?: boolean;
}

export interface EditDoc {
  format: 'clipkit.edit';
  version: 1;
  id: string;
  rev: number;
  canvas: { width: number; height: number; fps: number };
  assets: Record<string, Asset>;
  video: { order: string[]; segments: Record<string, Segment> };
  framing: Record<string, Framing>;
  layouts: Record<string, LayoutSettings>;
  captions: Captions;
  title?: Title;
  opening?: Opening;
  overlays?: Record<string, Overlay>;
  texts?: Record<string, TextItem>;
  zooms?: Record<string, Zoom>;
  effects?: Record<string, Effect>;
  motion?: Record<string, MotionMoment>;
  /** The motion moments are kept but not drawn. */
  motionOff?: boolean;
  /** One design for all of them: its accent and first font are the captions' and title's too, where `brand` has none. */
  motionStyle?: MotionStyle;
  look?: { name: string; strength?: number };
  /** The person's font and colours (their brand kit) in place of the caption style's, on the captions and the title. */
  brand?: { font?: string; text?: string; accent?: string };
  audio?: { voice?: VoiceSettings & { gain?: number }; music?: Music; sfx?: Record<string, SoundEffect> };
  ending?: Ending;
  /** By id. Also the cuts that the chosen strength does not take, so that changing it needs no new listening. */
  cuts?: Record<string, SpeechCut>;
  /** 'normal' when left out. */
  cutStrength?: CutStrength;
  /** For a video joined from several files: the second of the source where each starts, the first at 0. Measured, so never changed. */
  takes?: number[];
  /** Made by "Edit my video": its captions are grouped as that video's are. Said by the server, and never changed. */
  tightened?: boolean;
}
