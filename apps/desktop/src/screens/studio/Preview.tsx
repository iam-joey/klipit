import { forwardRef, memo, useEffect, useImperativeHandle, useMemo, useRef, useState } from "react";
import type { StudioLook } from "../../bridge/types";
import { clipSeconds, toClip, toSource, type Behind, type Opening, type PreviewClip } from "../../lib/studio";
import { FRAME, LOOKS, fadeUp, vignetteOf, framePlan, blurSource, lookOf, motionAt, motionTransform, moves, openingBoxes, cardShows, cutMoveAt, cutMoveOf, cutTimes, fadeOutAt, slideArea, type CutMove, type FramePlan } from "../../lib/studioFrame";
import { Button } from "../../ui";
import type { Scene } from "@captions/scene.ts";
import { drawEndCard, loadCaptionFonts, loadLogo, sceneOf } from "./captionsKit";

export interface PreviewHandle {
  /** Plays from this many seconds into the clip (what clicking a move does). */
  playFrom(seconds: number): void;
  /** What the keyboard does: play or pause, move by some seconds (negative for back), sound on or off. Each is a button on the preview too. */
  togglePlay(): void;
  step(seconds: number): void;
  toggleSound(): void;
}

/** A row of the matrix that turns a pixel into twice its luma (Rec. 709) in each colour. */
const LIGHTNESS = "0.4252 1.4304 0.1444";

/** The darkened corners of each look that has them, as the gradient that is laid over the picture: made once, not on every frame. */
const VIGNETTES: Record<string, string> = Object.fromEntries(Object.entries(LOOKS).flatMap(([name, look]) => (look.vignette ? [[name, vignetteOf(look.vignette)]] : [])));

/** The SVG that makes each colour look (hidden; the picture refers to it). */
const LookFilters = memo(function LookFilters() {
  return (
    <svg width="0" height="0" aria-hidden style={{ position: "absolute" }}>
      {Object.entries(LOOKS).map(([name, look]) => {
        const table = (offset: number) => look.curve.map((v) => Math.min(1, Math.max(0, (v - 0.5) * look.contrast + 0.5 + offset)).toFixed(4)).join(" ");
        const toning = (
          <feComponentTransfer>
            <feFuncR type="table" tableValues={table(look.cast[0])} />
            <feFuncG type="table" tableValues={table(look.cast[1])} />
            <feFuncB type="table" tableValues={table(look.cast[2])} />
          </feComponentTransfer>
        );
        const saturation = <feColorMatrix type="saturate" values={String(look.saturate)} />;
        // The tint by tone: each pixel's lightness (twice its luma, as the export's colour balance has it) looks up how far each colour moves, kept 0.5 up so
        // that it can be below zero; it is added to the picture, then the colour change and the contrast follow.
        const tint = (steps: number[]) => steps.map((v) => (v + 0.5).toFixed(4)).join(" ");
        return (
          <filter key={name} id={`studio-look-${name}`} colorInterpolationFilters="sRGB">
            {look.balance ? (
              <>
                <feColorMatrix type="matrix" values={`${LIGHTNESS} 0 0  ${LIGHTNESS} 0 0  ${LIGHTNESS} 0 0  0 0 0 0 1`} result="lightness" />
                <feComponentTransfer in="lightness" result="tint">
                  <feFuncR type="table" tableValues={tint(look.balance[0])} />
                  <feFuncG type="table" tableValues={tint(look.balance[1])} />
                  <feFuncB type="table" tableValues={tint(look.balance[2])} />
                </feComponentTransfer>
                <feComposite in="SourceGraphic" in2="tint" operator="arithmetic" k1="0" k2="1" k3="1" k4="-0.5" />
                {saturation}
                {toning}
              </>
            ) : (
              <>
                {saturation}
                {toning}
              </>
            )}
          </filter>
        );
      })}
    </svg>
  );
});

const SLIDER_STEPS = 1000;
/** The least width, in pixels, the picture and its words are drawn at (the frame is 1080 wide). */
const MIN_DRAWN = 540;
/** How long a draw waits for the window's next animation frame before it is made anyway (a window that is off screen gets none). */
const FRAME_WAIT_MS = 120;
/** How long, in seconds, the follow badge takes to slide up. */
const BADGE_SLIDE = 0.4;
/** Whether the window tells when it has put a new video frame on screen: the picture is then drawn once for each, and not otherwise. */
const VIDEO_FRAMES = typeof HTMLVideoElement !== "undefined" && "requestVideoFrameCallback" in HTMLVideoElement.prototype;

