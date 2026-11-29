// The small stills of the Style Studio: one frame of the person's own clip, drawn the way a choice would make it (frame, crop, title, captions, card,
// background), with the code the live preview draws with (`draw.ts` and the captions package), so that a still and the preview cannot differ.
//
// One frame of the clip's picture is kept for all of them (it is not asked for again). In the app it is a small picture file the engine makes
// (`pictureFrame`): a frame taken from a video element (`captureFrame`) comes out empty in the app's web view, and is only what is tried after it. The stills are drawn one after another with a pause between,
// those in view first, so that the preview keeps playing smoothly; each is kept until the clip changes.

import type { Behind, PreviewClip } from "../../lib/studio";
import { drawsWithMatte, leadOfClip, leadSeconds, toSource } from "../../lib/studio";
import { FRAME, blurSource, framePlan, lookOf, motionAt, moves } from "../../lib/studioFrame";
import { loadCaptionFonts, loadLogo, sceneOf } from "./captionsKit";
import { behindReady, drawPicture, scratchCanvas, type PictureSource } from "./draw";

/** What a still is drawn from: the clip as the choice would make it, the height of its frame, and what is behind the picture. */
export interface StillInput {
  clip: PreviewClip;
  frameHeight: number;
  behind: Behind | null;
  /** Where the window can show the person's logo, when the choice has one. */
  logoUrl: string | null;
}

/**
 * A drawn still: the picture, and for a choice with a colour look the news ticker and the words apart (the look is put on the picture alone and its darkened
 * corners go over the ticker and under the words, as in the preview).
 */
export interface Still {
  picture: HTMLCanvasElement;
  ticker: HTMLCanvasElement | null;
  words: HTMLCanvasElement | null;
  look: string | null;
  frameHeight: number;
}

/** What comes back for a still that was asked for: the still, or `"failed"` when it could not be drawn (the tile then shows its name alone). */
export type StillResult = Still | "failed";

/** The width the picture and its words are drawn at before they are made small: text drawn a few pixels high is laid out wrongly by the web view. */
const DRAWN = 540;
/** How wide the line round a cut-out speaker is, in pixels of the 1080-wide frame (`OUTLINE` in the engine's export). */
const OUTLINE = 6;
/** The pause between two stills (milliseconds): room for the preview to draw its own frames. */
const PAUSE_MS = 24;
/** How long the frame of the video may take to arrive before the stills are drawn without it. */
const CAPTURE_MS = 8000;
/** The widest the kept frame of the video is (pixels): more than a still shows. */
const KEPT_WIDTH = 1280;
/** The most memory the kept stills may take (bytes of their canvases): beyond it, the ones asked for longest ago that are not on screen go. */
const MOST_BYTES = 64 * 1024 * 1024;
const bytesOf = (still: StillResult): number => (still === "failed" ? 0 : [still.picture, still.ticker, still.words].reduce((sum, canvas) => sum + (canvas ? canvas.width * canvas.height * 4 : 0), 0));

