import { forwardRef, memo, useEffect, useImperativeHandle, useMemo, useRef, useState } from "react";
import type { StudioLook } from "../../bridge/types";
import { clipSeconds, leadOfClip, leadSeconds, spanAt, type Behind, type Opening, type PreviewClip } from "../../lib/studio";
import type { Lead } from "@captions/played.ts";
import { FRAME, LOOKS, fadeUp, framePlan, blurSource, lookFilterOf, lookOf, motionAt, partLookFilters, STILL, motionTransform, moves, openingBoxes, cardShows, cutMoveAt, cutMoveOf, cutTimes, fadeOutAt, slideArea, type CutMove, type LookTable } from "../../lib/studioFrame";
import { Button } from "../../ui";
import { clockText } from "../../lib/instagram";
import type { Scene } from "@captions/scene.ts";
import { drawEndCard, loadCaptionFonts, loadLogo, sceneOf } from "./captionsKit";
import { drawCutMove, drawPicture, onPictureLoaded, scaled, VIGNETTES } from "./draw";
import { useSecondSound } from "./useSecondSound";

export interface PreviewHandle {
  /** Plays from this many seconds into the video as it is played, the best moment shown first counted in (what clicking a move does). */
  playFrom(seconds: number): void;
  /** What the keyboard does: play or pause, move by some seconds (negative for back), sound on or off. Each is a button on the preview too. */
  togglePlay(): void;
  pause(): void;
  step(seconds: number): void;
  toggleSound(): void;
  /** Plays with the sound on, the cleaned voice or the video's own (to be called from the person's click, which browsers ask before a sound). */
  listen(cleaned: boolean): void;
  /** Stays paused, at this many seconds into the video as it is played. */
  seek(seconds: number): void;
  /** Where the player is now, in the same seconds. */
  time(): number;
  /** Copies the picture as it is drawn now, without its look or its words, into `into` (a small picture of it); false when there is none yet. */
  still(into: HTMLCanvasElement): boolean;
}

/** B-roll or a logo over the picture, from `start` to `end` seconds of the source, as the export lays it (`crates/engine/src/export/overlays.rs`). */
export interface PreviewInsert {
  kind: "video" | "image";
  url: string;
  start: number;
  end: number;
  /** Where in the video it starts. */
  from?: number;
  fit?: "cover" | "contain";
  /** On the 1080-wide frame; the whole frame when left out. */
  rect?: { x: number; y: number; width: number; height: number };
  opacity?: number;
}

const NO_INSERTS: PreviewInsert[] = [];

/** One insert's element, hidden until the drawing loop finds its moment. */
function Insert({ one, n }: { one: PreviewInsert; n: number }) {
  const style = { ...(one.rect ? { left: one.rect.x, top: one.rect.y, width: one.rect.width, height: one.rect.height } : { left: 0, top: 0, width: FRAME.width, height: "100%" }), objectFit: one.fit ?? "cover", opacity: one.opacity ?? 1, visibility: "hidden" as const };
  return one.kind === "video" ? <video className="studio-insert" data-n={n} src={one.url} style={style} muted playsInline preload="auto" aria-hidden /> : <img className="studio-insert" data-n={n} src={one.url} style={style} alt="" />;
}

/** Shows the inserts of this moment of the source, and keeps each video at its place: playing with the clip, still when it is paused. */
function placeInserts(frame: HTMLElement | null, inserts: PreviewInsert[], source: number | null, playing: boolean) {
  for (const element of frame?.querySelectorAll<HTMLElement>(".studio-insert") ?? []) {
    const one = inserts[Number(element.dataset.n)];
    const on = !!one && source !== null && source >= one.start && source < one.end;
    const visibility = on ? "visible" : "hidden";
    if (element.style.visibility !== visibility) element.style.visibility = visibility;
    if (!(element instanceof HTMLVideoElement)) continue;
    if (!on || !playing) {
      if (!element.paused) element.pause();
    } else if (element.paused) void element.play()?.catch(() => {});
    if (on) {
      const at = (one.from ?? 0) + (source - one.start);
      if (Math.abs(element.currentTime - at) > (playing ? 0.3 : 0.04)) element.currentTime = at;
    }
  }
}

/** A row of the matrix that turns a pixel into twice its luma (Rec. 709) in each colour. */
const LIGHTNESS = "0.4252 1.4304 0.1444";

