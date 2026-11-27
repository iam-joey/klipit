// What the Style Studio screen knows about a choice, all of it read from the list (`catalog.json`, through the bridge): which options can be
// picked, which extra inputs a choice needs, what layout it means, what clip file it would make (for the preview), and, the other way round,
// which choice a clip already has. Nothing here is written for one option: an option the list switches on starts working by itself.

import type { ReadyMadeStyle, StudioLook, StudioPlan, StyleCatalog, StyleChoice, StyleGroup, StyleGroupId, StyleKind, StyleNumber, StyleOption, StyleSection } from "../bridge/types";

/** The longest second line under the headline and the longest handle (the engine refuses more; these stop the typing there). */
export const SUB_LINE_LONGEST = 60;
export const HANDLE_LONGEST = 30;

/** What an option says it does in the engine (`Mapping` in crates/engine/src/studio/catalog.rs). */
export interface Mapping {
  layout?: string;
  layout_with_blur?: string;
  background?: string;
  caption_style?: string;
  caption_anim?: string;
  caption_place?: string;
  title?: { mode: string; text?: string };
  look?: string;
  opening?: string;
  effect?: { kind: string; from?: number; to?: number; strength?: number; params?: Record<string, unknown> };
  end_card?: { seconds: number; fade_in: number };
  music?: { family?: string; level?: number };
  clear_music?: boolean;
}

export interface Opening {
  kind: string;
  seconds: number;
  start_height?: number;
  start_width?: number;
  lead?: number;
  ease?: string;
}

export const mappingOf = (option: StyleOption | undefined): Mapping | undefined => option?.maps_to as Mapping | undefined;

export const groupsOf = (catalog: StyleCatalog): StyleGroup[] => catalog.sections.flatMap((section) => section.groups);

const optionIn = (group: StyleGroup, id: string | null | undefined) => group.options.find((option) => option.id === id);

/** The options of a group that exist for this kind of video (the others are not for it, and are not shown at all). */
export const optionsFor = (group: StyleGroup, kind: StyleKind): StyleOption[] => group.options.filter((option) => option.applies.includes(kind));

/** Whether an option can be picked: the engine draws it today, and it is for this kind of video. */
export const isPickable = (option: StyleOption, kind: StyleKind): boolean => option.status === "ready" && option.applies.includes(kind);

/** The sections that have something to show for this kind of video. */
export const sectionsFor = (catalog: StyleCatalog, kind: StyleKind): StyleSection[] =>
  catalog.sections.filter((section) => section.groups.some((group) => optionsFor(group, kind).length > 0));

/** Whether the list lets the studio be used for this kind of video (gaming is not open). */
export const kindIsOpen = (catalog: StyleCatalog, kind: StyleKind): boolean => catalog.kinds.find((known) => known.id === kind)?.enabled === true;

/** The choice a new video of the kind gets when nothing else is chosen, with the music's numbers at their usual. */
export function defaultChoice(catalog: StyleCatalog, kind: StyleKind = "podcast"): StyleChoice {
  const choice = { ...catalog.defaults[kind], musicVolume: 0, musicPeak: 0, musicRise: 0, handle: null, subLine: null } as unknown as StyleChoice;
  for (const section of catalog.sections) for (const spec of section.numbers ?? []) choice[numberField(spec)] = spec.default;
  return choice;
}

const numberField = (spec: Pick<StyleNumber, "id">) => (({ volume: "musicVolume", peak: "musicPeak", rise: "musicRise" }) as const)[spec.id];

/** A ready-made style: the kind's defaults with the style's choices over them. The person's own handle and second line stay. */
export function choiceOfStyle(catalog: StyleCatalog, style: ReadyMadeStyle, keep: Pick<StyleChoice, "handle" | "subLine">): StyleChoice {
  return { ...defaultChoice(catalog, style.kind), ...style.set, handle: keep.handle, subLine: keep.subLine } as StyleChoice;
}

/** Whether every option of a ready-made style can be picked today (the list works this out as `status`; this is the same, for a style as edited). */
export const styleIsReady = (style: ReadyMadeStyle): boolean => style.status === "ready";