/** What the drawing loop is given from the screen each time it draws. */
interface Latest {
  clip: PreviewClip;
  scene: Scene | null;
  seconds: number;
  cardSeconds: number;
  card: { fade_in?: number; fade_out?: number } | undefined;
  /** The move the style draws on the picture at the clip's cuts (a dissolve, a slide, a dip), and where the cuts are (seconds into the clip). */
  cutMove: CutMove | null;
  cuts: number[];
  fps: number;
  sourceStart: number;
  hasVideo: boolean;
  frameHeight: number;
  behind: Behind | null;
  blurPieces: ReturnType<typeof blurSource>;
  /** When the follow badge slides up (seconds into the clip), and whether the clip has the news ticker: what moves between two frames of the video. */
  badges: number[];
  ticker: boolean;
}

/** What the loop is asked for: draw at the next chance (something changed), or draw because the video put up a new frame. */
interface Driver {
  request(): void;
  frame(): void;
}
const IDLE: Driver = { request() {}, frame() {} };

/**
 * The live preview: the clip's own picture, put on the frame the way the planner placed it, with the clip's real words and headline drawn over it by the
 * captions package. Everything is drawn here in the window as the choice changes; no video is made. A phone-shaped picture, play and pause, a position
 * slider and sound.
 *
 * It draws only when there is something new to show: once for each frame the video puts up while it plays, once when anything changes while it is paused
 * (a move of the slider, a new choice, the size), and every animation frame only for what moves between two frames of the video (an opening, a zoom or a
 * shake, the end card, the badge sliding up, the ticker) or when there is no video to take the time from.
 */