/** Draws one still. `frame`: the kept frame of the video, or null (the picture is then drawn plain, as the preview does without a video). */
export function drawStill(input: StillInput, frame: PictureSource | null, t: number, width: number, logo: HTMLImageElement | null): Still {
  const { clip, frameHeight: high, behind } = input;
  const scale = DRAWN / FRAME.width;
  const tall = Math.round((DRAWN * high) / FRAME.width);
  const source = toSource(clip.kept, t);
  const plan = framePlan(clip, source);
  // The words are drawn at the moment of the video as it is played: the lead's seconds come first when the clip opens with its best moment (`t` is the clip's own).
  const at = t + leadSeconds(leadOfClip(clip));

  const large = scratchCanvas(DRAWN, tall, 2);
  const ctx = large.getContext("2d");
  if (!ctx) throw new Error("no canvas");
  drawPicture(ctx, scale, high, behind, frame, plan, clip, blurSource(clip.video, high), []);
  // The words are laid out knowing whether the speaker can be cut out of this frame: with a matte they may go behind the speaker, without they sit where
  // the look puts them when it cannot (which is what the finished clip does in a shot with nobody to cut out).
  const stands = frame?.matte ?? null;
  const { scene } = sceneOf((stands ? { ...clip, matte: { poor: [] } } : clip) as never, logo);
  const over = scratchCanvas(DRAWN, tall, 4);
  const oc = over.getContext("2d")!;
  const cutout = clip.recipe?.cutout;
  if (stands && drawsWithMatte(clip.recipe)) {
    // The matte laid out as the picture is, piece by piece: `fill` is what it is filled with where a person is (the picture itself, or the line's colour).
    const cut = (slot: number, fill: (made: CanvasRenderingContext2D) => void) => {
      const canvas = scratchCanvas(DRAWN, tall, slot);
      const made = canvas.getContext("2d")!;
      made.globalCompositeOperation = "source-over";
      made.setTransform(scale, 0, 0, scale, 0, 0);
      made.clearRect(0, 0, FRAME.width, high);
      const by = stands.width / clip.video.width;
      for (const piece of plan.pieces) {
        made.clearRect(piece.to.x, piece.to.y, piece.to.width, piece.to.height);
        made.drawImage(stands.image, piece.from.x * by, piece.from.y * by, piece.from.width * by, piece.from.height * by, piece.to.x, piece.to.y, piece.to.width, piece.to.height);
      }
      made.setTransform(1, 0, 0, 1, 0, 0);
      made.globalCompositeOperation = "source-in";
      fill(made);
      made.globalCompositeOperation = "source-over";
      return canvas;
    };
    const person = cut(8, (made) => made.drawImage(large, 0, 0));
    ctx.setTransform(scale, 0, 0, scale, 0, 0);
    if (cutout?.dim) {
      ctx.fillStyle = `rgba(0,0,0,${cutout.dim})`;
      ctx.fillRect(0, 0, FRAME.width, high);
    }
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    if (scene?.layered) {
      oc.setTransform(scale, 0, 0, scale, 0, 0);
      scene.draw(oc as never, at, "behind");
      ctx.drawImage(over, 0, 0);
    }
    if (cutout) {
      // The line round the speaker: their shape in the line's colour, laid a line's width out all round, under them.
      const line = cut(9, (made) => {
        made.fillStyle = cutout.outline;
        made.fillRect(0, 0, DRAWN, tall);
      });
      const reach = OUTLINE * scale;
      for (let step = 0; step < 16; step++) ctx.drawImage(line, Math.cos((step * Math.PI) / 8) * reach, Math.sin((step * Math.PI) / 8) * reach);
    }
    ctx.drawImage(person, 0, 0);
  }
  // A zoom, a push-in or a shake that is on at this moment moves the whole picture, as the preview's transform does.
  const motion = motionAt(clip, source, plan.focus);
  let painted = large;
  if (moves(motion)) {
    painted = scratchCanvas(DRAWN, tall, 3);
    const moved = painted.getContext("2d")!;
    moved.setTransform(1, 0, 0, 1, 0, 0);
    moved.fillStyle = "#000";
    moved.fillRect(0, 0, DRAWN, tall);
    moved.setTransform(scale, 0, 0, scale, 0, 0);
    moved.translate(motion.about.x + motion.dx, motion.about.y + motion.dy);
    moved.rotate(motion.turn);
    moved.scale(motion.scale, motion.scale);
    moved.translate(-motion.about.x, -motion.about.y);
    moved.drawImage(large, 0, 0, FRAME.width, high);
  }

  // The words: the news ticker where the clip has one, then the title and captions of this moment (but for what went behind the speaker above).
  oc.setTransform(scale, 0, 0, scale, 0, 0);
  if (scene) scene.draw(oc as never, at, scene.layered ? "front" : "all");
  else oc.clearRect(0, 0, FRAME.width, high);
  const bar = scene?.ticker;
  let strip: HTMLCanvasElement | null = null;
  if (bar) {
    strip = scratchCanvas(DRAWN, Math.ceil(bar.height * scale), 5);
    const tc = strip.getContext("2d")!;
    tc.setTransform(scale, 0, 0, scale, 0, 0);
    const size = bar.measure(tc as never);
    tc.translate(-bar.offset(at, size.period), 0);
    bar.draw(tc as never, size);
  }

  const height = Math.round((width * high) / FRAME.width);
  const look = lookOf(clip);
  const make = () => {
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const made = canvas.getContext("2d")!;
    made.imageSmoothingEnabled = true;
    made.imageSmoothingQuality = "high";
    return [canvas, made] as const;
  };
  const [picture, pc] = make();
  pc.drawImage(painted, 0, 0, width, height);
  // With a colour look the ticker and the words are layers of their own, so that the look can be put on the picture alone and its corners between them.
  const [ticker, tc] = look && strip ? make() : [null, pc];
  if (strip && bar) tc.drawImage(strip, 0, (bar.y * width) / FRAME.width, width, (strip.height * width) / DRAWN);
  const [words, wc] = look ? make() : [null, pc];
  wc.drawImage(over, 0, 0, width, height);
  return { picture, ticker, words, look, frameHeight: high };
}