/** The ready-made style whose choices the choice is, if it is one (the options only; the music's numbers and typed lines are the person's own). */
export function styleOfChoice(catalog: StyleCatalog, choice: StyleChoice, styles: ReadyMadeStyle[]): ReadyMadeStyle | null {
  const groups = groupsOf(catalog);
  return (
    styles.find((style) => {
      const wanted = { ...catalog.defaults[style.kind], ...style.set };
      return groups.every((group) => choice[group.id] === wanted[group.id]);
    }) ?? null
  );
}

/** The mapping of each option the choice has, in the order of the list. */
export function mappingsOf(catalog: StyleCatalog, choice: StyleChoice): Mapping[] {
  return groupsOf(catalog).flatMap((group) => {
    const mapping = mappingOf(optionIn(group, choice[group.id]));
    return mapping ? [mapping] : [];
  });
}

/** The layout the choice means: the frame's layout, or the one for a blurred background when the choice blurs it (as `StyleChoice::build` does). */
export function layoutOf(catalog: StyleCatalog, choice: StyleChoice): string | null {
  const mappings = mappingsOf(catalog, choice);
  const blur = mappings.some((mapping) => mapping.background === "blur");
  for (const mapping of mappings) {
    const layout = blur ? (mapping.layout_with_blur ?? mapping.layout) : mapping.layout;
    if (layout) return layout;
  }
  return null;
}

/** The extra things a choice needs typed, from what its options say: the headline's second line and the handle. */
export function extrasOf(catalog: StyleCatalog, choice: StyleChoice): { subLine: boolean; handle: boolean } {
  const mappings = mappingsOf(catalog, choice);
  return { subLine: mappings.some((mapping) => mapping.title?.mode === "sub"), handle: mappings.some((mapping) => mapping.end_card !== undefined) };
}

/** The music's numbers of a section, each with whether the options chosen use it now. */
export function numbersOf(section: StyleSection, choice: StyleChoice): { spec: StyleNumber; used: boolean }[] {
  const chosen = section.groups.map((group) => choice[group.id]);
  return (section.numbers ?? []).map((spec) => ({ spec, used: spec.used_by.some((id) => chosen.includes(id)) }));
}

export const numberValue = (choice: StyleChoice, spec: Pick<StyleNumber, "id">): number => choice[numberField(spec)];

export function withNumber(choice: StyleChoice, spec: Pick<StyleNumber, "id">, value: number): StyleChoice {
  return { ...choice, [numberField(spec)]: value };
}

// ------------------------------------------------------------------------------------------------------------------- the preview's clip

type Recipe = { name: string; captions?: { anim?: string; place?: string }; title?: { mode: string; text?: string }; opening?: Opening; ending?: { card?: { seconds: number; text?: string; fade_in?: number } } };
type Effect = { kind: string; start: number; end: number; strength?: number; params?: Record<string, unknown>; source?: string };
export type PreviewClip = StudioLook["clip"] & { recipe?: Recipe; effects?: Effect[]; zooms: StudioPlan["zooms"]; layout_settings: StudioPlan["layout_settings"]; captions: { style: string; keywords: string[] } };

/** Seconds of the clip to seconds of the whole video, over the kept parts. */
export function toSource(kept: { start: number; end: number }[], clipSeconds: number): number {
  let left = Math.max(0, clipSeconds);
  for (const span of kept) {
    const length = span.end - span.start;
    if (left <= length) return span.start + left;
    left -= length;
  }
  return kept[kept.length - 1]!.end;
}

/** Seconds of the whole video to seconds of the clip (a moment that was cut out is where the cut closes). */
export function toClip(kept: { start: number; end: number }[], source: number): number {
  let at = 0;
  for (const span of kept) {
    if (source <= span.start) return at;
    if (source <= span.end) return at + source - span.start;
    at += span.end - span.start;
  }
  return at;
}

export const clipSeconds = (kept: { start: number; end: number }[]): number => kept.reduce((sum, span) => sum + span.end - span.start, 0);

/** The effects the choice puts on a clip (the colour look over all of it, and each option's own), as `recipes::effects_of` writes them. */
function effectsOf(mappings: Mapping[], kept: { start: number; end: number }[]): Effect[] {
  const made: Effect[] = [];
  const look = mappings.find((mapping) => mapping.look)?.look;
  if (look) made.push({ kind: "look", start: kept[0]!.start, end: kept[kept.length - 1]!.end, params: { name: look }, source: "auto" });
  for (const { effect } of mappings) {
    if (!effect) continue;
    const from = effect.from ?? 0;
    const to = effect.to ?? from + (USUAL_SECONDS[effect.kind] ?? clipSeconds(kept));
    made.push({ kind: effect.kind, start: toSource(kept, from), end: toSource(kept, Math.min(to, clipSeconds(kept))), strength: effect.strength, params: effect.params, source: "auto" });
  }
  return made;
}

