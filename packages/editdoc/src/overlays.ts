// The changes the editor makes to what lies over the video: b-roll taken off or swapped, and the brand logo put on. Each is a merge patch, so one step to
// undo. A patch that adds an asset is applied by the server, which holds the asset's file (`PATCH` from a browser cannot add assets).

import type { Patch } from './patch.ts';
import { layout, segmentAt } from './timeline.ts';
import type { Asset, EditDoc, Overlay, Rect } from './types.ts';

/** B-roll inserts are the overlays of assets the engine named `broll_…` (`crates/engine/src/broll`). */
export const isBroll = (overlay: Overlay): boolean => overlay.asset.startsWith('broll_');
/** The asset, and the overlay, of the person's brand logo. */
export const LOGO_ASSET = 'brand_logo';

/** Takes one overlay off, or (no id) every b-roll insert; `{}` when there is nothing to take off. The assets stay: nothing shows them, and undo finds them. */
export function removeOverlayPatch(doc: EditDoc, id?: string): Patch {
  const ids = Object.entries(doc.overlays ?? {}).filter(([key, overlay]) => (id === undefined ? isBroll(overlay) : key === id)).map(([key]) => key);
  return ids.length ? { overlays: Object.fromEntries(ids.map((key) => [key, null])) } : {};
}

/**
 * Shows another video in an insert, over the same words, from its start. Null when there is no such insert, or the video is too short for it (`seconds`:
 * how long the insert is on).
 */
export function swapBrollPatch(doc: EditDoc, id: string, assetId: string, asset: Asset, seconds: number): Patch | null {
  const overlay = doc.overlays?.[id];
  if (!overlay || !isBroll(overlay) || !assetId.startsWith('broll_') || asset.kind !== 'video' || (asset.duration ?? 0) < seconds) return null;
  return { assets: { [assetId]: asset }, overlays: { [id]: { asset: assetId, in: 0 } } };
}

/** How long a b-roll insert added by hand is on, and the shortest one worth adding, in seconds. */
export const INSERT_SECONDS = 2.5;
const LEAST_SECONDS = 0.5;

/**
 * Adds a b-roll insert that starts at `t` of the finished video (the start of a word) and stays with those words. It ends with the video's shot at the latest.
 * `corner`: a small picture in the top right over the speaker, not the whole frame. Null when there is no room, or the asset is not a b-roll video.
 */
export function insertBrollPatch(doc: EditDoc, assetId: string, asset: Asset, t: number, { corner = false, seconds = INSERT_SECONDS } = {}): Patch | null {
  if (!assetId.startsWith('broll_') || asset.kind !== 'video' || !asset.width || !asset.height) return null;
  const lay = layout(doc, { frames: false });
  const segment = t >= 0 && t < lay.duration ? segmentAt(lay, t) : undefined;
  if (!segment) return null;
  const ms = (n: number) => Math.round(n * 1000) / 1000;
  const src = ms(segment.in + Math.max(0, t - segment.start));
  // (Down to the millisecond: never past the shot's end or the video's.)
  const length = Math.floor(Math.min(seconds, segment.out - src, asset.duration ?? 0) * 1000) / 1000;
  if (length < LEAST_SECONDS) return null;
  let n = 1;
  while (doc.overlays?.[`ins${n}`]) n += 1;
  const anchor = (at: number) => ({ src: at, ...(segment.asset === lay.asset ? {} : { asset: segment.asset }), seg: segment.id });
  const canvas = doc.canvas;
  const even = (v: number) => Math.max(2, Math.round(v / 2) * 2);
  const height = Math.min(even((canvas.width * 0.42 * asset.height) / asset.width), even(canvas.height * 0.4));
  const width = even((height * asset.width) / asset.height);
  const rect: Rect = { x: canvas.width - MARGIN - width, y: MARGIN * 3, width, height };
  return {
    assets: { [assetId]: asset },
    overlays: { [`ins${n}`]: { asset: assetId, from: anchor(src), to: anchor(ms(src + length)), in: 0, fit: 'cover', volume: 0, ...(corner ? { rect } : {}) } },
  };
}

export type LogoPlace = 'top_left' | 'top_right' | 'bottom_left' | 'bottom_right' | 'bottom_centre';

/** Room between the logo and the edges of the frame, in the canvas's pixels. */
const MARGIN = 48;

/**
 * Puts the brand logo on the whole video, over everything. `size`: its width as a share of the frame's (0.05 to 0.5); its height follows the picture's
 * shape (`logo`: its pixels). Asked again, it moves the one there is.
 */
export function logoPatch(doc: EditDoc, logo: { width: number; height: number }, { place = 'top_right' as LogoPlace, size = 0.16, opacity = 1 } = {}): Patch {
  const canvas = doc.canvas;
  const even = (n: number) => Math.max(2, Math.round(n / 2) * 2);
  let width = even(canvas.width * Math.min(0.5, Math.max(0.05, size)));
  let height = even((width * logo.height) / logo.width);
  // A tall logo is held to a quarter of the frame.
  if (height > canvas.height / 4) [width, height] = [even((width * canvas.height) / 4 / height), even(canvas.height / 4)];
  const rect: Rect = {
    x: place.endsWith('left') ? MARGIN : place.endsWith('right') ? canvas.width - MARGIN - width : Math.round((canvas.width - width) / 2),
    y: place.startsWith('top') ? MARGIN : canvas.height - MARGIN - height,
    width,
    height,
  };
  return {
    assets: { [LOGO_ASSET]: { kind: 'image', width: logo.width, height: logo.height } },
    overlays: { [LOGO_ASSET]: { asset: LOGO_ASSET, from: { t: 0 }, to: { end: 0 }, fit: 'contain', rect, opacity: Math.min(1, Math.max(0, opacity)) } },
  };
}