/** A frame from a picture file (the one the engine makes of a moment of the clip); null when the file cannot be shown. */
export function pictureFrame(url: string, matteUrl?: string): Promise<PictureSource | null> {
  const load = (address: string) =>
    new Promise<PictureSource | null>((resolve) => {
      const image = new Image();
      image.onload = () => resolve(image.naturalWidth > 0 ? { image, width: image.naturalWidth } : null);
      image.onerror = () => resolve(null);
      image.src = address;
    });
  // The frame's matte goes with it when the engine says it has one (a frame with nobody to cut out has none, and is drawn as the look falls back).
  return Promise.all([load(url), matteUrl ? load(matteUrl) : null]).then(([frame, matte]) => (frame && matte ? { ...frame, matte } : frame));
}


/** Whether nothing at all was drawn on a canvas (every pixel looked at is see-through). A canvas that may not be read has a video's picture on it. */
function isBlank(ctx: CanvasRenderingContext2D, width: number, height: number): boolean {
  try {
    for (const [x, y] of [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]] as const) {
      if (ctx.getImageData(Math.floor(width * x), Math.floor(height * y), 1, 1).data[3] !== 0) return false;
    }
    return true;
  } catch {
    return false;
  }
}

/** Why a frame could not be taken from the video, for the log. */
export type CaptureProblem = "error" | "timeout" | "empty";

/**
 * One frame of a video file, `at` seconds into it, kept on a canvas; null when the file cannot be played, does not answer in time, or gives no picture
 * (the app's web view says a video that is not on screen and never played is ready, and then draws nothing of it): `failed` is told which. The video is
 * let go of once the frame is taken.
 */
export function captureFrame(url: string, at: number, failed?: (why: CaptureProblem) => void): Promise<PictureSource | null> {
  return new Promise((resolve) => {
    const video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    video.preload = "auto";
    video.className = "studio-source";
    video.setAttribute("aria-hidden", "true");
    let settled = false;
    const finish = (found: PictureSource | null, why?: CaptureProblem) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      video.removeAttribute("src");
      video.load();
      video.remove();
      if (!found && why) failed?.(why);
      resolve(found);
    };
    const take = () => {
      if (settled || video.readyState < 2 || video.seeking || !video.videoWidth) return;
      const width = Math.min(video.videoWidth, KEPT_WIDTH);
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = Math.round((width * video.videoHeight) / video.videoWidth);
      const ctx = canvas.getContext("2d");
      if (!ctx) return finish(null, "error");
      ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
      if (isBlank(ctx, canvas.width, canvas.height)) return finish(null, "empty");
      finish({ image: canvas, width });
    };
    const timer = window.setTimeout(() => finish(null, "timeout"), CAPTURE_MS);
    video.addEventListener("error", () => finish(null, "error"));
    video.addEventListener("loadedmetadata", () => {
      video.currentTime = Math.max(0, Math.min(at, (video.duration || at + 1) - 0.05));
    });
    // The frame is there once the seek is done and the video has data for it, whichever comes last.
    for (const event of ["seeked", "loadeddata", "canplay"]) video.addEventListener(event, take);
    video.src = url;
    document.body.append(video);
  });
}

interface Waiting<Choice> {
  key: string;
  choice: Choice;
  width: number;
  /** The moment of the clip it shows, when not the usual one. */
  moment?: number;
  listeners: Set<(result: StillResult) => void>;
  /** How many of those who asked have it in view. */
  urgent: number;
}

/** What the stills of one clip are made with. */
export interface StillsSetup<Choice> {
  /** The clip's picture at a moment of the clip (seconds); null when it cannot be had (the stills are then drawn plain). Asked once for each moment. */
  frame(t: number): Promise<PictureSource | null>;
  /** The moment of the clip (seconds) a still shows unless it is asked for at another. */
  t: number;
  /** What a choice is drawn from. */
  inputOf(choice: Choice): StillInput;
  /** What tells two choices apart, for what a still shows. */
  keyOf(choice: Choice): string;
  /** For tests: what draws (`drawStill`) and what waits between two stills. */
  draw?: typeof drawStill;
  pause?: (then: () => void) => void;
}

/**
 * The stills of one clip: asked for by the tiles, drawn one at a time (those in view first, the rest in the order asked), kept by what they show.
 * A new one is made for another clip; `clear` forgets everything.
 */
