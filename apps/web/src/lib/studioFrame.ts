// How the preview puts a clip's picture on the 1080 x 1920 frame: which piece of the video goes where, how the opening reveals it, and what the
// effects do to it. The rectangles are the planner's (`StudioLook.plans`); the rest follows the export (crates/engine/src/export: `plan.rs`, `reveal.rs`,
// `effects.rs`, with the numbers from `export/settings.json`), written out here for the browser. Pure: nothing here touches the page.

import { heightOf, type Shape } from "@captions/clipfile.ts";
import { clamp, easeOutCubic, smoothstep } from "@captions/ease.ts";
import { EDGE, JUMP } from "@captions/leak.ts";
import exportSettings from "../../../../crates/engine/src/export/settings.json";
import type { StudioPlan, StudioRect } from "../bridge/types";
import { LUT_LOOKS } from "./lutLooks";
import type { Opening, PreviewClip } from "./studio";

export const FRAME = { width: 1080, height: 1920 } as const;
/** The layout that puts the picture on a blurred copy of itself (the engine's `slot::FALLBACK`). */
export const BLUR_LAYOUT = "full_frame_on_blur";
const SPEAKER_FOCUS = "speaker_focus";
/** The piece a zoom grows toward on the gaming frames that show the streamer: the camera's own, or the round window (`export::effects::focus`). */
const STREAMER_PIECE: Record<string, string> = { facecam_above_gameplay: "face", gameplay_above_facecam: "face", game_with_inset: "face", game_with_window: "window", game_box_with_camera: "inset" };

const fx = exportSettings.effects;
const blur = exportSettings.blur;

export interface Piece {
  /** The layout's name for the piece: "picture", "face", "game"... */
  key: string;
  /** Where it is in the video (pixels). */
  from: StudioRect;
  /** Where it goes on the frame. */
  to: StudioRect;
  /** How round its corners are on the frame (half its width: a circle), and the white ring round it; 0 for none (`layout_settings.corners` and `rings`). */
  radius: number;
  ring: number;
}

export interface FramePlan {
  layout: string;
  pieces: Piece[];
  /** The rectangle that holds every piece, which is what an opening reveals. */
  area: StudioRect | null;
  /** The blurred copy of the picture behind the piece, and how many pixels of the frame it covers from the top. */
  blurredTo: number | null;
  /** Where the face is on the frame (a point), for a zoom to grow from. */
  focus: { x: number; y: number } | null;
}

const rect = (x: number, y: number, width: number, height: number): StudioRect => ({ x, y, width, height });

/** The pieces that lie under the others where two overlap: the game (or the one picture) is drawn first, and the streamer's camera or window over it. */
const UNDER = new Set(["game", "picture"]);

/** The part of the clip that holds at a moment of the whole video. */
export function partAt(parts: StudioPlan["parts"], source: number): number {
  let found = 0;
  parts.forEach((part, index) => {
    if (part.start <= source) found = index;
  });
  return found;
}

/** The zoom a jump cut has at a moment (`export::plan::zoom_at`). */
export function zoomAt(zooms: StudioPlan["zooms"], source: number): number {
  let zoom = 1;
  for (const entry of zooms) if (entry.at <= source + 1e-6) zoom = entry.zoom;
  return zoom;
}

/** How long a punch-in of the clean look takes to come in or go out, in seconds (`export::plan::EASE`, in whole frames there). */
const EASE = 0.27;

/** The zoom at a moment: `zoomAt`, eased where a punch of the clean look changes inside a kept part (`export::plan::stretches`). */
export function punchAt(clip: PreviewClip, source: number): number {
  const zoom = zoomAt(clip.zooms, source);
  const look = (clip as { motion_style?: { look?: string } }).motion_style?.look;
  if ((clip.recipe as { name?: string } | undefined)?.name !== "edit" || look !== "clean") return zoom;
  const step = [...clip.zooms].reverse().find((one) => one.at <= source + 1e-6);
  if (!step || source - step.at >= EASE || !clip.kept.some((span) => span.start < step.at && step.at < span.end)) return zoom;
  const from = zoomAt(clip.zooms, step.at - 1e-3);
  const along = Math.max(0, (source - step.at) / EASE);
  return from + (zoom - from) * along * along * (3 - 2 * along);
}

