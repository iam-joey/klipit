// The edit document (docs/design/edit-recipe.md). Lists are maps keyed by stable ids, so that a JSON Merge Patch names exactly one thing and never a
// position; `null` is never a value, so a `null` in a patch always means "take this away". `validate.ts` holds the limits of every field.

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

/** "Clean voice": how much background noise is taken out, and whether loud and quiet parts are evened out. Absent is off. */
export interface VoiceSettings {
  clean?: 'off' | 'light' | 'strong';
  level?: boolean;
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
  overlays?: Record<string, Overlay>;
  texts?: Record<string, TextItem>;
  zooms?: Record<string, Zoom>;
  effects?: Record<string, Effect>;
  look?: { name: string; strength?: number };
  /** The person's font and colours (their brand kit) in place of the caption style's, on the captions and the title. */
  brand?: { font?: string; text?: string; accent?: string };
  audio?: { voice?: VoiceSettings & { gain?: number }; music?: Music; sfx?: Record<string, SoundEffect> };
  ending?: Ending;
}