/** How long an effect lasts when the list does not say (`EffectKind::usual_seconds`). */
const USUAL_SECONDS: Record<string, number> = { zoom: 1, push_in: 4, shake: 0.4, flash: 0.3, whip: 0.35, emphasis: 0.5, sticker: 1.4 };

/**
 * The clip as it would be once the choice is put on it, in the form the captions package reads: the layout's plan, the caption style, and the recipe
 * (how captions arrive and where they sit, the headline, the opening, the end card). What `Styler::put_on` and the planner write, without writing.
 * `plan` is null when the choice has no layout of its own (the clip keeps the one it has). The clip's own effects stay, except those the rules put there.
 */
export function previewClip(look: StudioLook, catalog: StyleCatalog, choice: StyleChoice, openings: Record<string, Opening>): { clip: PreviewClip; layout: string | null; plan: StudioPlan | null } {
  const layout = layoutOf(catalog, choice);
  const plan = layout ? (look.plans[layout] ?? null) : null;
  const mappings = mappingsOf(catalog, choice);
  const base = look.clip as PreviewClip;
  const title = mappings.find((mapping) => mapping.title)?.title;
  const card = mappings.find((mapping) => mapping.end_card)?.end_card;
  const opening = mappings.find((mapping) => mapping.opening)?.opening;
  const handle = choice.handle?.trim();
  const recipe: Recipe = {
    name: "studio",
    captions: { anim: mappings.find((mapping) => mapping.caption_anim)?.caption_anim, place: mappings.find((mapping) => mapping.caption_place)?.caption_place },
    ...(title ? { title: title.mode === "sub" ? { mode: "sub", text: choice.subLine?.trim() ?? "" } : { mode: title.mode } } : {}),
    ...(opening && openings[opening] ? { opening: openings[opening] } : {}),
    ...(card ? { ending: { card: { seconds: card.seconds, fade_in: card.fade_in, ...(handle ? { text: handle } : {}) } } } : {}),
  };
  const own = (base.effects ?? []).filter((effect) => effect.source !== "auto" && !(mappings.some((mapping) => mapping.look) && effect.kind === "look"));
  const clip: PreviewClip = {
    ...base,
    ...(plan ? { parts: plan.parts, zooms: plan.zooms, layout_settings: { ...base.layout_settings, ...plan.layout_settings } } : {}),
    captions: { ...base.captions, style: mappings.find((mapping) => mapping.caption_style)?.caption_style ?? base.captions.style },
    effects: [...own, ...effectsOf(mappings, base.kept)],
    recipe,
  };
  return { clip, layout, plan };
}

// ------------------------------------------------------------------------------------------------------------------- what a clip has now

/**
 * The choice a clip has now, as far as it can be told from the clip file: for each group, the option whose settings the clip shows. A clip that was
 * never styled in the studio still has a recipe, a caption style, a layout and effects, so most groups are known; a group with nothing to go on gets
 * the option that does nothing, or the list's default. `ending` and `headline` take their text from the clip too.
 */