/** How much of a face's height its hair reaches over it (`speaker_focus::HAIR`). */
const HAIR = 0.2;

/** `crop` zoomed in by `zoom` with `focus` keeping its place inside it, but for the top of a head that would be pushed out (`speaker_focus::zoomed`). */
export function zoomed(crop: StudioRect, focus: StudioRect, zoom: number, size: { width: number; height: number }): StudioRect {
  const cx = focus.x + focus.width / 2;
  const cy = focus.y + focus.height / 2;
  const insideX = (cx - crop.x) / crop.width;
  const insideY = (cy - crop.y) / crop.height;
  const w = crop.width / zoom;
  const h = crop.height / zoom;
  const hair = Math.max(focus.y - HAIR * focus.height, crop.y);
  const y = Math.min(cy - insideY * h, Math.max(hair, focus.y + focus.height - h));
  return rect(clamp(cx - insideX * w, 0, size.width - w), clamp(y, 0, size.height - h), w, h);
}

/** Which piece of the video goes where at a moment of the whole video, as the layout of the part that holds says. */
export function framePlan(clip: PreviewClip, source: number): FramePlan {
  const part = clip.parts[partAt(clip.parts, source)];
  const layout = part?.layout ?? "auto";
  const placement = clip.layout_settings[layout]?.placement ?? {};
  const crops = part?.crop ?? {};
  const settings = clip.layout_settings[layout] as { corners?: Record<string, number>; rings?: Record<string, number> } | undefined;
  const zoom = layout === SPEAKER_FOCUS ? punchAt(clip, source) : 1;
  const pieces: Piece[] = [];
  for (const [key, to] of Object.entries(placement)) {
    let from = crops[key];
    if (!from) continue;
    if (zoom > 1 && key === "picture" && crops.focus) from = zoomed(from, crops.focus, zoom, clip.video);
    pieces.push({ key, from, to, radius: settings?.corners?.[key] ?? 0, ring: settings?.rings?.[key] ?? 0 });
  }
  // (The engine hands the pieces over by name; they are drawn in this order.)
  pieces.sort((a, b) => Number(UNDER.has(b.key)) - Number(UNDER.has(a.key)));
  const area = pieces.length === 0 ? null : union(pieces.map((piece) => piece.to));
  const picture = pieces.find((piece) => piece.key === "picture");
  // The gaming frames with the streamer in them zoom toward the streamer's piece, as the export does (`effects::focus`): its middle.
  const streamer = pieces.find((piece) => piece.key === STREAMER_PIECE[layout]);
  const focus = streamer ? { x: streamer.to.x + streamer.to.width / 2, y: streamer.to.y + streamer.to.height / 2 } : picture && crops.focus ? { x: picture.to.x + ((crops.focus.x + crops.focus.width / 2 - picture.from.x) / picture.from.width) * picture.to.width, y: picture.to.y + ((crops.focus.y + crops.focus.height / 2 - picture.from.y) / picture.from.height) * picture.to.height } : null;
  return { layout, pieces, area, blurredTo: blurredTo(clip, layout, picture?.to), focus };
}

/**
 * Whether a blurred copy of the video fills the whole frame behind everything (`export::plan::blur_fills`): when the clip's style says how it is framed, or that
 * its background is blurred, and always for a gaming clip (`gaming::is_gaming_clip`: a style or captions look whose name starts with "gaming"). A podcast clip
 * with no such style keeps plain black under the picture.
 */
export function blurFills(clip: Pick<PreviewClip, "recipe"> & { captions?: { style?: string } }): boolean {
  const recipe = clip.recipe as { name?: string; bg?: { kind?: string }; frame?: string; several?: Record<string, string | undefined> } | undefined;
  return !!recipe?.name?.startsWith("gaming") || !!clip.captions?.style?.startsWith("gaming") || recipe?.bg?.kind === "blur" || !!recipe?.frame || Object.values(recipe?.several ?? {}).some(Boolean);
}