/** The SVG that makes each colour look (hidden; the picture refers to it), with the one of this clip's part strength when it has one. */
const LookFilters = memo(function LookFilters({ parts }: { parts: [string, LookTable][] }) {
  return (
    <svg width="0" height="0" aria-hidden style={{ position: "absolute" }}>
      {[...Object.entries(LOOKS), ...parts].map(([name, look]) => {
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
  /** The video as it is played: the lead, then the clip, without the card. */
  seconds: number;
  /** The best moment that plays before the clip (seconds of the whole video), or null when the clip plays from its beginning. */
  lead: Lead | null;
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
  /** B-roll and the logo over the picture. */
  inserts: PreviewInsert[];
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
export const StudioPreview = forwardRef<PreviewHandle, { look: StudioLook; clip: PreviewClip; videoUrl: string | null; preparing?: boolean; frameHeight: number; behind: Behind | null; logoUrl?: string | null; /** Waits for Play instead of starting at once. */ startPaused?: boolean; /** Told where the player is each time it draws. */ onTime?: (seconds: number) => void; /** Another sound for the video's own times (the cleaned voice), heard in place of the video's while `on`. */ voice?: { url: string; on: boolean } | null; /** B-roll and the logo laid over the picture (the editor). */ inserts?: PreviewInsert[]; /** Told which motion moments (places in the clip's `motion`) have no room to be drawn in. */ onCrowded?: (places: number[]) => void }>(function StudioPreview({ look, clip, videoUrl: address, preparing, frameHeight, behind, logoUrl, startPaused, onTime, voice, inserts = NO_INSERTS, onCrowded }, handle) {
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
  const second = useRef<HTMLAudioElement>(null);
  /** The other sound that could not be played: the video's own is heard instead. */
  const [silent, setSilent] = useState<string | null>(null);
  const slider = useRef<HTMLInputElement>(null);
  const [playing, setPlaying] = useState(!startPaused);
  const tell = useRef(onTime);
  tell.current = onTime;
  const [sound, setSound] = useState(false);
  const [width, setWidth] = useState(320);
  const [fontsReady, setFontsReady] = useState(false);

  const stageWidth = useRef(width);
  stageWidth.current = width;

  // The best moment first, when the clip opens with it: the player shows it, then the clip from its own first frame.
  const lead = useMemo(() => leadOfClip(clip), [clip.kept, clip.recipe?.best_first, clip.best_moment]);
  const seconds = useMemo(() => leadSeconds(lead) + clipSeconds(clip.kept), [clip.kept, lead]);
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
  /** The same picture for the drawing loop, which also puts it on a card the clip ends on. */
  const logoArt = useRef(logo);
  logoArt.current = logo;
  // Made once the fonts and sticker pictures are loaded: a scene lays its text out the first time it draws it, and keeps that.
  const { scene, problem } = useMemo(() => (fontsReady ? sceneOf(clip as never, logo) : { scene: null, problem: null }), [clip, logo, fontsReady]);
  const crowded = useRef(onCrowded);
  crowded.current = onCrowded;
  useEffect(() => {
    if (scene) crowded.current?.(scene.crowded);
  }, [scene]);
  const blurPieces = useMemo(() => blurSource(clip.video, frameHeight), [clip.video, frameHeight]);
  const badges = useMemo(() => scene?.shown.filter((one) => one.kind === "badge").map((one) => one.start) ?? [], [scene]);
  const cutMove = cutMoveOf(clip);
  // (The cuts are told in the clip's seconds; in the video they come after the lead, and the join of the lead and the clip is no cut.)
  const lookParts = useMemo(() => partLookFilters(clip), [clip]);
  const cuts = useMemo(() => (cutMove ? cutTimes(clip).map((at) => at + leadSeconds(lead)) : []), [cutMove, clip, lead]);

  // Where the player is, kept out of React state: it changes every frame. `dirty`: the picture must be drawn again whether or not the video has a new frame;
  // `frames` and `painted`: the video frames put up so far, and the count the picture was last drawn at.
  // `inLead`: the best moment is what the player is showing (the video element is at the moment, not at the clip's start).
  // `span`: the kept part playing. The parts may be in another order than the source has them, so the video's own time does not say which comes next.
  const live = useRef({ playing: true, t: 0, span: 0, inLead: false, cardFrom: null as number | null, virtualFrom: 0, sinceKey: "", dirty: true, frames: 0, painted: -1, unframed: false, heldFor: null as number | null });
  const given: Latest = { clip, scene, seconds, lead, cardSeconds, card, cutMove, cuts, fps: look.fps ?? 30, sourceStart, hasVideo: !!videoUrl, frameHeight, behind, blurPieces, badges, ticker: clip.recipe?.template?.kind === "news", inserts };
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

  /** Puts the player at a moment of the video as it is played (the lead first, when there is one). */
  function seekTo(t: number) {
    const { clip: now, lead: first, sourceStart: start, hasVideo } = latest.current;
    const at = Math.max(0, Math.min(t, latest.current.seconds - 0.01));
    live.current.t = at;
    const clipAt = at - leadSeconds(first);
    const inClip = spanAt(now.kept, Math.max(0, clipAt));
    live.current.span = inClip.index;
    live.current.inLead = !!first && at < leadSeconds(first);
    live.current.cardFrom = null;
    live.current.virtualFrom = performance.now() - at * 1000;
    const element = video.current;
    if (element && hasVideo) element.currentTime = Math.max(0, (live.current.inLead ? first!.start + at : inClip.source) - start);
    driver.current.request();
  }

  const voiceUrl = videoUrl && voice && voice.url !== silent ? voice.url : null;
  const cleanedHeard = !!voiceUrl && !!voice?.on;
  /** Which of the two is heard, set at once: a browser lets a sound start only from the person's click. */
  function hear(on: boolean, cleaned: boolean) {
    const other = voiceUrl ? second.current : null;
    if (video.current) video.current.muted = !on || (cleaned && !!other);
    if (!other) return;
    other.muted = !on || !cleaned;
    if (on && cleaned && live.current.playing) void other.play()?.catch(() => {});
  }
  function turnSound(on: boolean, cleaned = cleanedHeard) {
    hear(on, cleaned);
    setSound(on);
  }

  useImperativeHandle(handle, () => ({
    playFrom(t) {
      seekTo(t);
      setPlaying(true);
      if (video.current && latest.current.hasVideo) void video.current.play().catch(() => {});
    },
    togglePlay: () => setPlaying((on) => !on),
    pause: () => setPlaying(false),
    step: (seconds) => seekTo(live.current.t + seconds),
    toggleSound: () => latest.current.hasVideo && turnSound(!sound),
    listen(cleaned) {
      if (!latest.current.hasVideo) return;
      live.current.playing = true;
      turnSound(true, cleaned);
      setPlaying(true);
      void video.current?.play().catch(() => {});
    },
    seek: (seconds) => seekTo(seconds),
    time: () => live.current.t,
    still(into) {
      const from = picture.current;
      const context = into.getContext("2d");
      if (!from?.width || !context || (latest.current.hasVideo && (video.current?.readyState ?? 0) < 2)) return false;
      context.drawImage(from, 0, 0, into.width, into.height);
      return true;
    },
  }));

  // Play and pause.
  useEffect(() => {
    const element = video.current;
    // With no video the clock is the player's own: it goes on from where it stopped, not from where it would be by now.
    if (playing) live.current.virtualFrom = performance.now() - live.current.t * 1000;
    if (element && videoUrl) {
      if (playing) void element.play().catch(() => {});
      else element.pause();
    }
    driver.current.request();
  }, [playing, videoUrl]);
  useEffect(() => {
    hear(sound, cleanedHeard);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sound, cleanedHeard, voiceUrl, videoUrl]);
  useSecondSound(video, second, voiceUrl);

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
      const { clip: now, scene: current, seconds: length, lead: first, cardSeconds: tail, card: ending, cutMove: cutKind, cuts: cutList, fps, sourceStart: start, hasVideo, frameHeight: high, behind: back, blurPieces: blurred, badges: slides, ticker } = latest.current;
      const element = video.current;
      const kept = now.kept;

      // Where the video is: the best moment when there is one, then the clip (the video's own time, skipping what was cut), then the end card, then round again.
      if (player.cardFrom !== null) {
        if ((nowMs - player.cardFrom) / 1000 >= tail) {
          player.cardFrom = null;
          seekTo(0);
        }
      } else if (hasVideo && element && element.readyState >= 2) {
        const source = element.currentTime + start;
        if (player.inLead && !first) {
          // The style no longer opens with the best moment (it was chosen away while this played): on to the clip's first frame.
          player.inLead = false;
          element.currentTime = kept[0]!.start - start;
          player.t = 0;
          player.span = 0;
        } else if (player.inLead && first) {
          // The best moment plays from the video, as far as its end; then the clip starts from its own first frame (a plain cut).
          if (player.playing && source >= first.end) {
            player.inLead = false;
            element.currentTime = kept[0]!.start - start;
            player.t = leadSeconds(first);
            player.span = 0;
          } else player.t = Math.min(leadSeconds(first), Math.max(0, source - first.start));
        } else {
          const inside = (index: number) => !!kept[index] && source >= kept[index]!.start - 0.04 && source < kept[index]!.end;
          if (!kept[player.span]) player.span = 0;
          const here = kept[player.span]!;
          // Run off the end of the part playing: on to the one that follows in the video, which may be anywhere in the source.
          const finished = source >= here.end || (element.ended && source >= here.end - 0.25);
          if (player.playing && finished && !element.seeking) {
            const next = kept[player.span + 1];
            if (next) {
              player.span += 1;
              // (One that carries straight on in the source is not sought: the video is already there.)
              if (!inside(player.span)) {
                const ended = element.ended;
                element.currentTime = next.start - start;
                if (ended) void element.play().catch(() => {});
              }
            } else if (tail > 0) player.cardFrom = nowMs;
            else seekTo(0);
          } else if (!inside(player.span)) {
            const found = kept.findIndex((_, index) => inside(index));
            if (found >= 0) player.span = found;
            else if (source < here.start || (player.playing && !finished)) element.currentTime = here.start - start;
          }
          const span = kept[player.span]!;
          const before = kept.slice(0, player.span).reduce((sum, one) => sum + one.end - one.start, 0);
          player.t = Math.min(length, leadSeconds(first) + before + Math.max(0, Math.min(element.currentTime + start, span.end) - span.start));
        }
      } else if (!hasVideo && player.playing) {
        player.t = (nowMs - player.virtualFrom) / 1000;
        if (player.t >= length) {
          if (tail > 0) player.cardFrom = nowMs;
          else seekTo(0);
        }
      }
      const t = player.cardFrom !== null ? length : Math.min(player.t, length);
      // The moment of the source on screen, by the part playing: at a join the clip's clock alone could mean either side.
      const clipAt = t - leadSeconds(first);
      if (!hasVideo) player.span = spanAt(kept, Math.max(0, clipAt)).index;
      const playingPart = kept[player.span] ?? kept[0]!;
      const inPart = clipAt - kept.slice(0, player.span).reduce((sum, one) => sum + one.end - one.start, 0);
      const source = first && clipAt < 0 ? first.start + Math.max(0, t) : playingPart.start + Math.max(0, Math.min(inPart, playingPart.end - playingPart.start));
      tell.current?.(t);
      // (None on the card after the clip.)
      placeInserts(frame.current, latest.current.inserts, player.cardFrom !== null ? null : source, player.playing);
      if (slider.current) {
        if (document.activeElement !== slider.current) slider.current.value = String(Math.round((t / length) * SLIDER_STEPS));
        // A reader of the screen says the time, not a step of the slider.
        const said = `${clockText(t)} of ${clockText(length)}`;
        if (written.said !== said) slider.current.setAttribute("aria-valuetext", (written.said = said));
      }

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
        if (current) drawEndCard(oc as never, now as never, current.style, logoArt.current);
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
      // (The best moment is shown with the look and the bar of the video, and none of the clip's moves: a zoom or a shake happens once, in the clip.)
      const motion = first && t < leadSeconds(first) ? { ...STILL, about: plan.focus ?? STILL.about } : motionAt(now, source, plan.focus);
      // The vertical open takes seconds to uncover the picture and would hide the best moment: it is left out when the moment plays first (the engine does the same).
      const asked = now.recipe?.opening as Opening | undefined;
      const opening = first && asked?.kind === "vertical_open" ? undefined : asked;
      const opens = !!opening && t < (opening.lead ?? 0.033) + opening.seconds;
      const moving = moves(motion) || motion.flash > 0;
      // The picture is drawn again when the video has a new frame, when something changed, or while it moves by itself; the captions only when they change.
      if (player.dirty || player.frames !== player.painted || opens || moving || player.unframed || (!hasVideo && player.playing)) {
        player.dirty = false;
        player.painted = player.frames;
        drawPicture(ctx, scale, high, back, element && hasVideo && element.readyState >= 2 ? { image: element, width: element.videoWidth } : null, plan, now, blurred, opening ? openingBoxes(opening, plan.area ?? { x: 0, y: 0, width: FRAME.width, height: high }, t, high) : []);
        if (cutKind) drawCutMove(ctx, canvas, cutting, player, cutList.find((cut) => cut > t), t, scaled(slideArea(now, high), scale));
        // (A look may be on a stretch of the clip only.)
        const name = lookOf(now, source);
        put("filter", canvas, "filter", name ? `url(#studio-look-${lookFilterOf(now, source)!.id})` : "");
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
      return player.playing && (!hasVideo || !VIDEO_FRAMES || player.unframed || opens || moving || ticker || slides.some((from) => t >= from - 0.05 && t < from + BADGE_SLIDE));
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
    const forget = onPictureLoaded(() => driver.current.request());
    driver.current.request();
    return () => {
      cancelAnimationFrame(frameRequest);
      window.clearTimeout(fallback);
      driver.current = IDLE;
      forget();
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

  // A web view may tell of no frames for a video it does not show (Safari's engine, now and then). When the video's clock goes on in silence, the picture is
  // drawn at every animation frame instead.
  useEffect(() => {
    const element = video.current;
    if (!element || !videoUrl || !VIDEO_FRAMES || !playing) return;
    const player = live.current;
    let [frames, at] = [player.frames, element.currentTime];
    const timer = window.setInterval(() => {
      player.unframed = player.frames === frames && element.currentTime !== at;
      [frames, at] = [player.frames, element.currentTime];
      if (player.unframed) driver.current.request();
    }, 250);
    return () => {
      window.clearInterval(timer);
      player.unframed = false;
    };
  }, [playing, videoUrl]);

  // Drawn again when what it is drawn from changes: the clip (the choice), the captions, the fonts, the room, the size.
  useEffect(() => {
    live.current.sinceKey = "";
    driver.current.request();
  }, [clip, scene, fontsReady, behind, frameHeight, blurPieces, width, look.clip.id, inserts]);
  // A new clip starts from its beginning.
  useEffect(() => {
    seekTo(0);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [look.clip.id, videoUrl]);

  const changed = () => driver.current.request();
  return (
    <div className="studio-preview">
      <LookFilters parts={lookParts} />
      <div className="studio-stage" ref={stage} style={{ aspectRatio: `${FRAME.width} / ${frameHeight}` }}>
        <div className="studio-frame" ref={frame} style={{ height: frameHeight, transform: `scale(${width / FRAME.width})` }}>
          <canvas ref={picture} className="studio-picture" aria-label="The clip with the style you chose" role="img" />
          <div ref={tickerBox} className="studio-ticker" style={{ display: "none" }}>
            <canvas ref={tickerStrip} aria-hidden />
          </div>
          <div ref={vignette} className="studio-vignette" />
          <div ref={flash} className="studio-flash" />
          {inserts.map((one, n) => (one.kind === "video" ? <Insert key={`${one.url} ${one.start}`} one={one} n={n} /> : null))}
          <canvas ref={overlay} className="studio-captions" aria-hidden />
          {inserts.map((one, n) => (one.kind === "image" ? <Insert key={`${one.url} ${one.start}`} one={one} n={n} /> : null))}
        </div>
        {!videoUrl ? <p className="studio-nopicture">{preparing ? "Getting the preview ready…" : broken ? "The window could not play this video, so the picture is drawn plain here. The finished clip is not affected." : look.picture ? "The preview of this video could not be made, so the picture is drawn plain here. The finished clip is not affected." : (look.picture_missing ?? "The picture of this video is not on the server.")}</p> : null}
        {problem ? <p className="studio-nopicture studio-nocaptions">{problem}</p> : null}
      </div>
      {videoUrl ? <video ref={video} className="studio-source" src={videoUrl} playsInline muted preload="auto" aria-hidden onError={() => setBroken(true)} onSeeked={changed} onLoadedData={changed} onEnded={changed} /> : null}
      {voiceUrl ? <audio ref={second} src={voiceUrl} muted preload="auto" aria-hidden onError={() => setSilent(voiceUrl)} /> : null}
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
        <Button aria-pressed={sound} onClick={() => turnSound(!sound)} disabled={!videoUrl}>
          {sound ? "Sound on" : "Sound off"}
        </Button>
      </div>
    </div>
  );
});
