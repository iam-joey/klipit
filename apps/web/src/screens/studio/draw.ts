// How a moment of a clip is painted on the frame: the background, the blurred copy, each piece of the video in its place. One function for the live
// preview and for the small stills of the styles and options, so that the two cannot differ.

import type { Behind, PreviewClip } from "../../lib/studio";
import { FRAME, LOOKS, vignetteOf, type blurSource, type cutMoveAt, type FramePlan } from "../../lib/studioFrame";

/** Where the video's pixels come from: the playing video, or one frame of it kept on a canvas. `width`: how wide it is, in its own pixels. */
export interface PictureSource {
  image: CanvasImageSource;
  width: number;
  /**
   * Who is a person in the picture, when the engine could tell (`crates/engine/src/matte`): a picture of the same shape that is white where a person is and
   * see-through elsewhere, and how wide it is. Only a still frame has one: the looks that put words behind the speaker, or a line round them, are drawn with it.
   */
  matte?: { image: CanvasImageSource; width: number };
}

/** The darkened corners of each look that has them, as the gradient that is laid over the picture: made once, not on every frame. */
export const VIGNETTES: Record<string, string> = Object.fromEntries(Object.entries(LOOKS).flatMap(([name, look]) => (look.vignette ? [[name, vignetteOf(look.vignette)]] : [])));

/** The picture of a moment on the frame: black, the blurred copy when the layout has one, each piece in its place, then the black of an opening. */
export function drawPicture(ctx: CanvasRenderingContext2D, scale: number, high: number, behind: Behind | null, source: PictureSource | null, plan: FramePlan, clip: PreviewClip, blurred: ReturnType<typeof blurSource>, boxes: { x: number; y: number; width: number; height: number }[]) {
  ctx.setTransform(scale, 0, 0, scale, 0, 0);
  paintBehind(ctx, high, behind);
  // The clip file's pixels are the video's as the planner saw it; the file played may be a smaller copy of it.
  const by = source ? source.width / clip.video.width : 1;
  if (source && plan.blurredTo !== null) {
    const small = scratchCanvas(blurred.smallWidth, blurred.smallHeight);
    small.getContext("2d")!.drawImage(source.image, blurred.crop.x * by, blurred.crop.y * by, blurred.crop.width * by, blurred.crop.height * by, 0, 0, blurred.smallWidth, blurred.smallHeight);
    // The export blurs the small copy (a box of radius 3) before it is made large again: one more step down and up does the same here.
    const tiny = scratchCanvas(Math.max(2, Math.round(blurred.smallWidth / 3)), Math.max(2, Math.round(blurred.smallHeight / 3)), 1);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    tiny.getContext("2d")!.drawImage(small, 0, 0, tiny.width, tiny.height);
    ctx.drawImage(tiny, 0, 0, FRAME.width, high);
    ctx.fillStyle = "#000";
    ctx.fillRect(0, plan.blurredTo, FRAME.width, high - plan.blurredTo);
  }
  for (const piece of plan.pieces) {
    ctx.save();
    // A ring is a white disc a little bigger than the piece, under it; corners are cut by a rounded rectangle (a window is a circle), as the export does.
    if (piece.ring > 0) {
      ctx.fillStyle = "#fff";
      ctx.beginPath();
      ctx.roundRect(piece.to.x - piece.ring, piece.to.y - piece.ring, piece.to.width + 2 * piece.ring, piece.to.height + 2 * piece.ring, piece.radius + piece.ring);
      ctx.fill();
    }
    if (piece.radius > 0) {
      ctx.beginPath();
      ctx.roundRect(piece.to.x, piece.to.y, piece.to.width, piece.to.height, piece.radius);
      ctx.clip();
    }
    if (source) ctx.drawImage(source.image, piece.from.x * by, piece.from.y * by, piece.from.width * by, piece.from.height * by, piece.to.x, piece.to.y, piece.to.width, piece.to.height);
    else {
      ctx.fillStyle = "#1c2230";
      ctx.fillRect(piece.to.x, piece.to.y, piece.to.width, piece.to.height);
    }
    ctx.restore();
  }
  // What covers the picture while it opens: the background (a colour, a gradient or the person's own picture) where there is one, else black.
  if (behind) {
    ctx.save();
    ctx.beginPath();
    for (const box of boxes) ctx.rect(box.x, box.y, box.width, box.height);
    ctx.clip();
    paintBehind(ctx, high, behind);
    ctx.restore();
  } else {
    ctx.fillStyle = "#000";
    for (const box of boxes) ctx.fillRect(box.x, box.y, box.width, box.height);
  }
}