/** How far down the frame the blurred copy reaches: all of it, or to the bottom of the picture; null when there is none (`export::plan`: the blur layout, and a blurred background). */
function blurredTo(clip: PreviewClip, layout: string, picture: StudioRect | undefined): number | null {
  const wanted = (clip.recipe as { bg?: { kind?: string } } | undefined)?.bg?.kind === "blur";
  const own = !(clip.recipe as { bg?: unknown } | undefined)?.bg && layout === BLUR_LAYOUT;
  if (!wanted && !own) return null;
  if (blurFills(clip)) return heightOf((clip.recipe as { size?: Shape } | undefined)?.size ?? "9:16");
  return picture ? picture.y + picture.height : null;
}

function union(rects: StudioRect[]): StudioRect {
  const x = Math.min(...rects.map((r) => r.x));
  const y = Math.min(...rects.map((r) => r.y));
  const right = Math.max(...rects.map((r) => r.x + r.width));
  const bottom = Math.max(...rects.map((r) => r.y + r.height));
  return rect(x, y, right - x, bottom - y);
}

/** The blurred background is the middle of the picture, as wide as the frame is to its height, made small, blurred and made large again (`reveal`'s `[bg]`). */
export function blurSource(video: { width: number; height: number }, frameHeight: number = FRAME.height): { crop: StudioRect; smallWidth: number; smallHeight: number; radius: number } {
  // The middle of the picture in the frame's own shape: 9/32 of the height twice for 9:16, and the same share for 1:1 and 4:5 (`export::plan`).
  const width = Math.min(video.width, Math.floor((video.height * FRAME.width) / (frameHeight * 2)) * 2);
  return { crop: rect((video.width - width) / 2, 0, width, video.height), smallWidth: Math.round(FRAME.width / blur.shrink), smallHeight: Math.round(frameHeight / blur.shrink), radius: blur.radius };
}

// ------------------------------------------------------------------------------------------------------------------- the opening

const ease = (open: Opening, done: number) => (open.ease === "out" ? easeOutCubic(done) : done);

/** How much of its height and width the picture shows `seconds` into the clip: 0 in the lead, then from the start size to the whole (`reveal::share_at`). */
export function openingShare(open: Opening, seconds: number): { height: number; width: number } {
  const lead = open.lead ?? 0.033;
  if (seconds < lead) return { height: 0, width: 0 };
  const done = ease(open, clamp((seconds - lead) / open.seconds, 0, 1));
  const [startHeight, startWidth] = [open.start_height ?? 1, open.start_width ?? 1];
  return { height: startHeight + (1 - startHeight) * done, width: startWidth + (1 - startWidth) * done };
}

/**
 * What covers the frame while a vertical open is under way: up to four boxes round the band that is shown, each as wide or as tall as the whole
 * frame. They are the background where the clip has one (a colour, a gradient, a picture of the person's own) and black where it has not, as the export
 * has it (`reveal::vertical_open`). Empty once it is open.
 */
export function openingBoxes(open: Opening, area: StudioRect, seconds: number, frameHeight: number = FRAME.height): StudioRect[] {
  if (open.kind !== "vertical_open" || seconds >= (open.lead ?? 0.033) + open.seconds) return [];
  const share = openingShare(open, seconds);
  const halfHeight = (area.height * share.height) / 2;
  const halfWidth = (area.width * share.width) / 2;
  const cx = area.x + area.width / 2;
  const cy = area.y + area.height / 2;
  const boxes = [rect(0, 0, FRAME.width, Math.max(0, cy - halfHeight)), rect(0, cy + halfHeight, FRAME.width, Math.max(0, frameHeight - (cy + halfHeight)))];
  if (open.start_width !== undefined && open.start_width < 1) {
    boxes.push(rect(0, 0, Math.max(0, cx - halfWidth), frameHeight), rect(cx + halfWidth, 0, Math.max(0, FRAME.width - (cx + halfWidth)), frameHeight));
  }
  return boxes.filter((box) => box.width > 0 && box.height > 0);
}

/** How far a fade up from black has got (0 black, 1 clear); 1 for the other openings. */
export function fadeUp(open: Opening | undefined, seconds: number): number {
  return open?.kind === "fade_up" ? clamp(seconds / open.seconds, 0, 1) : 1;
}