export class Stills<Choice> {
  private readonly kept = new Map<string, StillResult>();
  private readonly waiting = new Map<string, Waiting<Choice>>();
  /** The kept frame of the video for each moment stills are drawn at. */
  private readonly frames = new Map<number, Promise<PictureSource | null>>();
  private readonly logos = new Map<string, Promise<HTMLImageElement | null>>();
  private running = false;
  private generation = 0;
  private bytes = 0;

  constructor(private readonly setup: StillsSetup<Choice>) {}

  /** What tells the still of a choice at a width from every other. */
  keyOf(choice: Choice, width: number, moment?: number): string {
    return `${width}|${moment === undefined || moment === this.setup.t ? "" : `${moment.toFixed(2)}|`}${this.setup.keyOf(choice)}`;
  }

  /** The still of a key, if it is drawn already. */
  ready(key: string): StillResult | undefined {
    const found = this.kept.get(key);
    // Asked for again: the last to go when there are too many.
    if (found) {
      this.kept.delete(key);
      this.kept.set(key, found);
    }
    return found;
  }

  /**
   * Asks for a still; `listener` is told when it is drawn. `urgent`: it is in view, so it goes before those that are not. Returns what takes the
   * request back (a still nobody waits for any more is not drawn).
   */
  want(choice: Choice, width: number, urgent: boolean, listener: (result: StillResult) => void, moment?: number): () => void {
    const key = this.keyOf(choice, width, moment);
    let entry = this.waiting.get(key);
    if (!entry) this.waiting.set(key, (entry = { key, choice, width, moment, listeners: new Set(), urgent: 0 }));
    entry.listeners.add(listener);
    if (urgent) entry.urgent += 1;
    const asked = entry;
    this.run();
    return () => {
      if (!asked.listeners.delete(listener)) return;
      if (urgent) asked.urgent -= 1;
      if (asked.listeners.size === 0 && this.waiting.get(key) === asked) this.waiting.delete(key);
    };
  }

  /** Forgets every still and every request (the clip changed, or the screen closed). */
  clear(): void {
    this.generation += 1;
    this.kept.clear();
    this.bytes = 0;
    this.waiting.clear();
    this.frames.clear();
    this.running = false;
  }

  private next(): Waiting<Choice> | undefined {
    let first: Waiting<Choice> | undefined;
    for (const entry of this.waiting.values()) {
      if (entry.urgent > 0) return entry;
      first ??= entry;
    }
    return first;
  }

  private run(): void {
    if (this.running) return;
    this.running = true;
    void this.work(this.generation);
  }

  private async work(generation: number): Promise<void> {
    const { setup } = this;
    const pause = setup.pause ?? ((then: () => void) => void window.setTimeout(then, PAUSE_MS));
    await loadCaptionFonts();
    // The usual moment's frame first: most stills are of it.
    await this.frameAt(setup.t);
    while (generation === this.generation) {
      const entry = this.next();
      if (!entry) break;
      const t = entry.moment ?? setup.t;
      const frame = await this.frameAt(t);
      if (generation !== this.generation) return;
      let result: StillResult = "failed";
      try {
        const input = setup.inputOf(entry.choice);
        await behindReady(input.behind);
        const logo = input.logoUrl ? await this.logo(input.logoUrl) : null;
        if (generation !== this.generation) return;
        const started = performance.now();
        result = (setup.draw ?? drawStill)(input, frame, t, entry.width, logo);
        // How long each took, for anyone measuring (the browser's own timeline).
        performance.measure?.("studio-still", { start: started, end: performance.now() });
      } catch {
        result = "failed";
      }
      if (generation !== this.generation) return;
      this.waiting.delete(entry.key);
      this.keep(entry.key, result);
      for (const listener of entry.listeners) listener(result);
      await new Promise<void>((resolve) => pause(resolve));
    }
    if (generation === this.generation) this.running = false;
  }

  /** The frame of the clip's picture at a moment of the clip, taken once. */
  private frameAt(t: number): Promise<PictureSource | null> {
    let found = this.frames.get(t);
    if (!found) {
      found = this.setup.frame(t).catch(() => null);
      this.frames.set(t, found);
    }
    return found;
  }

  private keep(key: string, result: StillResult): void {
    this.kept.set(key, result);
    this.bytes += bytesOf(result);
    for (const [old, still] of this.kept) {
      if (this.bytes <= MOST_BYTES) break;
      if (old === key || (still !== "failed" && still.picture.isConnected)) continue;
      this.kept.delete(old);
      this.bytes -= bytesOf(still);
    }
  }

  private logo(url: string): Promise<HTMLImageElement | null> {
    let found = this.logos.get(url);
    if (!found) this.logos.set(url, (found = loadLogo(url)));
    return found;
  }
}
