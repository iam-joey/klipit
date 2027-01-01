// The changes the editor makes to what lies over the video: b-roll taken off or swapped, and the brand logo put on. Each is a merge patch, so one step to
// undo. A patch that adds an asset is applied by the server, which holds the asset's file (`PATCH` from a browser cannot add assets).

import type { Patch } from './patch.ts';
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