// ------------------------------------------------------------------------------------------------------------------- the effects

export interface Motion {
  /** The picture grows by this much about the point (the frame's pixels), turns and moves. */
  scale: number;
  about: { x: number; y: number };
  dx: number;
  dy: number;
  turn: number;
  /** How far every pixel is pulled to white (0 to 1). */
  flash: number;
}

/** Whether a motion moves the picture at all (the picture is left alone when it does not). */
export const moves = (motion: Motion): boolean => motion.scale !== 1 || motion.dx !== 0 || motion.dy !== 0 || motion.turn !== 0;

export const STILL: Motion = { scale: 1, about: { x: FRAME.width / 2, y: FRAME.height / 2 }, dx: 0, dy: 0, turn: 0, flash: 0 };

/** What the clip's zoom, push-in, shake and flash effects do to the picture at a moment of the whole video (`export::effects`). Other effects are not drawn. */
export function motionAt(clip: PreviewClip, source: number, focus: FramePlan["focus"]): Motion {
  const motion: Motion = { ...STILL, about: focus ?? STILL.about };
  for (const effect of clip.effects ?? []) {
    if (source < effect.start || source >= effect.end) continue;
    const strength = effect.strength ?? 0.5;
    const length = effect.end - effect.start;
    const after = source - effect.start;
    if (effect.kind === "zoom") {
      const ein = Math.min(fx.zoom.ease_in, length * 0.4);
      const eout = Math.min(fx.zoom.ease_out, length * 0.5);
      const env = easeOutCubic(clamp(after / ein, 0, 1)) * (1 - smoothstep((after - (length - eout)) / eout));
      motion.scale *= 1 + fx.zoom.peak * strength * env;
    } else if (effect.kind === "push_in") {
      motion.scale *= 1 + fx.push_in.peak * strength * smoothstep(after / length);
    } else if (effect.kind === "shake") {
      const env = clamp(1 - after / length, 0, 1) ** fx.shake.decay;
      const wobble = (a: number, b: number, phase: number) => 0.6 * Math.sin(2 * Math.PI * a * source + phase) + 0.4 * Math.sin(2 * Math.PI * b * source + phase * 2.7);
      const amplitude = fx.shake.pixels * strength;
      motion.dx += amplitude * env * wobble(6.1, 10.3, 1.3);
      motion.dy += amplitude * 1.15 * env * wobble(7.7, 11.3, 0.4);
      motion.turn += ((fx.shake.degrees * strength * Math.PI) / 180) * env * Math.sin(2 * Math.PI * 5.3 * source + 0.9);
      motion.scale *= 1 + (2 * amplitude * 1.3 * env) / FRAME.width;
    } else if (effect.kind === "flash") {
      const peak = Math.min(0.95, fx.flash.base + fx.flash.range * strength);
      motion.flash = Math.max(motion.flash, peak * clamp(1 - after / length, 0, 1) ** 2);
    }
  }
  return motion;
}

/** The CSS transform that does a motion to a canvas that is the whole frame, with `k` the canvas's pixels per frame pixel. */
export function motionTransform(motion: Motion): string {
  const { about } = motion;
  return `translate(${about.x}px, ${about.y}px) translate(${motion.dx}px, ${motion.dy}px) rotate(${motion.turn}rad) scale(${motion.scale}) translate(${-about.x}px, ${-about.y}px)`;
}

// ------------------------------------------------------------------------------------------------------------------- colour looks

/** A colour look as a table for each of red, green and blue (an SVG filter's transfer table) and how much colour is kept, from the export's own looks. */
export interface LookTable {
  /** The tone curve on 17 steps: the look's lightness curve on each of the three colours. */
  curve: number[];
  saturate: number;
  /** Colour cast as an offset of red/green/blue (0 to 1). */
  cast: [number, number, number];
  contrast: number;
  /**
   * A tint by tone, for a look the export makes with `colorbalance`: for each of red, green and blue, how much it is moved at each of 33 steps of the pixel's
   * lightness (0 to 1). It is put on first; the colour change and the contrast follow, as the export has them.
   */
  balance?: [number[], number[], number[]];
  /** The corners are darkened, as the export's `vignette=angle=…` (radians) does: see `vignetteOf`. */
  vignette?: number;
  /** The export draws it at the effect's strength (the lookup tables, `lutLooks.ts`). */
  blends?: boolean;
}

