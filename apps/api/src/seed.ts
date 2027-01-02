// A clip as the engine wrote it (`clips/<n>.json`, a `ClipFile`) turned into the editor's document: the other direction
// of `toClipFile` (packages/editdoc). What the document cannot say (patched logos, blurred parts, a post card...) stays
// in the clip file, which the render step reads beside the lowered one (docs/phase2-editing.md).
//
// The file is the engine's, but nothing of it is trusted: what comes out is only used once `parseEditDoc` has passed it.
import { ANIMATIONS, MOST_CUTS, parseEditDoc, PLACES, SHORTEST_CUT, SHORTEST_SEGMENT, type EditDoc } from "../../../packages/editdoc/src/index.ts";

/** What was measured of the source video (`video.json`, written by the engine's fetch step). */
export interface Measured {
  duration: number;
  width: number;
  height: number;
  fps: number;
}

type Bag = Record<string, unknown>;

const bag = (value: unknown): Bag => (typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Bag) : {});
const list = (value: unknown): Bag[] => (Array.isArray(value) ? value.map(bag) : []);
const num = (value: unknown): number | undefined => (typeof value === "number" && Number.isFinite(value) ? value : undefined);
const line = (value: unknown, most: number): string =>
  typeof value === "string" ? [...value.replace(/[\p{Cc}\u2028\u2029]+/gu, " ")].slice(0, most).join("").trim() : "";

/** `from`'s fields named in `keys`, those that are there. */
const pick = (from: unknown, keys: string[]): Bag => Object.fromEntries(keys.filter((key) => bag(from)[key] !== undefined && bag(from)[key] !== null).map((key) => [key, bag(from)[key]]));
const byNumber = <T>(prefix: string, items: T[]): Record<string, T> => Object.fromEntries(items.map((item, index) => [`${prefix}${index + 1}`, item]));

/** Where the faces are on a frame `height` tall, cut back to it (the engine's `tighten/doc.rs` does the same). */
const facesOn = (value: unknown, height: number) =>
  list(value)
    .flatMap((face) => {
      const [x, y, wide, tall] = [face.x, face.y, face.width, face.height].map(num);
      if (x === undefined || y === undefined || wide === undefined || tall === undefined) return [];
      const [left, top] = [Math.max(0, Math.round(x)), Math.max(0, Math.round(y))];
      const [width, high] = [Math.min(1080, Math.round(x + wide)) - left, Math.min(height, Math.round(y + tall)) - top];
      return width > 0 && high > 0 ? [{ x: left, y: top, width, height: high }] : [];
    })
    .slice(0, 8);