/** The colour, gradient or picture of the person's own behind the picture; black when there is none. */
function paintBehind(ctx: CanvasRenderingContext2D, high: number, behind: Behind | null) {
  ctx.fillStyle = "#000";
  ctx.fillRect(0, 0, FRAME.width, high);
  if (!behind) return;
  if (behind.kind === "colour") {
    ctx.fillStyle = behind.colour;
    ctx.fillRect(0, 0, FRAME.width, high);
  } else if (behind.kind === "gradient") {
    // From the top left to the bottom right of the frame, as the export draws it.
    const fill = ctx.createLinearGradient(0, 0, FRAME.width, high);
    fill.addColorStop(0, behind.from);
    fill.addColorStop(1, behind.to);
    ctx.fillStyle = fill;
    ctx.fillRect(0, 0, FRAME.width, high);
  } else {
    const image = pictureOf(behind.file);
    if (image.complete && image.naturalWidth > 0) {
      // Covers the frame: as large as needed, the middle of it.
      const fit = Math.max(FRAME.width / image.naturalWidth, high / image.naturalHeight);
      ctx.drawImage(image, (FRAME.width - image.naturalWidth * fit) / 2, (high - image.naturalHeight * fit) / 2, image.naturalWidth * fit, image.naturalHeight * fit);
    }
  }
}
const pictures = new Map<string, HTMLImageElement>();
/** A background picture, loading or loaded: asked for once. */
function pictureOf(file: string): HTMLImageElement {
  let image = pictures.get(file);
  if (!image) {
    image = new Image();
    image.onload = () => listeners.forEach((listener) => listener());
    image.src = file;
    pictures.set(file, image);
  }
  return image;
}
const listeners = new Set<() => void>();
/** Calls `listener` whenever a background picture has loaded, so that what was drawn without it is drawn again; returns what stops it. */
export function onPictureLoaded(listener: () => void): () => void {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

/** Resolves once a background picture of the person's own can be drawn (at once for a colour, a gradient or none; also when it cannot be loaded). */
export function behindReady(behind: Behind | null): Promise<void> {
  if (behind?.kind !== "image") return Promise.resolve();
  return pictureOf(behind.file).decode().then(() => {}, () => {});
}

/** A rectangle of the frame in the pixels of a canvas drawn `by` times its size. */
export const scaled = (area: { x: number; y: number; width: number; height: number }, by: number) => ({ x: area.x * by, y: area.y * by, width: area.width * by, height: area.height * by });

/** The scratch canvases of a move at a cut: the picture kept from before the cut, and a copy of the new one (slots 0 and 1 are the blurred copy's, 2 to 5 the option stills'). */
const HELD_SLOT = 6;
const FRESH_SLOT = 7;
/** How long before a cut the picture starts being kept for the move over it, in seconds. */
const HOLD_BEFORE = 0.5;

/**
 * The move at a cut, on the picture just drawn (`export/cuts.rs` draws the same on the video): the picture before the cut, kept from the last frame drawn
 * before it, shows through the new one (the dissolve) or stays while the new one slides up over it inside `area` (the slide); the dip is black. Between
 * cuts the picture is kept for the next one. A cut that was jumped to (the slider, a pause) has no picture kept and is drawn hard.
 */
export function drawCutMove(ctx: CanvasRenderingContext2D, canvas: HTMLCanvasElement, move: ReturnType<typeof cutMoveAt>, player: { heldFor: number | null }, next: number | undefined, t: number, area: { x: number; y: number; width: number; height: number }) {
  const held = scratchCanvas(canvas.width, canvas.height, HELD_SLOT);
  if (!move) {
    if (next !== undefined && next - t < HOLD_BEFORE) {
      held.getContext("2d")!.drawImage(canvas, 0, 0);
      player.heldFor = next;
    }
    return;
  }
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  if (move.black) {
    ctx.fillStyle = "#000";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
  } else if (player.heldFor === move.cut && move.old > 0) {
    ctx.globalAlpha = move.old;
    ctx.drawImage(held, 0, 0);
  } else if (player.heldFor === move.cut && move.left > 0) {
    const fresh = scratchCanvas(canvas.width, canvas.height, FRESH_SLOT);
    fresh.getContext("2d")!.drawImage(canvas, 0, 0);
    ctx.drawImage(held, 0, 0);
    ctx.beginPath();
    ctx.rect(area.x, area.y, area.width, area.height);
    ctx.clip();
    ctx.drawImage(fresh, 0, Math.round(move.left * area.height));
  }
  ctx.restore();
}

const scratch: HTMLCanvasElement[] = [];
/** A canvas to draw on, kept between frames (`slot` tells them apart: 0 and 1 are this file's, for the blurred copy). */
export function scratchCanvas(width: number, height: number, slot = 0): HTMLCanvasElement {
  const canvas = (scratch[slot] ??= document.createElement("canvas"));
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  return canvas;
}