type Triple = [number, number, number];
const BALANCE_STEPS = 33;

/**
 * What `colorbalance` does to the red, green and blue of a pixel at each step of its lightness: the shadows, midtones and highlights tints (ffmpeg's `get_component`)
 * weighted by where the lightness is. The lightness it uses is the pixel's largest colour plus its smallest, so a grey of value `v` has `2v`.
 */
function balanceOf(shadows: Triple, mids: Triple, highs: Triple): [number[], number[], number[]] {
  const [a, b, scale] = [4, 0.333, 0.7];
  const tint = (colour: number) =>
    Array.from({ length: BALANCE_STEPS }, (_, step) => {
      const l = step / (BALANCE_STEPS - 1);
      const weights = [clamp((b - l) * a + 0.5, 0, 1), clamp((l - b) * a + 0.5, 0, 1) * clamp((1 - l - b) * a + 0.5, 0, 1), clamp((l + b - 1) * a + 0.5, 0, 1)];
      return (shadows[colour] * weights[0]! + mids[colour] * weights[1]! + highs[colour] * weights[2]!) * scale;
    });
  return [tint(0), tint(1), tint(2)];
}

const wave = (x: number, amount: number) => clamp(x - (amount * Math.sin(2 * Math.PI * x)) / (2 * Math.PI), 0, 1);
const curveOf = (f: (x: number) => number) => Array.from({ length: 17 }, (_, i) => clamp(f(i / 16), 0, 1));

/**
 * The look filters as the export writes them (`export/settings.json`, "looks"): a lightness curve (an S-curve of a given strength, or the dark
 * look's power curve), a chroma change and a small cast. Drawn as an SVG filter on the picture, so it is close to the export, not the same arithmetic:
 * the export bends lightness only (YUV), the filter bends each colour.
 */
export const LOOKS: Record<string, LookTable> = {
  ...LUT_LOOKS,
  warm: { curve: curveOf((x) => wave(x, 0.12)), saturate: 1.08, cast: [0.02, 0, -0.025], contrast: 1.02 },
  cool: { curve: curveOf((x) => wave(x, 0.12)), saturate: 1.02, cast: [-0.02, 0, 0.03], contrast: 1.02 },
  punchy: { curve: curveOf((x) => wave(x, 0.3)), saturate: 1.14, cast: [0, 0, 0], contrast: 1.03 },
  bw: { curve: curveOf((x) => wave(x, 0.25)), saturate: 0, cast: [0, 0, 0], contrast: 1 },
  dark: { curve: curveOf((x) => Math.pow(clamp(x * 1.03 - 0.04, 0, 1), 1.2)), saturate: 0.8, cast: [0, 0, 0], contrast: 1 },
  // …,eq=saturation=0.9,vignette=angle=0.4 (a test keeps these the same as the export's)
  film: { curve: curveOf((x) => 0.05 + 0.9 * wave(x, 0.15)), saturate: 0.9, cast: [0.01, 0, -0.005], contrast: 1, vignette: 0.4 },
  // lutyuv=u='clip(val-18,16,240)':v='clip(val+36,16,240)',eq=saturation=1.15:contrast=1.06 (the chroma shift as a cast in red, green, blue: 36 and -18 steps of 255)
  red: { curve: curveOf((x) => x), saturate: 1.15, cast: [0.2, -0.076, -0.125], contrast: 1.06 },
  // colorbalance=rs=-0.14:bs=0.14:rm=-0.04:bm=0.04:rh=0.16:gh=0.03:bh=-0.14,eq=saturation=1.18:contrast=1.05 (a test keeps these the same as the export's)
  teal: { curve: curveOf((x) => x), saturate: 1.18, cast: [0, 0, 0], contrast: 1.05, balance: balanceOf([-0.14, 0, 0.14], [-0.04, 0, 0.04], [0.16, 0.03, -0.14]) },
};