/** The document of one clip; null when the clip cannot be made into one. */
export function fromClipFile(value: unknown, id: string, video: Measured): EditDoc | null {
  const clip = bag(value);
  const recipe = bag(clip.recipe);
  const height = recipe.size === "1:1" ? 1080 : recipe.size === "4:5" ? 1350 : recipe.size === "16:9" ? 608 : 1920;
  const move = ["dissolve", "slide", "dip", "leak"].includes(recipe.cuts as string) ? (recipe.cuts as string) : undefined;

  // (`at`: which of the file's parts, by which its cuts are counted.)
  const parts = list(clip.kept).flatMap((part, at) => {
    const from = num(part.start);
    const to = num(part.end);
    if (from === undefined || to === undefined) return [];
    const out = Math.min(to, video.duration);
    return out - from >= SHORTEST_SEGMENT ? [{ at, segment: { asset: "main", in: from, out } }] : [];
  });
  const kept = parts.map((part) => part.segment);
  if (!kept.length) return null;
  // What the clip's making took out between one part and the next, so that the editor can bring any of it back. Only a
  // record (the video is what the segments say), and one taken at every strength. Where the next part lies earlier in the
  // video, or another plays from in between, nothing was cut.
  const why = list(clip.cuts);
  const cuts = parts.slice(1).flatMap((next, index) => {
    const { at, segment } = parts[index]!;
    const [from, to] = [segment.out, next.segment.in];
    if (to - from < SHORTEST_CUT || kept.some((other) => other.in < to && other.out > from)) return [];
    const reason = why[at]?.reason;
    return [{ in: from, out: to, reason: reason === "filler" || reason === "pause" ? reason : "hand" }];
  });
  const segments = byNumber("s", kept.map((part, index) => (index && move ? { ...part, transition: { kind: move } } : part)));
  const first = Math.min(...kept.map((part) => part.in));
  const last = Math.max(...kept.map((part) => part.out));

  const starts = new Set<number>();
  const framing = list(clip.parts).flatMap((part) => {
    const at = num(part.start);
    if (at === undefined || at > video.duration || starts.has(at)) return [];
    starts.add(at);
    const speaker = line(part.speaker, 40);
    // What is drawn beside a speaker keeps off the faces, in the preview as in the export.
    const faces = facesOn(part.faces, height);
    return [{ asset: "main", at: Math.max(0, at), layout: part.layout, ...(Object.keys(bag(part.crop)).length ? { crop: part.crop } : {}), ...(speaker ? { speaker } : {}), ...(faces.length ? { faces } : {}) }];
  });
  const layouts = Object.fromEntries(
    Object.entries(bag(clip.layout_settings)).map(([name, settings]) => [name, pick(settings, ["placement", "safe_zones", "corners", "measures", "enlargement"])]),
  );
  // A layout with nothing planned for it has no entry in a clip file; the document wants every one it names.
  for (const part of framing) if (typeof part.layout === "string") layouts[part.layout] ??= {};

  const said = list(clip.words).flatMap((word) => {
    const s = num(word.start);
    const e = num(word.end);
    const text = line(word.text, 100);
    if (s === undefined || e === undefined || !text || s > video.duration) return [];
    const fix = bag(word.fix);
    const show = fix.change === "text" ? line(fix.text, 100) : "";
    return [{ s: Math.max(0, s), e: Math.max(s, e), text, ...(show ? { show } : {}), ...(fix.change === "removed" ? { hidden: true } : {}) }];
  });

  const captions = bag(clip.captions);
  const style = typeof captions.style === "string" && /^[a-z0-9_]{1,40}$/.test(captions.style) ? captions.style : "bold";
  const drawn = bag(recipe.captions);
  const hook = bag(clip.hook);
  const lines = (Array.isArray(hook.lines) ? hook.lines : []).map((text) => line(text, 120)).filter(Boolean).slice(0, 6);
  const titled = lines.join(" ").split(/\s+/).filter(Boolean).length;
  const highlight = [...new Set((Array.isArray(hook.highlight) ? hook.highlight : []).filter((n): n is number => Number.isInteger(n) && n >= 0 && n < titled))].slice(0, 100);
  const short = line(hook.short, 60);

  // The best moment picking named, so that the editor can offer to open with it.
  const moment = bag(clip.best_moment);
  const [from, to] = [num(moment.start), num(moment.end)];
  const opening = from !== undefined && to !== undefined && from >= 0 && to > from && to - from <= 20 && from <= video.duration ? { start: from, end: to, ...(recipe.best_first === true ? { first: true } : {}) } : undefined;

  const ending = bag(recipe.ending);
  const card = pick(ending.card, ["seconds", "text", "colour"]);
  const logo = pick(ending.logo, ["text", "place"]);
  const kindest: Bag = {
    ...pick(ending, ["fade_out", "audio_fade"]),
    ...(card.seconds !== undefined ? { card } : {}),
    ...(ending.follow ? { follow: pick(ending.follow, ["text", "seconds"]) } : {}),
    // A picture for a logo is a file of the machine it was made on; a document holds no paths.
    ...(logo.text ? { logo } : {}),
  };

  const heard = bag(clip.voice);
  const voice: Bag = {
    ...(["light", "strong"].includes(heard.clean as string) ? { clean: heard.clean } : {}),
    ...(heard.level === true ? { level: true } : {}),
  };

  const doc: Bag = {
    format: "clipkit.edit",
    version: 1,
    id,
    rev: 0,
    canvas: { width: 1080, height, fps: Math.min(60, Math.max(1, video.fps)) },
    assets: { main: { kind: "video", width: video.width, height: video.height, duration: video.duration, fps: Math.min(240, Math.max(1, video.fps)) } },
    video: { order: Object.keys(segments), segments },
    framing: byNumber("f", framing),
    layouts,
    captions: {
      style,
      keywords: (Array.isArray(captions.keywords) ? captions.keywords : []).map((word) => line(word, 60)).filter(Boolean).slice(0, 100),
      words: byNumber("w", said),
      ...(drawn.off === true ? { off: true } : {}),
      ...(ANIMATIONS.includes(drawn.anim as string) ? { anim: drawn.anim } : {}),
      ...(PLACES.includes(drawn.place as string) ? { place: drawn.place } : {}),
      ...(["show", "star", "star_mute", "star_bleep"].includes(captions.swears as string) ? { swears: captions.swears } : {}),
    },
    ...(lines.length && bag(recipe.title).mode !== "off" ? { title: { lines, highlight, ...(short ? { short } : {}) } } : {}),
    ...(Object.keys(kindest).length ? { ending: kindest } : {}),
    ...(opening ? { opening } : {}),
    ...(cuts.length ? { cuts: byNumber("c", cuts.slice(0, MOST_CUTS)) } : {}),
    ...(Object.keys(voice).length ? { audio: { voice } } : {}),
  };

  // Close-ups are steps on the source's clock: each holds until the next.
  const steps = list(clip.zooms)
    .flatMap((step) => (num(step.at) === undefined || num(step.zoom) === undefined ? [] : [{ at: Math.max(0, step.at as number), zoom: step.zoom as number }]))
    .sort((a, b) => a.at - b.at);
  const zooms = steps.flatMap((step, index) => {
    const end = steps[index + 1]?.at ?? last;
    const from = Math.max(step.at, first);
    return step.zoom > 1 && end > from ? [{ from: { src: from }, to: { src: end }, keys: [{ at: 0, scale: Math.min(4, step.zoom) }] }] : [];
  });
  const effects = list(clip.effects).flatMap((effect) => {
    const from = num(effect.start);
    const to = num(effect.end);
    if (from === undefined || to === undefined || to <= from) return [];
    return [{ kind: effect.kind, from: { src: Math.max(0, from) }, to: { src: to }, ...pick(effect, ["strength", "params"]) }];
  });
  const sounds = bag(clip.sounds);
  const sfx = (sounds.on === true ? list(sounds.cues) : []).flatMap((cue) =>
    num(cue.at) === undefined ? [] : [{ name: cue.name, at: { src: Math.max(0, cue.at as number) }, ...pick(cue, ["volume"]) }],
  );
  const extras: Bag = {
    ...(zooms.length ? { zooms: byNumber("z", zooms) } : {}),
    ...(effects.length ? { effects: byNumber("e", effects) } : {}),
    ...(sfx.length ? { audio: { ...bag(doc.audio), sfx: byNumber("x", sfx) } } : {}),
  };

  // (Parts may play in any order: a clip can open with a later moment.) Should something extra not fit, the words, the
  // cut and the framing are still worth editing.
  for (const made of [{ ...doc, ...extras }, doc]) {
    const parsed = parseEditDoc(made, { reorder: true });
    if (parsed.ok) return parsed.doc;
  }
  return null;
}