export function choiceOfClip(catalog: StyleCatalog, clip: StudioLook["clip"], openings: Record<string, Opening>, kind: StyleKind = "podcast"): StyleChoice {
  const choice = defaultChoice(catalog, kind);
  const file = clip as unknown as { recipe?: Recipe; captions?: { style?: string }; effects?: Effect[]; music?: unknown; parts: StudioPart[] };
  const recipe = file.recipe;
  const layouts = new Set(file.parts.map((part) => part.layout));
  const blurred = layouts.has("full_frame_on_blur") && [...layouts].every((layout) => layout === "full_frame_on_blur");
  const looks = new Set((file.effects ?? []).filter((effect) => effect.kind === "look").map((effect) => String(effect.params?.name ?? "")));
  const kinds = new Set((file.effects ?? []).map((effect) => effect.kind));
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

  /** Whether the clip shows what the mapping says (only the things the clip file records). Undefined: the mapping says nothing the file can answer. */
  const shows = (mapping: Mapping): boolean | undefined => {
    const checks: boolean[] = [];
    if (mapping.layout || mapping.layout_with_blur) {
      const plain = mapping.layout !== undefined && layouts.has(mapping.layout) && !blurred;
      checks.push(plain || (mapping.layout_with_blur !== undefined && layouts.has(mapping.layout_with_blur) && blurred));
    }
    if (mapping.background) checks.push((mapping.background === "blur") === blurred);
    if (mapping.caption_style) checks.push(file.captions?.style === mapping.caption_style);
    if (mapping.caption_anim) checks.push(recipe?.captions?.anim === mapping.caption_anim);
    if (mapping.caption_place) checks.push(recipe?.captions?.place === mapping.caption_place);
    if (mapping.title) checks.push(recipe?.title?.mode === mapping.title.mode);
    if (mapping.look) checks.push(looks.has(mapping.look));
    if (mapping.opening) checks.push(same(recipe?.opening, openings[mapping.opening]));
    if (mapping.effect) checks.push(kinds.has(mapping.effect.kind));
    if (mapping.end_card) checks.push(recipe?.ending?.card !== undefined);
    if (mapping.music || mapping.clear_music) checks.push(mapping.clear_music ? !file.music : !!file.music);
    return checks.length === 0 ? undefined : checks.every(Boolean);
  };

  for (const group of groupsOf(catalog)) {
    const options = optionsFor(group, kind).filter((option) => option.status === "ready");
    const matching = options.filter((option) => shows(mappingOf(option) ?? {}) === true);
    // Two matches: the one that says more (a blurred layout over a plain one).
    const best = matching.sort((a, b) => Object.keys(mappingOf(b) ?? {}).length - Object.keys(mappingOf(a) ?? {}).length)[0];
    const plain = options.find((option) => Object.keys(mappingOf(option) ?? {}).length === 0);
    const found = best ?? plain;
    if (found) choice[group.id as StyleGroupId] = found.id;
  }
  // The matching above cannot tell a centred frame from a wide one on a blurred background (one layout serves both): keep the list's own.
  if (blurred) choice.frame = catalog.defaults[kind].frame;
  const card = recipe?.ending?.card;
  if (card?.text) choice.handle = card.text;
  if (recipe?.title?.mode === "sub" && recipe.title.text) choice.subLine = recipe.title.text;
  return choice;
}

type StudioPart = StudioLook["clip"]["parts"][number];

/** The size of the frame the choice makes: 1080 wide and as tall as the size's ratio says ("9:16" is 1920, "1:1" 1080, "4:5" 1350). */
export function frameHeightOf(choice: StyleChoice): number {
  const ratio = /^(\d+):(\d+)$/.exec(choice.size);
  return ratio ? Math.round((1080 * Number(ratio[2])) / Number(ratio[1])) : 1920;
}

/** Where in the clip (seconds) to start playing when a move is clicked, so that the move is the first thing seen: an opening at the start, an emphasis a moment before it, an ending shortly before the end. */
export function moveStart(group: StyleGroupId, clip: Pick<PreviewClip, "kept" | "effects" | "recipe">): number {
  const seconds = clipSeconds(clip.kept);
  if (group === "opening") return 0;
  if (group === "ending") return Math.max(0, seconds - 1.5);
  const first = (clip.effects ?? []).filter((effect) => effect.source === "auto" && effect.kind !== "look").sort((a, b) => a.start - b.start)[0];
  return first ? Math.max(0, toClip(clip.kept, first.start) - 0.4) : 0;
}

/** The ready-made styles of a kind of video, and the tags they can be filtered by (in the order first met). */
export function stylesOfKind(catalog: StyleCatalog, kind: StyleKind): { styles: ReadyMadeStyle[]; tags: string[] } {
  const styles = catalog.styles.filter((style) => style.kind === kind);
  return { styles, tags: [...new Set(styles.flatMap((style) => style.tags))] };
}

/** The labels of the options chosen in some groups, for the line under the preview. */
export function summaryOf(catalog: StyleCatalog, choice: StyleChoice, groups: StyleGroupId[]): string {
  return groups
    .map((id) => catalog.sections.flatMap((section) => section.groups).find((group) => group.id === id)?.options.find((option) => option.id === choice[id])?.label)
    .filter(Boolean)
    .join(" · ");
}