/**
 * The darkening of a look's corners as a CSS gradient, from the middle of the frame out to its corner: ffmpeg's `vignette` filter multiplies the picture by the
 * fourth power of the cosine of the angle times the distance from the middle (a share of the way to the corner), so the black laid over it is what that leaves out.
 */
export function vignetteOf(angle: number): string {
  const stops = Array.from({ length: 9 }, (_, step) => {
    const d = step / 8;
    return `rgba(0,0,0,${(1 - Math.cos(angle * d) ** 4).toFixed(4)}) ${(d * 100).toFixed(1)}%`;
  });
  return `radial-gradient(circle at 50% 50%, ${stops.join(", ")})`;
}

/** A look that blends, at `strength` (0 to 1): that share of its tint and of its change of colour. */
export const atStrength = (look: LookTable, strength: number): LookTable => ({
  ...look,
  saturate: 1 + (look.saturate - 1) * strength,
  // (The tint is put on before the colour is changed, so it is kept right for the colour kept now.)
  balance: look.balance?.map((steps) => steps.map((v) => v * strength)) as LookTable["balance"],
});

type Effect = NonNullable<PreviewClip["effects"]>[number];

/** The clip's looks that can be drawn. */
const looksOf = (clip: PreviewClip): Effect[] => (clip.effects ?? []).filter((one) => one.kind === "look" && typeof one.params?.name === "string" && !!LOOKS[one.params.name]);

/** The look on the picture at `source` (seconds of the source video); the first one there is when no moment is said. */
function lookAt(clip: PreviewClip, source?: number): Effect | undefined {
  const all = looksOf(clip);
  return source === undefined ? all[0] : all.find((one) => source >= (one.start ?? -Infinity) - 0.001 && source < (one.end ?? Infinity) + 0.001);
}

/** The name of the filter for one look effect, and the table for it when it is drawn at part strength (the others are always there). */
function filterFor(effect: Effect): { id: string; table?: LookTable } {
  const name = effect.params!.name as string;
  const strength = effect.strength ?? 1;
  if (!LOOKS[name]!.blends || strength >= 1) return { id: name };
  return { id: `${name}-${Math.round(strength * 100)}`, table: atStrength(LOOKS[name]!, Math.max(0, strength)) };
}

/** The filter that draws the clip's look at `source` (see `lookAt`), if a look is on there. */
export function lookFilterOf(clip: PreviewClip, source?: number): { id: string; table?: LookTable } | null {
  const effect = lookAt(clip, source);
  return effect ? filterFor(effect) : null;
}

/** The filters the clip needs besides the ones of the whole looks: one for each look at part strength. */
export function partLookFilters(clip: PreviewClip): [string, LookTable][] {
  return [...new Map(looksOf(clip).flatMap((effect): [string, LookTable][] => {
    const { id, table } = filterFor(effect);
    return table ? [[id, table]] : [];
  }))];
}

/** The look an effect list puts on the clip at `source` (see `lookAt`), if one is on. */
export const lookOf = (clip: PreviewClip, source?: number): string | null => (lookAt(clip, source)?.params?.name as string | undefined) ?? null;

/** The moves at a cut that are drawn on the picture (`export/cuts.rs`, which this is the window's copy of): how long each takes, in seconds. */
export const CUT_SECONDS = { dissolve: 0.133, slide: 0.1, dip: 1 / 30 } as const;
export type CutMove = keyof typeof CUT_SECONDS;
/** The move the clip's style draws on the picture at its cuts, if it has one (the light leak is drawn with the captions, and is not one of these). */
export const cutMoveOf = (clip: Pick<PreviewClip, "recipe">): CutMove | null => (clip.recipe?.cuts && clip.recipe.cuts in CUT_SECONDS ? (clip.recipe.cuts as CutMove) : null);

/**
 * Where the clip's cuts are, as seconds of the clip, in order (`cuts::frames_of`, which the guard file holds this to): where a stretch of the video was cut
 * out, where the layout changes and where the crop moves to someone else. A zoom toward the face is no cut. One too near either end of the clip, or the cut
 * before it, is left out (`EDGE`, and how far a crop must move, `JUMP`, are the light leak's).
 */
