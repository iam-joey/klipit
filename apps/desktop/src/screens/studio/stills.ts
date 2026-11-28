// The small stills of the Style Studio: one frame of the person's own clip, drawn the way a choice would make it (frame, crop, title, captions, card,
// background), with the code the live preview draws with (`draw.ts` and the captions package), so that a still and the preview cannot differ.
//
// One frame of the clip's picture is kept for all of them (the video is not asked again). The stills are drawn one after another with a pause between,
// those in view first, so that the preview keeps playing smoothly; each is kept until the clip changes.

import type { Behind, PreviewClip } from "../../lib/studio";
import { toSource } from "../../lib/studio";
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

  const large = scratchCanvas(DRAWN, tall, 2);
  const ctx = large.getContext("2d");
  if (!ctx) throw new Error("no canvas");
  drawPicture(ctx, scale, high, behind, frame, plan, clip, blurSource(clip.video, high), []);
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

  // The words: the news ticker where the clip has one, then the title and captions of this moment.
  const { scene } = sceneOf(clip as never, logo);
  const over = scratchCanvas(DRAWN, tall, 4);
  const oc = over.getContext("2d")!;
  oc.setTransform(scale, 0, 0, scale, 0, 0);
  if (scene) scene.draw(oc as never, t);
  else oc.clearRect(0, 0, FRAME.width, high);
  const bar = scene?.ticker;
  let strip: HTMLCanvasElement | null = null;
  if (bar) {
    strip = scratchCanvas(DRAWN, Math.ceil(bar.height * scale), 5);
    const tc = strip.getContext("2d")!;
    tc.setTransform(scale, 0, 0, scale, 0, 0);
    const size = bar.measure(tc as never);
    tc.translate(-bar.offset(t, size.period), 0);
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

/**
 * One frame of a video file, `at` seconds into it, kept on a canvas; null when the file cannot be played or does not answer in time. The video is let go
 * of once the frame is taken.
 */
export function captureFrame(url: string, at: number): Promise<PictureSource | null> {
  return new Promise((resolve) => {
    const video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    video.preload = "auto";
    video.className = "studio-source";
    video.setAttribute("aria-hidden", "true");
    let settled = false;
    const finish = (found: PictureSource | null) => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      video.removeAttribute("src");
      video.load();
      video.remove();
      resolve(found);
    };
    const take = () => {
      if (settled || video.readyState < 2 || video.seeking || !video.videoWidth) return;
      const width = Math.min(video.videoWidth, KEPT_WIDTH);
      const canvas = document.createElement("canvas");
      canvas.width = width;
      canvas.height = Math.round((width * video.videoHeight) / video.videoWidth);
      const ctx = canvas.getContext("2d");
      if (!ctx) return finish(null);
      ctx.drawImage(video, 0, 0, canvas.width, canvas.height);
      finish({ image: canvas, width });
    };
    const timer = window.setTimeout(() => finish(null), CAPTURE_MS);
    video.addEventListener("error", () => finish(null));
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
  /** The clip's picture as the window plays it, and the moment of that file to take; null when there is none. */
  video: { url: string; at: number } | null;
  /** The moment of the clip (seconds) a still shows unless it is asked for at another. */
  t: number;
  /** The moment of the video file that shows the clip at `t` seconds, for a still asked for at a moment of its own. */
  videoAt?: (t: number) => number;
  /** What a choice is drawn from. */
  inputOf(choice: Choice): StillInput;
  /** What tells two choices apart, for what a still shows. */
  keyOf(choice: Choice): string;
  /** For tests: what draws (`drawStill`) and what waits between two stills. */
  draw?: typeof drawStill;
  capture?: typeof captureFrame;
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

  /** The frame of the video at a moment of the clip, taken once. */
  private frameAt(t: number): Promise<PictureSource | null> {
    const { setup } = this;
    let found = this.frames.get(t);
    if (!found) {
      const at = setup.video ? (t === setup.t || !setup.videoAt ? setup.video.at : setup.videoAt(t)) : 0;
      found = setup.video ? (setup.capture ?? captureFrame)(setup.video.url, at) : Promise.resolve(null);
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