export const StudioPreview = forwardRef<PreviewHandle, { look: StudioLook; clip: PreviewClip; videoUrl: string | null; preparing?: boolean; frameHeight: number; behind: Behind | null; logoUrl?: string | null }>(function StudioPreview({ look, clip, videoUrl: address, preparing, frameHeight, behind, logoUrl }, handle) {
  const stage = useRef<HTMLDivElement>(null);
  const [broken, setBroken] = useState(false);
  const videoUrl = address && !broken ? address : null;
  useEffect(() => setBroken(false), [address]);
  const picture = useRef<HTMLCanvasElement>(null);
  const overlay = useRef<HTMLCanvasElement>(null);
  /** The news ticker: a box the size of its bar, with the wide strip in it moved along each frame (not drawn again). */
  const tickerBox = useRef<HTMLDivElement>(null);
  const tickerStrip = useRef<HTMLCanvasElement>(null);
  const flash = useRef<HTMLDivElement>(null);
  const vignette = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const slider = useRef<HTMLInputElement>(null);
  const [playing, setPlaying] = useState(true);
  const [sound, setSound] = useState(false);
  const [width, setWidth] = useState(320);
  const [fontsReady, setFontsReady] = useState(false);

  const stageWidth = useRef(width);
  stageWidth.current = width;

  const seconds = useMemo(() => clipSeconds(clip.kept), [clip.kept]);
  const card = clip.recipe?.ending?.card;
  const cardSeconds = card?.seconds ?? 0;
  const sourceStart = look.picture?.source_start ?? 0;
  // The person's logo, drawn by the captions package like the export does once its picture is loaded.
  const [logo, setLogo] = useState<HTMLImageElement | null>(null);
  useEffect(() => {
    let current = true;
    setLogo(null);
    if (logoUrl) void loadLogo(logoUrl).then((image) => current && setLogo(image));
    return () => {
      current = false;
    };
  }, [logoUrl]);
  // Made once the fonts and sticker pictures are loaded: a scene lays its text out the first time it draws it, and keeps that.
  const { scene, problem } = useMemo(() => (fontsReady ? sceneOf(clip as never, logo) : { scene: null, problem: null }), [clip, logo, fontsReady]);
  const blurPieces = useMemo(() => blurSource(clip.video, frameHeight), [clip.video, frameHeight]);
  const badges = useMemo(() => scene?.shown.filter((one) => one.kind === "badge").map((one) => one.start) ?? [], [scene]);
  const cutMove = cutMoveOf(clip);
  const cuts = useMemo(() => (cutMove ? cutTimes(clip) : []), [cutMove, clip]);

  // Where the player is, kept out of React state: it changes every frame. `dirty`: the picture must be drawn again whether or not the video has a new frame;
  // `frames` and `painted`: the video frames put up so far, and the count the picture was last drawn at.
  const live = useRef({ playing: true, t: 0, cardFrom: null as number | null, virtualFrom: 0, sinceKey: "", dirty: true, frames: 0, painted: -1, heldFor: null as number | null });
  const given: Latest = { clip, scene, seconds, cardSeconds, card, cutMove, cuts, fps: look.fps ?? 30, sourceStart, hasVideo: !!videoUrl, frameHeight, behind, blurPieces, badges, ticker: clip.recipe?.template?.kind === "news" };
  const latest = useRef(given);
  latest.current = given;
  live.current.playing = playing;
  const driver = useRef<Driver>(IDLE);

  useEffect(() => void loadCaptionFonts().then(() => setFontsReady(true)), []);
  useEffect(() => {
    const element = stage.current;
    if (!element) return;
    const measure = () => setWidth(element.clientWidth || 320);
    measure();
    const watcher = new ResizeObserver(measure);
    watcher.observe(element);
    return () => watcher.disconnect();
  }, []);

  /** Puts the player at a moment of the clip. */
  function seekTo(t: number) {
    const { clip: now, sourceStart: start, hasVideo } = latest.current;
    const at = Math.max(0, Math.min(t, latest.current.seconds - 0.01));
    live.current.t = at;
    live.current.cardFrom = null;
    live.current.virtualFrom = performance.now() - at * 1000;
    const element = video.current;
    if (element && hasVideo) element.currentTime = Math.max(0, toSource(now.kept, at) - start);
    driver.current.request();
  }

  useImperativeHandle(handle, () => ({
    playFrom(t) {
      seekTo(t);
      setPlaying(true);
      if (video.current && latest.current.hasVideo) void video.current.play().catch(() => {});
    },
    togglePlay: () => setPlaying((on) => !on),
    step: (seconds) => seekTo(live.current.t + seconds),
    toggleSound: () => latest.current.hasVideo && setSound((on) => !on),
  }));

  // Play and pause.
  useEffect(() => {
    const element = video.current;
    if (element && videoUrl) {
      if (playing) void element.play().catch(() => {});
      else element.pause();
    }
    driver.current.request();
  }, [playing, videoUrl]);
  useEffect(() => {
    if (video.current) video.current.muted = !sound;
  }, [sound]);

  // The drawing loop. `draw` puts the player where it is and draws that moment; it says whether the picture will move again before the video's next frame.
  useEffect(() => {
    const player = live.current;
    let frameRequest = 0;
    let fallback = 0;
    // Styles are written only when they change.
    const written: Record<string, string> = {};
    // The strip of the news ticker is drawn once for each scene and width, and slid along after that.
    const strip = { scene: null as Scene | null, width: 0, period: 1 };
    const put = (name: string, element: HTMLElement | null, property: "filter" | "transform" | "opacity" | "display" | "backgroundImage", value: string) => {
      if (!element || written[name] === value) return;
      written[name] = value;
      element.style[property] = value;
    };
    const draw = (nowMs: number): boolean => {
      const { clip: now, scene: current, seconds: length, cardSeconds: tail, card: ending, cutMove: cutKind, cuts: cutList, fps, sourceStart: start, hasVideo, frameHeight: high, behind: back, blurPieces: blurred, badges: slides, ticker } = latest.current;
      const element = video.current;
      const kept = now.kept;

      // Where the clip is: the video's own time, skipping what was cut, then the end card, then round again.
      if (player.cardFrom !== null) {
        if ((nowMs - player.cardFrom) / 1000 >= tail) {
          player.cardFrom = null;
          seekTo(0);
        }
      } else if (hasVideo && element && element.readyState >= 2) {
        const source = element.currentTime + start;
        const spanIndex = kept.findIndex((span) => source >= span.start - 0.04 && source < span.end);
        if (player.playing && spanIndex === -1) {
          const next = kept.find((span) => span.start > source);
          if (next) element.currentTime = next.start - start;
          else if (tail > 0) player.cardFrom = nowMs;
          else seekTo(0);
        } else if (spanIndex === -1 && source < kept[0]!.start) element.currentTime = kept[0]!.start - start;
        player.t = Math.min(length, toClip(kept, source));
      } else if (!hasVideo && player.playing) {
        player.t = (nowMs - player.virtualFrom) / 1000;
        if (player.t >= length) {
          if (tail > 0) player.cardFrom = nowMs;
          else seekTo(0);
        }
      }
      const t = player.cardFrom !== null ? length : Math.min(player.t, length);
      const source = toSource(kept, t);
      if (slider.current && document.activeElement !== slider.current) slider.current.value = String(Math.round((t / length) * SLIDER_STEPS));

      const canvas = picture.current;
      const over = overlay.current;
      if (!canvas || !over) return false;
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      // Drawn at least this wide, whatever size it is shown at: text drawn at a few pixels high is laid out wrongly by the web view (its smallest font size).
      const widthPx = Math.max(MIN_DRAWN, Math.round(stageWidth.current * dpr));
      const heightPx = Math.round((widthPx * high) / FRAME.width);
      // A canvas whose size is set is cleared: both are drawn again.
      for (const c of [canvas, over]) if (c.width !== widthPx || c.height !== heightPx) { c.width = widthPx; c.height = heightPx; player.sinceKey = ""; player.dirty = true; }
      const scale = widthPx / FRAME.width;
      const ctx = canvas.getContext("2d");
      const oc = over.getContext("2d");
      if (!ctx || !oc) return false;

      // The card after the clip: black, the handle fading in over it.
      if (player.cardFrom !== null) {
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.fillStyle = "#000";
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        oc.setTransform(scale, 0, 0, scale, 0, 0);
        if (current) drawEndCard(oc as never, now as never, current.style);
        put("over", over, "opacity", String(cardShows(ending, (nowMs - player.cardFrom) / 1000, tail)));
        put("filter", canvas, "filter", "");
        put("transform", canvas, "transform", "");
        put("flash", flash.current, "opacity", "0");
        put("frame", frame.current, "opacity", "1");
        put("ticker", tickerBox.current, "display", "none");
        player.sinceKey = "";
        player.dirty = true;
        return true;
      }
      // A move at a cut: the dip is black over the captions too.
      const cutting = cutKind ? cutMoveAt(cutKind, cutList, t, fps) : null;
      put("over", over, "opacity", cutting?.black ? "0" : "1");

      const plan = framePlan(now, source);
      const motion = motionAt(now, source, plan.focus);
      const opening = now.recipe?.opening as Opening | undefined;
      const opens = !!opening && t < (opening.lead ?? 0.033) + opening.seconds;
      const moving = moves(motion) || motion.flash > 0;
      // The picture is drawn again when the video has a new frame, when something changed, or while it moves by itself; the captions only when they change.
      if (player.dirty || player.frames !== player.painted || opens || moving || (!hasVideo && player.playing)) {
        player.dirty = false;
        player.painted = player.frames;
        drawPicture(ctx, scale, high, back, element && hasVideo && element.readyState >= 2 ? element : null, plan, now, blurred, opening ? openingBoxes(opening, plan.area ?? { x: 0, y: 0, width: FRAME.width, height: high }, t, high) : []);
        if (cutKind) drawCutMove(ctx, canvas, cutting, player, cutList.find((cut) => cut > t), t, scaled(slideArea(now, high), scale));
        const name = lookOf(now);
        put("filter", canvas, "filter", name ? `url(#studio-look-${name})` : "");
        put("vignette", vignette.current, "backgroundImage", (name && VIGNETTES[name]) || "none");
        put("transform", canvas, "transform", moves(motion) ? motionTransform(motion) : "");
        put("flash", flash.current, "opacity", String(motion.flash));
        put("frame", frame.current, "opacity", String(fadeUp(opening, t) * (1 - fadeOutAt(now, t, length))));
      }

      const bar = current?.ticker;
      const [box, across] = [tickerBox.current, tickerStrip.current];
      if (bar && box && across) {
        if (strip.scene !== current || strip.width !== widthPx) {
          const sctx = across.getContext("2d");
          if (sctx) {
            const size = bar.measure(sctx as never);
            across.width = Math.ceil(size.width * scale);
            across.height = Math.ceil(bar.height * scale);
            // Its size (in the frame's 1080-wide units) is set here and nowhere else.
            across.style.width = `${size.width}px`;
            across.style.height = `${bar.height}px`;
            box.style.height = `${bar.height}px`;
            sctx.setTransform(scale, 0, 0, scale, 0, 0);
            bar.draw(sctx as never, size);
            Object.assign(strip, { scene: current, width: widthPx, period: size.period });
          }
        }
        put("ticker", box, "display", "block");
        put("ticker-y", box, "transform", `translateY(${bar.y}px)`);
        put("ticker-x", across, "transform", `translateX(${-bar.offset(t, strip.period)}px)`);
      } else put("ticker", box, "display", "none");
      if (current) {
        const key = `${current.keyAt(t)}|${widthPx}`;
        if (key !== player.sinceKey) {
          player.sinceKey = key;
          oc.setTransform(scale, 0, 0, scale, 0, 0);
          current.draw(oc as never, t);
        }
      } else if (player.sinceKey !== "none") {
        player.sinceKey = "none";
        oc.clearRect(0, 0, over.width, over.height);
      }
      return player.playing && (!hasVideo || !VIDEO_FRAMES || opens || moving || ticker || slides.some((from) => t >= from - 0.05 && t < from + BADGE_SLIDE));
    };
    const tick = () => {
      cancelAnimationFrame(frameRequest);
      window.clearTimeout(fallback);
      frameRequest = fallback = 0;
      if (draw(performance.now())) schedule();
    };
    // The next animation frame draws, and so does a timer a little after it if the window is not getting any: a first draw always happens.
    function schedule() {
      if (frameRequest) return;
      frameRequest = requestAnimationFrame(tick);
      fallback = window.setTimeout(tick, FRAME_WAIT_MS);
    }
    driver.current = {
      request() {
        player.dirty = true;
        schedule();
      },
      // A new frame of the video: drawn now, unless an animation frame is about to draw anyway.
      frame() {
        if (!frameRequest && draw(performance.now())) schedule();
      },
    };
    onPictureLoaded = () => driver.current.request();
    driver.current.request();
    return () => {
      cancelAnimationFrame(frameRequest);
      window.clearTimeout(fallback);
      driver.current = IDLE;
      onPictureLoaded = () => {};
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Each frame the video puts up is drawn once.
  useEffect(() => {
    const element = video.current;
    if (!element || !videoUrl || !VIDEO_FRAMES) return;
    let request = 0;
    const onFrame = () => {
      live.current.frames += 1;
      driver.current.frame();
      request = element.requestVideoFrameCallback(onFrame);
    };
    request = element.requestVideoFrameCallback(onFrame);
    return () => element.cancelVideoFrameCallback(request);
  }, [videoUrl]);

  // Drawn again when what it is drawn from changes: the clip (the choice), the captions, the fonts, the room, the size.
  useEffect(() => {
    live.current.sinceKey = "";
    driver.current.request();
  }, [clip, scene, fontsReady, behind, frameHeight, blurPieces, width, look.clip.id]);
  // A new clip starts from its beginning.
  useEffect(() => {
    seekTo(0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [look.clip.id, videoUrl]);

  const changed = () => driver.current.request();
  return (
    <div className="studio-preview">
      <LookFilters />
      <div className="studio-stage" ref={stage} style={{ aspectRatio: `${FRAME.width} / ${frameHeight}` }}>
        <div className="studio-frame" ref={frame} style={{ height: frameHeight, transform: `scale(${width / FRAME.width})` }}>
          <canvas ref={picture} className="studio-picture" aria-label="The clip with the style you chose" role="img" />
          <div ref={tickerBox} className="studio-ticker" style={{ display: "none" }}>
            <canvas ref={tickerStrip} aria-hidden />
          </div>
          <div ref={vignette} className="studio-vignette" />
          <div ref={flash} className="studio-flash" />
          <canvas ref={overlay} className="studio-captions" aria-hidden />
        </div>
        {!videoUrl ? <p className="studio-nopicture">{preparing ? "Getting the preview ready…" : broken ? "The window could not play this video, so the picture is drawn plain here. The finished clip is not affected." : look.picture ? "The preview of this video could not be made, so the picture is drawn plain here. The finished clip is not affected." : (look.picture_missing ?? "The picture of this video is not on this Mac.")}</p> : null}
        {problem ? <p className="studio-nopicture studio-nocaptions">{problem}</p> : null}
      </div>
      {videoUrl ? <video ref={video} className="studio-source" src={videoUrl} playsInline muted preload="auto" aria-hidden onError={() => setBroken(true)} onSeeked={changed} onLoadedData={changed} onEnded={changed} /> : null}
      <div className="studio-transport">
        <Button aria-label={playing ? "Pause" : "Play"} onClick={() => setPlaying((on) => !on)}>
          {playing ? "Pause" : "Play"}
        </Button>
        <input
          ref={slider}
          type="range"
          min={0}
          max={SLIDER_STEPS}
          defaultValue={0}
          aria-label="Position in the clip"
          onInput={(e) => seekTo((Number(e.currentTarget.value) / SLIDER_STEPS) * latest.current.seconds)}
        />
        <Button aria-pressed={sound} onClick={() => setSound((on) => !on)} disabled={!videoUrl}>
          {sound ? "Sound on" : "Sound off"}
        </Button>
      </div>
    </div>
  );
});

/** The picture of a moment on the frame: black, the blurred copy when the layout has one, each piece in its place, then the black of an opening. */
function drawPicture(ctx: CanvasRenderingContext2D, scale: number, high: number, behind: Behind | null, source: HTMLVideoElement | null, plan: FramePlan, clip: PreviewClip, blurred: ReturnType<typeof blurSource>, boxes: { x: number; y: number; width: number; height: number }[]) {
  ctx.setTransform(scale, 0, 0, scale, 0, 0);
  paintBehind(ctx, high, behind);
  // The clip file's pixels are the video's as the planner saw it; the file played may be a smaller copy of it.
  const by = source ? source.videoWidth / clip.video.width : 1;
  if (source && plan.blurredTo !== null) {
    const small = shrunk(blurred.smallWidth, blurred.smallHeight);
    small.getContext("2d")!.drawImage(source, blurred.crop.x * by, blurred.crop.y * by, blurred.crop.width * by, blurred.crop.height * by, 0, 0, blurred.smallWidth, blurred.smallHeight);
    // The export blurs the small copy (a box of radius 3) before it is made large again: one more step down and up does the same here.
    const tiny = shrunk(Math.max(2, Math.round(blurred.smallWidth / 3)), Math.max(2, Math.round(blurred.smallHeight / 3)), 1);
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
    if (source) ctx.drawImage(source, piece.from.x * by, piece.from.y * by, piece.from.width * by, piece.from.height * by, piece.to.x, piece.to.y, piece.to.width, piece.to.height);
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
    let image = pictures.get(behind.file);
    if (!image) {
      image = new Image();
      image.onload = () => onPictureLoaded();
      image.src = behind.file;
      pictures.set(behind.file, image);
    }
    if (image.complete && image.naturalWidth > 0) {
      // Covers the frame: as large as needed, the middle of it.
      const fit = Math.max(FRAME.width / image.naturalWidth, high / image.naturalHeight);
      ctx.drawImage(image, (FRAME.width - image.naturalWidth * fit) / 2, (high - image.naturalHeight * fit) / 2, image.naturalWidth * fit, image.naturalHeight * fit);
    }
  }
}
const pictures = new Map<string, HTMLImageElement>();
/** Called when a background picture has loaded, so that the preview draws it. */
let onPictureLoaded: () => void = () => {};

const scaled = (area: { x: number; y: number; width: number; height: number }, by: number) => ({ x: area.x * by, y: area.y * by, width: area.width * by, height: area.height * by });

/** How long before a cut the picture starts being kept for the move over it, in seconds. */
const HOLD_BEFORE = 0.5;

/**
 * The move at a cut, on the picture just drawn (`export/cuts.rs` draws the same on the video): the picture before the cut, kept from the last frame drawn
 * before it, shows through the new one (the dissolve) or stays while the new one slides up over it inside `area` (the slide); the dip is black. Between
 * cuts the picture is kept for the next one. A cut that was jumped to (the slider, a pause) has no picture kept and is drawn hard.
 */
function drawCutMove(ctx: CanvasRenderingContext2D, canvas: HTMLCanvasElement, move: ReturnType<typeof cutMoveAt>, player: { heldFor: number | null }, next: number | undefined, t: number, area: { x: number; y: number; width: number; height: number }) {
  const held = shrunk(canvas.width, canvas.height, 2);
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
    const fresh = shrunk(canvas.width, canvas.height, 3);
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
/** A small canvas to draw on, kept between frames (`slot` tells the two apart). */
function shrunk(width: number, height: number, slot = 0): HTMLCanvasElement {
  const canvas = (scratch[slot] ??= document.createElement("canvas"));
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  return canvas;
}