export function cutTimes(clip: Pick<PreviewClip, "kept" | "parts">): number[] {
  const found: number[] = [];
  let before = 0;
  clip.kept.forEach((span, index) => {
    if (index > 0) found.push(before);
    for (const at of clip.parts.map((part) => part.start).filter((start) => start > span.start + 1e-6 && start < span.end - 1e-6)) {
      const [from, to] = [clip.parts[partAt(clip.parts, at - 0.02)], clip.parts[partAt(clip.parts, at + 1e-6)]];
      const [a, b] = [from?.crop?.picture, to?.crop?.picture];
      if (from !== to && (from?.layout !== to?.layout || (!!a && !!b && Math.abs(a.x - b.x) >= JUMP * b.width))) found.push(before + at - span.start);
    }
    before += span.end - span.start;
  });
  const kept: number[] = [];
  for (const at of [...new Set(found)].sort((x, y) => x - y)) {
    if (at >= EDGE && at <= before - EDGE && (kept.length === 0 || at - kept[kept.length - 1]! >= EDGE)) kept.push(at);
  }
  return kept;
}

/**
 * The rectangle of the frame a slide stays inside (`plan::slide_area`): the picture's, when every part of the clip shows one picture in the same place; else
 * the whole frame.
 */
export function slideArea(clip: Pick<PreviewClip, "parts" | "layout_settings">, frameHeight: number = FRAME.height): StudioRect {
  const places = clip.parts.map((part) => clip.layout_settings[part.layout]?.placement?.picture);
  const first = places[0];
  const same = !!first && places.every((place) => !!place && place.x === first.x && place.y === first.y && place.width === first.width && place.height === first.height);
  return same && first.x + first.width <= FRAME.width && first.y + first.height <= frameHeight ? first : rect(0, 0, FRAME.width, frameHeight);
}

/**
 * What a move draws at the moment `t` of the clip, or null when no cut is being drawn: `old`, how much of the picture before the cut shows through the new
 * one (the dissolve: three quarters, a half, a quarter); `left`, how far the new picture still has to slide up, as a share of the height (the slide: fast
 * and slowing); `black`, the frame is black (the dip). `fps` is the video's frame rate: a move is drawn in whole frames, as the export draws it.
 */
export function cutMoveAt(kind: CutMove, cuts: number[], t: number, fps = 30): { cut: number; old: number; left: number; black: boolean } | null {
  for (const cut of cuts) {
    // The frame the moment is in, counted from the first frame after the cut.
    const frame = Math.floor((t - cut) * fps + 0.5);
    if (frame < 0) break;
    if (kind === "dip") {
      if (frame < Math.max(1, Math.round(CUT_SECONDS.dip * fps))) return { cut, old: 0, left: 0, black: true };
      continue;
    }
    const steps = Math.max(2, Math.round(CUT_SECONDS[kind] * fps));
    if (frame >= steps - 1) continue;
    const done = (frame + 1) / steps;
    return kind === "dissolve" ? { cut, old: 1 - done, left: 0, black: false } : { cut, old: 0, left: 1 - easeOutCubic(done), black: false };
  }
  return null;
}

/** How dark the fade to black at the end of the clip is at the moment `t` (0 none, 1 black): the picture fades out over the last `fade_out` seconds. */
export function fadeOutAt(clip: PreviewClip, t: number, seconds: number): number {
  const fade = clip.recipe?.ending?.fade_out;
  return fade && fade > 0 ? clamp((t - (seconds - fade)) / fade, 0, 1) : 0;
}

/** How much of the end card's handle shows `after` seconds into a card of `seconds`: it fades in, stays, and (for a card that says so) fades away again by the last frame. */
export function cardShows(card: { fade_in?: number; fade_out?: number } | undefined, after: number, seconds: number): number {
  const up = clamp(after / Math.max(0.05, card?.fade_in ?? 0.333), 0, 1);
  const out = card?.fade_out ?? 0;
  return out > 0 ? Math.min(up, clamp((seconds - 1 / 30 - after) / out, 0, 1)) : up;
}
