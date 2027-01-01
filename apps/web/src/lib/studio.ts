// What the Style Studio screen knows about a choice, all of it read from the list (`catalog.json`, through the bridge): which options can be
// picked, which extra inputs a choice needs, what layout it means, what clip file it would make (for the preview), and, the other way round,
// which choice a clip already has. Nothing here is written for one option: an option the list switches on starts working by itself.

import { heightOf, type MarkPlace, type Recipe as CaptionsRecipe, type RecipeCaptions, type RecipeTemplate, type RecipeTitle, type Shape } from "@captions/clipfile.ts";
import { leadOf, type Lead } from "@captions/played.ts";
import type { ReadyMadeStyle, StudioLook, StudioPlan, StyleBlocked, StyleCatalog, StyleChoice, StyleGroup, StyleGroupId, StyleKind, StyleLimits, StyleNumber, StyleOption, StylePick, StyleSection } from "../bridge/types";
import { musicEnabled } from "./flags";

/** How a background picture of the app's own is named until the screen has its file (`art:head`). */
export const ART = "art:";

/** What an option says it does in the engine (`Mapping` in crates/engine/src/studio/catalog.rs). */
export interface Mapping {
  layout?: string;
  layout_with_blur?: string;
  background?: string;
  /** The one-person frame (`solo`, `tall`, `square`, `close`, `centered`): with the choices for two, three and four people it names the plan (`planKeyOf`). */
  frame?: string;
  /** How the shots with two, three and four people are shown (`speaker`, `stacked`, `side`, `pip`, `grid`, `whole`): each is the choice of its own group. */
  two?: string;
  three?: string;
  four?: string;
  /** The shape of the video (`1:1`, `4:5`) and the padding round the picture (`padded`, `rounded`, or `corners` for rounded corners alone). */
  size?: string;
  pad?: string;
  caption_style?: string;
  caption_anim?: string;
  caption_place?: string;
  /** `look`: a look of its own for the bar (the plain white line, `TITLE_LOOKS`), with the emoji named after it. */
  title?: { mode: string; text?: string; look?: string; emoji?: string };
  /** A place of its own for the title (`top`, `middle`, `bottom`); the option with none leaves it where it always was. */
  title_place?: string;
  look?: string;
  opening?: string;
  effect?: { kind: string; from?: number; to?: number; strength?: number; params?: Record<string, unknown> };
  /** The clip ends on a card with this on it: the person's handle or their logo. How it comes in is `end_card`, of another group. */
  card?: "handle" | "logo";
  /** How the card of the ending comes in (its lengths and fades): used only when the ending has a card. */
  end_card?: { seconds: number; fade_in: number; fade_out?: number; picture_fade?: number; text_look?: "mark" };
  music?: { family?: string; level?: number; rise?: { peak: number; seconds: number } };
  clear_music?: boolean;
  steady_music?: boolean;
  captions_off?: boolean;
  /** A card or sticker the headline goes on; its words are the choice's own (see `inputsOf`). */
  template?: { kind: string; dark?: boolean; name?: string; handle?: string; question?: string; a?: string; b?: string; text?: string };
  emph?: string;
  /** The speaker cut out of the picture with a line round them: the line's colour and how much darker what is behind them is made. */
  cutout?: { outline: string; dim?: number };
  /** What the picture does at a cut: `leak`, a warm flare over it (drawn with the captions); `dissolve`, `slide` and `dip`, drawn on the picture. */
  cuts?: string;
  /** The clip opens with its best moment, then starts from its beginning (`recipe.best_first`). */
  best_first?: boolean;
  follow?: Record<string, unknown>;
  /** The person's mark on the picture for the whole clip: their logo (the choice's `logo`) or their handle. */
  watermark?: "handle" | "logo";
  /** Where the watermark is (`top_left`, `top_right`, `bottom_left`, `bottom_right`, `bottom_centre`): used only when there is one. */
  watermark_place?: string;
  /** What the option is on a podcast video, when that differs from the rest of the mapping. */
  podcast?: Mapping;
}

export interface Opening {
  kind: string;
  seconds: number;
  start_height?: number;
  start_width?: number;
  lead?: number;
  ease?: string;
}

/** An opening with what the clip file leaves out when it is the usual written in (`recipe::Opening`: a whole height and width, a first frame of lead, a linear ease). */
const canonicalOpening = (open: Opening | undefined) => open && { kind: open.kind, seconds: open.seconds, start_height: open.start_height ?? 1, start_width: open.start_width ?? 1, lead: open.lead ?? 0.033, ease: open.ease ?? null };

/** What an option does on a video of `kind`: its mapping, or on a podcast video the part of it that says what it is for podcasts. */
export const mappingOf = (option: StyleOption | undefined, kind: StyleKind): Mapping | undefined => {
  const mapping = option?.maps_to as Mapping | undefined;
  return kind === "podcast" ? (mapping?.podcast ?? mapping) : mapping;
};

/** The name an option has on a video of `kind` (a gaming video has names of its own for some). */
export const labelOf = (option: StyleOption, kind: StyleKind): string => (kind === "gaming" ? (option.gaming_label ?? option.label) : option.label);

/** The few words that say what an option shows on a video of `kind`: a gaming video has its own for an option that is another thing there, and none where only the podcast's are written. */
export const tipOf = (option: StyleOption, kind: StyleKind): string | undefined => (kind === "gaming" ? (option.gaming_tip ?? (option.applies.includes("podcast") ? undefined : option.tip)) : option.tip);

export const groupsOf = (catalog: StyleCatalog): StyleGroup[] => catalog.sections.flatMap((section) => section.groups);

const optionIn = (group: StyleGroup, id: string | null | undefined) => group.options.find((option) => option.id === id);

/** The kind of video the list was served for (`StyleCatalog.kind`): a podcast one when it does not say. */
export const kindOf = (catalog: Pick<StyleCatalog, "kind">): StyleKind => catalog.kind ?? "podcast";

/** The options of a group that exist for a video of `kind` (the others are not for it, and are not shown at all). */
export const optionsFor = (group: StyleGroup, kind: StyleKind): StyleOption[] => group.options.filter((option) => option.applies.includes(kind));

/** Whether an option can be picked: the engine draws it today, and it is for this kind of video. */
export const isPickable = (option: StyleOption, kind: StyleKind): boolean => option.status === "ready" && option.applies.includes(kind);

/** The sections the screen offers as steps: those the list offers that have something to show for a video of the catalog's kind. (The cards and the moves are not offered: the templates set them.) */
export const sectionsFor = (catalog: StyleCatalog): StyleSection[] => catalog.sections.filter((section) => section.offered !== false && (section.id !== "music" || musicEnabled()) && section.groups.some((group) => optionsFor(group, kindOf(catalog)).length > 0));

/** Whether a group matters with the choice as it is (`StyleGroup.when`): where the title sits only when there is a title, how the card comes in only when the clip ends on one. */
export const groupMatters = (group: StyleGroup, choice: StyleChoice): boolean => Object.entries(group.when ?? {}).every(([other, options]) => options!.includes(choice[other as StyleGroupId]));

/** The typed things and pictures of a choice: what a person gave, which stays theirs when a ready-made look is picked. */
export const OWN_FIELDS = ["handle", "subLine", "logo", "name", "pollQuestion", "pollA", "pollB", "commentText", "bgColour", "bgFrom", "bgTo", "bgImage"] as const;
export const ownOf = (choice: StyleChoice | null | undefined): Partial<StyleChoice> => Object.fromEntries(OWN_FIELDS.flatMap((field) => (choice?.[field] ? [[field, choice[field]]] : [])));

/** The choice a new video gets when nothing else is chosen, with the music's numbers at their usual. */
export function defaultChoice(catalog: StyleCatalog, kind: StyleKind = kindOf(catalog)): StyleChoice {
  const choice = { ...catalog.defaults[kind], musicVolume: 0, musicPeak: 0, musicRise: 0, handle: null, subLine: null } as unknown as StyleChoice;
  for (const section of catalog.sections) for (const spec of section.numbers ?? []) choice[numberField(spec)] = spec.default;
  return choice;
}

const numberField = (spec: Pick<StyleNumber, "id">) => (({ volume: "musicVolume", peak: "musicPeak", rise: "musicRise" }) as const)[spec.id];

/** A ready-made style: the kind's defaults with the style's choices over them. The person's own words and pictures stay (`ownOf`). */
export function choiceOfStyle(catalog: StyleCatalog, style: ReadyMadeStyle, keep: Partial<StyleChoice>): StyleChoice {
  return { ...defaultChoice(catalog, style.kind), ...style.set, ...keep } as StyleChoice;
}

/**
 * A choice written before the ending and the watermark were chosen apart, as the one that looks the same (`StyleChoice::from_before_marks` in the engine): the
 * logo watermark was an ending, and the glow card and the fade to the card were endings of their own. Clips styled then have such a choice recorded.
 */
export function fromBeforeMarks(saved: Partial<StyleChoice>): Partial<StyleChoice> {
  // (Told by the endings that are no more, as the engine tells it: a choice written now may leave any key out.)
  if (saved.ending === "logo") return { ...saved, ending: "stop", watermark: "logo", markPos: "tr" };
  if (saved.ending === "glow") return { ...saved, ending: "handle", cardIn: "glow" };
  if (saved.ending === "fadecard") return { ...saved, ending: "handle", cardIn: "fade" };
  return saved;
}

/**
 * What a choice says for a group of the moves to leave that part of a clip as the clip has it (`KEEP` in the engine's `studio/choice.rs`): its opening, what
 * happens at its big moments, what its cuts do. The screen does not offer those groups; it sends this where a clip's own is to stay.
 */
export const KEEP = "keep";
const KEPT_GROUPS = ["opening", "emph", "cuts"] as const;
/** The effects the rules put on a clip for each part that can be kept (`Keep::effects` in the engine). */
const KEPT_EFFECTS: Record<(typeof KEPT_GROUPS)[number], string[]> = { opening: ["flash"], emph: ["zoom", "push_in", "shake", "emphasis", "sticker"], cuts: [] };

/** The choice with every clip's own moves left alone: what "Apply to all clips" sends when no template was picked, since the screen shows none of them. */
export const keepingMoves = (choice: StyleChoice): StyleChoice => ({ ...choice, ...Object.fromEntries(KEPT_GROUPS.map((group) => [group, KEEP])) });

/** The groups the screen does not offer as steps (the cards, the moves): their choice is each clip's own, or a template's. */
export const unofferedGroups = (catalog: StyleCatalog): StyleGroupId[] => catalog.sections.filter((section) => section.offered === false).flatMap((section) => section.groups.map((group) => group.id));

/**
 * The choice on screen as it is taken to another clip: what the person sees stays, and the groups the screen does not offer are that clip's own (`own`,
 * from `choiceOfClip`). A card of the clip's own comes with what it needs (its frame, where its captions sit), as when it is picked.
 */
export function carriedTo(catalog: StyleCatalog, shown: StyleChoice, own: StyleChoice): StyleChoice {
  let next = { ...shown };
  for (const group of unofferedGroups(catalog)) if (group !== "template") next[group] = own[group];
  if (own.template !== next.template) next = choiceWith(catalog, next, "template", own.template);
  return next;
}

/**
 * The step a refused choice needs the person at: the first group whose chosen option asks for something that is not there yet (a logo for the logo card, a
 * handle), as the id of its section; "templates" when it is the words of a card. Null when nothing is missing.
 */
export function stepMissing(catalog: StyleCatalog, choice: StyleChoice): string | null {
  for (const section of catalog.sections) {
    for (const group of section.groups) {
      if (!groupMatters(group, choice)) continue;
      const inputs = inputsOf(mappingOf(optionIn(group, choice[group.id]), kindOf(catalog)), catalog.limits);
      if (inputs.some((input) => !input.initial && !choice[input.key]?.trim())) return section.offered === false ? "templates" : section.id;
    }
  }
  return null;
}

/**
 * The ready-made style whose choices the choice is, if it is one (the options only; the music's numbers and typed lines are the person's own). Only the
 * groups that matter with the choice count (`groupMatters`): where the title would sit says nothing of a clip with no title.
 */
export function styleOfChoice(catalog: StyleCatalog, choice: StyleChoice, styles: ReadyMadeStyle[]): ReadyMadeStyle | null {
  const groups = groupsOf(catalog).filter((group) => groupMatters(group, choice));
  return (
    styles.find((style) => {
      const wanted = { ...catalog.defaults[style.kind], ...style.set };
      return groups.every((group) => choice[group.id] === wanted[group.id]);
    }) ?? null
  );
}

/**
 * What picking an option sets besides the option, which the engine would otherwise refuse (a card goes with the Centred frame, the tall size and captions
 * below...). The engine works it out (`StyleChoice::with_pick`) and serves it with the list (`StyleCatalog.picks`), so that a pick is instant and there is no
 * moment after the screen opens in which it is not known.
 */
export function pickedWith(picks: StylePick[], group: string, option: string): Partial<StyleChoice> {
  return picks.find((pick) => pick.group === group && pick.option === option)?.set ?? {};
}

/** The mapping of each option the choice has, in the order of the list. */
export function mappingsOf(catalog: StyleCatalog, choice: StyleChoice): Mapping[] {
  return groupsOf(catalog).flatMap((group) => {
    const mapping = mappingOf(optionIn(group, choice[group.id]), kindOf(catalog));
    return mapping ? [mapping] : [];
  });
}

/** The layout each card needs (`Template::layout`): the picture whole in its window. A sticker has none of its own. */
const CARD_LAYOUTS: Record<string, string> = { post: "post_card", news: "news_card" };

/**
 * The layout the choice means, as `StyleChoice::build` has it: a card's own layout, or the layout of a sticker's option (the full-frame picture), over the
 * frame's; else the frame's layout, or the one for a blurred background when the choice blurs it.
 */
export function layoutOf(catalog: StyleCatalog, choice: StyleChoice): string | null {
  const mappings = mappingsOf(catalog, choice);
  const templated = mappings.find((mapping) => mapping.template);
  const own = templated?.template ? (CARD_LAYOUTS[templated.template.kind] ?? templated.layout) : undefined;
  if (own) return own;
  const blur = mappings.some((mapping) => mapping.background === "blur");
  for (const mapping of mappings) {
    const layout = blur ? (mapping.layout_with_blur ?? mapping.layout) : mapping.layout;
    if (layout) return layout;
  }
  return null;
}

/** Something the person types or picks for an option: its words, colours or a picture. `key` is the field of the choice that holds it. */
export interface TypedInput {
  key: ExtraKey;
  label: string;
  kind: "text" | "colour" | "image";
  /** The longest text the engine takes. */
  max?: number;
  placeholder?: string;
  /** What is used when nothing is typed (the poll's usual question) or what a colour starts as. */
  initial?: string;
  help?: string;
}

export type ExtraKey = "subLine" | "handle" | "logo" | "name" | "pollQuestion" | "pollA" | "pollB" | "commentText" | "bgColour" | "bgFrom" | "bgTo" | "bgImage";

/** What an option needs from the person, read from what it says it does: the headline's second line, the handle, a logo, the words of a card, a background. `limits` are the engine's. */
export function inputsOf(mapping: Mapping | undefined, limits: StyleLimits): TypedInput[] {
  if (!mapping) return [];
  const found: TypedInput[] = [];
  if (mapping.title?.mode === "sub") found.push({ key: "subLine", label: "Second line under the headline", kind: "text", max: limits.sub_line, placeholder: "For example: From the full episode", help: "The same second line goes on every clip you apply this to." });
  if (mapping.card === "handle") found.push({ key: "handle", label: "Your handle", kind: "text", max: limits.handle, placeholder: "@yourname", help: "Shown on a black card after the clip." });
  if (mapping.card === "logo") found.push({ key: "logo", label: "Your logo", kind: "image", help: "Shown on a black card after the clip. A PNG with a see-through background looks best." });
  if (mapping.watermark === "logo") found.push({ key: "logo", label: "Your logo", kind: "image", help: "A PNG with a see-through background looks best." });
  if (mapping.watermark === "handle") found.push({ key: "handle", label: "Your handle", kind: "text", max: limits.handle, placeholder: "@yourname" });
  const kind = mapping.template?.kind;
  if (kind === "post") found.push({ key: "name", label: "Your name", kind: "text", max: limits.name, placeholder: "Sam Rivera" }, { key: "handle", label: "Your handle", kind: "text", max: limits.handle, placeholder: "@samrivera" });
  if (kind === "poll") found.push({ key: "pollQuestion", label: "Poll question", kind: "text", max: limits.question, initial: limits.poll.question }, { key: "pollA", label: "First answer", kind: "text", max: limits.answer, initial: limits.poll.a }, { key: "pollB", label: "Second answer", kind: "text", max: limits.answer, initial: limits.poll.b });
  if (kind === "comment") found.push({ key: "commentText", label: "The comment the clip answers", kind: "text", max: limits.comment, placeholder: "Is this actually true?" });
  if (mapping.background === "colour") found.push({ key: "bgColour", label: "Background colour", kind: "colour", initial: "#1f3a5f" });
  if (mapping.background === "gradient") found.push({ key: "bgFrom", label: "Gradient, top colour", kind: "colour", initial: "#2b1055" }, { key: "bgTo", label: "Gradient, bottom colour", kind: "colour", initial: "#4a69bd" });
  if (mapping.background === "image") found.push({ key: "bgImage", label: "Background picture", kind: "image" });
  return found.filter((input, index) => found.findIndex((other) => other.key === input.key) === index);
}

/** The typed things the choice's options need, and the group each belongs under (the group whose chosen option asks for it). */
export function inputsFor(catalog: StyleCatalog, choice: StyleChoice): { group: StyleGroupId; inputs: TypedInput[] }[] {
  return groupsOf(catalog).map((group) => ({ group: group.id, inputs: inputsOf(mappingOf(optionIn(group, choice[group.id]), kindOf(catalog)), catalog.limits) })).filter((entry) => entry.inputs.length > 0);
}

/** The choice with the starting colours of what it now needs filled in (a colour cannot be left empty: the engine refuses it). */
export function withStarts(catalog: StyleCatalog, choice: StyleChoice): StyleChoice {
  const next = { ...choice };
  for (const { inputs } of inputsFor(catalog, choice)) for (const input of inputs) if (input.kind === "colour" && !next[input.key]) next[input.key] = input.initial ?? "#000000";
  return next;
}

/** What is behind the picture when the choice says a colour, a gradient or a picture of the person's own. */
export type Behind = { kind: "colour"; colour: string } | { kind: "gradient"; from: string; to: string } | { kind: "image"; file: string };

/** What is behind the picture when the choice says a colour, a gradient or a picture of the person's own; null for black or blur (the layout says). */
export function backgroundOf(catalog: StyleCatalog, choice: StyleChoice): Behind | null {
  const kind = mappingsOf(catalog, choice).find((mapping) => mapping.background)?.background;
  if (kind === "colour" && choice.bgColour) return { kind, colour: choice.bgColour };
  if (kind === "gradient" && choice.bgFrom && choice.bgTo) return { kind, from: choice.bgFrom, to: choice.bgTo };
  if (kind === "image" && choice.bgImage) return { kind, file: choice.bgImage };
  // A picture of the app's own: named here by the option, and found by the screen in what the engine says of the clip (`StudioLook.art`).
  if (kind === "head") return { kind: "image", file: `${ART}${kind}` };
  return null;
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

/**
 * The recipe the preview's clip carries: the captions package's own type for what it draws (so that a field changed there changes here, and the two cannot differ), and the
 * fields only the video's frame, opening and emphasis read, which the captions package leaves alone (`Recipe` in crates/engine/src/clips/recipe.rs).
 */
type Recipe = CaptionsRecipe & { cutout?: { outline: string; dim?: number }; pad?: string; frame?: string; several?: { two?: string; three?: string; four?: string }; bg?: Record<string, string>; opening?: Opening; emph?: string };
type Effect = { kind: string; start: number; end: number; strength?: number; params?: Record<string, unknown>; source?: string };
/** `scorecard`: what picking marked of the clip that the emphasis reads: its punchlines, and where its strongest line is. */
export type PreviewClip = StudioLook["clip"] & { recipe?: Recipe; effects?: Effect[]; zooms: StudioPlan["zooms"]; layout_settings: StudioPlan["layout_settings"]; captions: { style: string; keywords: string[] }; scorecard?: { punchlines?: { start: number; end: number }[]; peak_at?: number | null }; best_moment?: { start: number; end: number; by?: string } };

/** Whether a moment of the whole video is in the clip. */
const isKept = (kept: { start: number; end: number }[], at: number): boolean => kept.some((span) => span.start <= at && at < span.end);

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

/** The kept part that is on `seconds` into the clip (the one that starts there, at a join), and the moment of the source shown. */
export function spanAt(kept: { start: number; end: number }[], seconds: number): { index: number; source: number } {
  let left = Math.max(0, seconds);
  for (let index = 0; ; index++) {
    const span = kept[index]!;
    const length = span.end - span.start;
    // (A hair short of a part's end is the next part: sums of seconds are not exact.)
    if (left < length - 1e-6 || index === kept.length - 1) return { index, source: span.start + Math.max(0, Math.min(left, length)) };
    left -= length;
  }
}

/** Seconds of the whole video to seconds of the clip (a moment that was cut out is where the cut closes). For parts in the order of the source. */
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

/**
 * The stretch of the whole video that plays before the clip when the clip opens with its best moment (`recipe.best_first` and a `best_moment` that can play),
 * or null when it plays from its beginning: the captions package's `leadOf`, the twin of the engine's `ClipFile::lead`, so that the picture, the words and the
 * export all agree on it.
 */
export const leadOfClip = (clip: Pick<PreviewClip, "kept" | "recipe" | "best_moment">): Lead | null => leadOf(clip as never);

/** How long the lead is, in seconds: 0 for a clip that plays from its beginning. */
export const leadSeconds = (lead: Lead | null): number => (lead ? lead.end - lead.start : 0);

/** How long the video is as the player plays it, without the card: the lead, then the clip. */
export const videoSeconds = (clip: Pick<PreviewClip, "kept" | "recipe" | "best_moment">): number => leadSeconds(leadOfClip(clip)) + clipSeconds(clip.kept);

/**
 * The moment of the whole video that the picture shows `t` seconds into the video as it is played: a time inside the lead is a moment of the best moment, a
 * later one is the clip's own time after the lead. (The lead is a copy of a stretch of the clip, so a second of the video has one picture and the source
 * second can be the same as one of the clip's.)
 */
export function toVideoSource(kept: { start: number; end: number }[], lead: Lead | null, t: number): number {
  const first = leadSeconds(lead);
  return lead && t < first ? lead.start + Math.max(0, t) : toSource(kept, t - first);
}

/** A card or sticker with the person's own words in it (the poll's usual ones, the engine's, when none are typed), as `Template` is written in a clip file. */
function templateWith(template: NonNullable<Mapping["template"]>, choice: StyleChoice, poll: StyleLimits["poll"]): RecipeTemplate {
  const own = (value: string | null | undefined, usual = "") => value?.trim() || usual;
  switch (template.kind) {
    case "post":
      return { kind: "post", dark: template.dark ?? false, name: own(choice.name), handle: own(choice.handle) };
    case "poll":
      return { kind: "poll", question: own(choice.pollQuestion, poll.question), a: own(choice.pollA, poll.a), b: own(choice.pollB, poll.b) };
    case "comment":
      return { kind: "comment", text: own(choice.commentText) };
    default:
      // `news` and `hook`: the list (`catalog.json`) has no other kinds, which are the captions package's.
      return { kind: template.kind } as RecipeTemplate;
  }
}

/** A title with a place of its own, when the choice gives it one (`Title::at` in the engine); a clip with no title has none. */
function withPlace(title: RecipeTitle, place: string | undefined): RecipeTitle {
  return place && title.mode !== "off" ? ({ ...title, place } as RecipeTitle) : title;
}

/** The effects the choice puts on a clip (the colour look over all of it, and each option's own), as `recipes::effects_of` writes them. */
function effectsOf(mappings: Mapping[], kept: { start: number; end: number }[]): Effect[] {
  const made: Effect[] = [];
  const look = mappings.find((mapping) => mapping.look)?.look;
  if (look) made.push({ kind: "look", start: kept[0]!.start, end: kept[kept.length - 1]!.end, strength: USUAL_STRENGTH, params: { name: look }, source: "auto" });
  for (const { effect } of mappings) {
    if (!effect) continue;
    const from = effect.from ?? 0;
    const to = effect.to ?? from + (USUAL_SECONDS[effect.kind] ?? clipSeconds(kept));
    made.push({ kind: effect.kind, start: toSource(kept, from), end: toSource(kept, Math.min(to, clipSeconds(kept))), strength: effect.strength ?? USUAL_STRENGTH, ...(effect.params && Object.keys(effect.params).length > 0 ? { params: effect.params } : {}), source: "auto" });
  }
  return made;
}

/** The most big moments a clip gets an emphasis on, and the least time between two of them (seconds): the engine's own (`recipes::big_moments`). */
const EMPH_MOST = 3;
const EMPH_APART = 3;
/** Where in a clip its strongest line is when picking found none (`music::select::USUAL_PEAK`). */
const USUAL_PEAK = 0.3;

/** The moments the preview puts an emphasis on (a zoom, a shake, an emoji, a glowing line), as seconds of the video: the clip's punchlines that are kept, else its strongest line (`recipes::big_moments`). */
export function bigMoments(clip: Pick<PreviewClip, "kept" | "scorecard">): number[] {
  const found = (clip.scorecard?.punchlines ?? []).map((punchline) => punchline.start).filter((at) => isKept(clip.kept, at));
  if (found.length === 0) found.push(toSource(clip.kept, (clip.scorecard?.peak_at ?? USUAL_PEAK) * clipSeconds(clip.kept)));
  const apart: number[] = [];
  for (const at of found.sort((a, b) => a - b)) if (apart.length < EMPH_MOST && (apart.length === 0 || at - apart[apart.length - 1]! >= EMPH_APART)) apart.push(at);
  return apart;
}

/** The effects an emphasis choice puts on the clip's big moments (`recipes::emphasis_effects`), as the rules' own: a zoom, a shake or an emoji at each, or its words as a glowing line. */
function emphasisEffects(emph: string | undefined, clip: PreviewClip): Effect[] {
  if (emph === "line" || emph === "line_skull") return lineEffects(clip, emph === "line_skull");
  if (emph === undefined || !Object.hasOwn(EMPH_EFFECTS, emph)) return [];
  const { kind, emoji, glow } = EMPH_EFFECTS[emph]!;
  const seconds = clipSeconds(clip.kept);
  return bigMoments(clip).map((at) => {
    const from = toClip(clip.kept, at);
    return { kind, start: toSource(clip.kept, from), end: toSource(clip.kept, Math.min(seconds, from + USUAL_SECONDS[kind]!)), strength: USUAL_STRENGTH, ...(emoji ? { params: { emoji, glow, on: "chest", size: EMOJI_POP } } : {}), source: "auto" };
  });
}

/** The colours a big moment's line is written in, by turns, and how long the line of a moment with no marked words is (`recipes::LINE_COLOURS`, `LINE_SECONDS`). */
const LINE_COLOURS = ["#ffd21f", "#ff2a2a"];
const LINE_SECONDS = 1.5;
/** How wide the skull after the last line is, as a share of the frame's width (`recipes::LINE_SKULL`). */
const LINE_SKULL = 0.15;

/** The lines of the clip's big moments, and with `skull` a skull after the last (`recipes::line_effects`). */
function lineEffects(clip: PreviewClip, skull: boolean): Effect[] {
  const seconds = clipSeconds(clip.kept);
  const punchlines = clip.scorecard?.punchlines ?? [];
  const made: Effect[] = [];
  let last: number | null = null;
  for (const [index, at] of bigMoments(clip).entries()) {
    const from = toClip(clip.kept, at);
    const end = punchlines.find((punchline) => punchline.start === at)?.end;
    const said = end !== undefined && isKept(clip.kept, end - 1e-3) ? toClip(clip.kept, end - 1e-3) : null;
    const to = Math.min(seconds, said !== null && said > from ? said : from + LINE_SECONDS);
    if (to <= from) continue;
    made.push({ kind: "emphasis", start: toSource(clip.kept, from), end: toSource(clip.kept, to), strength: USUAL_STRENGTH, params: { colour: LINE_COLOURS[index % LINE_COLOURS.length]!, line: true, scale: 1 }, source: "auto" });
    last = to;
  }
  if (skull && last !== null) {
    const to = Math.min(seconds, last + USUAL_SECONDS.sticker!);
    if (to > last) made.push({ kind: "sticker", start: toSource(clip.kept, last), end: toSource(clip.kept, to), strength: USUAL_STRENGTH, params: { emoji: "skull", glow: "#ffffff", on: "chest", size: LINE_SKULL }, source: "auto" });
  }
  return made;
}

/** What each emphasis is as an effect: a zoom, a shake, or an emoji that pops up over the captions (a sticker). */
const EMPH_EFFECTS: Record<string, { kind: string; emoji?: string; glow?: string }> = { zoom: { kind: "zoom" }, shake: { kind: "shake" }, laugh: { kind: "sticker", emoji: "laughing", glow: "#ffc83d" }, skull: { kind: "sticker", emoji: "skull", glow: "#ffffff" } };
/** How wide an emoji that pops up at a big moment is, as a share of the frame's width (`recipes::EMOJI_POP`). */
const EMOJI_POP = 0.2;

/** How much an effect has when nothing says (`Effect::usual_strength`). */
const USUAL_STRENGTH = 0.5;
/** How long an effect lasts when the list does not say (`EffectKind::usual_seconds`). */
const USUAL_SECONDS: Record<string, number> = { zoom: 1, push_in: 4, shake: 0.4, flash: 0.3, whip: 0.35, emphasis: 0.5, sticker: 1.4 };

/** The groups of the list for the shots with two, three and four people, and how many people each is for. */
const PEOPLE_GROUPS = [
  ["frame2", 2],
  ["frame3", 3],
  ["frame4", 4],
] as const;

/** Whether a group of the list is for this clip: the groups for two, three and four people only when the clip has shots with that many (`look.groups`). */
export function groupIsFor(look: Pick<StudioLook, "groups"> | null | undefined, group: string): boolean {
  if (!PEOPLE_GROUPS.some(([id]) => id === group)) return true;
  return !!look?.groups?.[group];
}

/**
 * The key of the plan a choice's frames mean (`studio::look::frame_key`): the one-person frame, and the choice for each group the clip has shots for
 * (`frame:solo+2stacked`). A card has its own layout, which shows every shot whole.
 */
export function planKeyOf(catalog: StyleCatalog, choice: StyleChoice, look: Pick<StudioLook, "groups">): string {
  const templated = mappingsOf(catalog, choice).find((mapping) => mapping.template);
  const card = templated?.template ? CARD_LAYOUTS[templated.template.kind] : undefined;
  if (card) return card;
  // A gaming frame that has a layout of its own for a blurred background is planned under its name and `~blur` (`studio::look::frame_name`).
  const kind = kindOf(catalog);
  const ownBlur = kind !== "podcast" && choice.bg === "blur" && !!mappingOf(groupsOf(catalog).find((group) => group.id === "frame")?.options.find((option) => option.id === choice.frame), kind)?.layout_with_blur;
  return `frame:${choice.frame}${ownBlur ? "~blur" : ""}` + PEOPLE_GROUPS.filter(([group]) => look.groups?.[group]).map(([group, people]) => `+${people}${choice[group]}`).join("");
}

/**
 * What to say next to a choice for the shots with several people when some of them could not be shown that way: the people are too small to cut out, and those
 * shots show whole. Nothing when every shot is as chosen. Never silent: the plan says how many (`StudioPlan.uncut`).
 */
export function frameNotes(plan: Pick<StudioPlan, "uncut"> | null | undefined): { group: StyleGroupId; note: string }[] {
  return PEOPLE_GROUPS.flatMap(([group]) => {
    const found = plan?.uncut?.[group];
    if (!found || found.uncut === 0) return [];
    const all = found.uncut === found.shots;
    const note = found.shots === 1 ? "In this shot the people are too small to cut out, so it shows the whole shot." : all ? `In all ${found.shots} of these shots the people are too small to cut out, so they show the whole shot.` : `In ${found.uncut} of ${found.shots} shots the people are too small to cut out; ${found.uncut === 1 ? "that one shows" : "those show"} the whole shot.`;
    return [{ group: group as StyleGroupId, note }];
  });
}

/**
 * What the screen says, in plain words, under the groups of a look that cuts the speaker out (`capPos` for words behind the speaker, `cutout` for a line
 * round them): that the moving preview cannot show it and the small pictures and the finished clip do, and, for a clip that was made with such a look,
 * that the speaker could not be cut out in most of it (`poor`: `StudioLook.matte_poor`), so the look falls back there.
 */
export function cutoutNotes(catalog: StyleCatalog, choice: StyleChoice, poor: number | undefined): { group: StyleGroupId; note: string }[] {
  const mappings = mappingsOf(catalog, choice);
  const line = mappings.find((mapping) => mapping.cutout)?.cutout;
  const captions = { place: mappings.find((mapping) => mapping.caption_place)?.caption_place, off: mappings.some((mapping) => mapping.captions_off) };
  // Each half of the look by itself, asked the one question.
  const behind = drawsWithMatte({ captions });
  const weak = poor !== undefined && poor > 0.5;
  const notes: { group: StyleGroupId; note: string }[] = [];
  if (behind) notes.push({ group: "capPos", note: weak ? "In most of this clip nobody could be cut out cleanly, so there the words sit clear of the face instead of behind the speaker." : "The small pictures and the finished clip have the words behind the speaker. The moving preview shows them clear of the face." });
  if (line) notes.push({ group: "cutout", note: weak ? "In most of this clip nobody could be cut out cleanly, so there the picture stays as filmed." : "The small pictures and the finished clip have the line round the speaker. The moving preview plays without it." });
  return notes;
}

/**
 * The line under the moving preview when the chosen look is drawn with the matte: the preview never has one, so it shows the words clear of the speaker and
 * no line, whatever tab the look was chosen in. Null for any other look.
 */
export function previewCutoutNote(catalog: StyleCatalog, choice: StyleChoice): string | null {
  return cutoutNotes(catalog, choice, undefined).length ? "This look cuts the speaker out. The moving preview cannot, so it shows the words clear of the face; the small pictures and the finished clip have them behind the speaker." : null;
}

/** What the group "Start" says when the choice is the best moment first and this clip has none that can play: why it plays from its beginning, as the engine says it. */
export function leadNotes(choice: StyleChoice, look: Pick<StudioLook, "no_lead"> | null | undefined): { group: StyleGroupId; note: string }[] {
  return choice.bestFirst === "on" && look?.no_lead ? [{ group: "bestFirst", note: look.no_lead }] : [];
}

/** Whether the captions are not on the empty canvas under the picture (off, or in any place over the picture): `Recipe::captions_on_picture`, which the engine plans the solo frame with. */
export const onPicture = (captionsOff: boolean, place: string | undefined): boolean => captionsOff || (place !== undefined && place !== "below");

/**
 * Whether a look is drawn with the clip's matte, which says who is a person in the picture (`Recipe::draws_with_matte` in the engine, which the guard file
 * holds this to): the speaker has a line round them, or the captions are on and go behind the speaker. The notes of the screen and its stills ask this.
 */
export const drawsWithMatte = (recipe: { cutout?: unknown; captions?: { off?: boolean; place?: string } } | undefined): boolean => !!recipe && (!!recipe.cutout || (!recipe.captions?.off && recipe.captions?.place === "behind"));

/** Whether the one-person picture fills the whole frame (`Recipe::fills_frame`): the full-screen frame always does, and any frame when the captions are off or over the picture. */
export const fillsFrame = (frame: string | undefined, captionsOff: boolean, place: string | undefined): boolean => frame === "solo" || onPicture(captionsOff, place);

/** The padding whose plan a padding with rounded corners shares, and the roundness of a card when the engine does not say (`shapes.card.radius`). */
const ROUND_OF: Record<string, string | undefined> = { rounded: "padded", corners: "none" };
const CARD_RADIUS = 48;
const roundedPlans = new WeakMap<StudioPlan, Map<number, StudioPlan>>();

/**
 * A plan with the corners of its pictures rounded (`layouts::plan::round_corners`): every piece that has no roundness of its own gets `radius`; a card's own
 * window keeps its. The same object for the same plan, so that what is drawn from it is not drawn again.
 */
export function roundedPlan(plan: StudioPlan, radius: number): StudioPlan {
  const kept = roundedPlans.get(plan) ?? new Map<number, StudioPlan>();
  roundedPlans.set(plan, kept);
  let made = kept.get(radius);
  if (!made) {
    const settings = Object.fromEntries(
      Object.entries(plan.layout_settings).map(([name, entry]) => {
        const pieces = Object.keys(entry?.placement ?? {});
        if (!entry || pieces.length === 0 || Object.values(CARD_LAYOUTS).includes(name)) return [name, entry];
        const own = (entry as { corners?: Record<string, number> }).corners ?? {};
        return [name, { ...entry, corners: Object.fromEntries(pieces.map((piece) => [piece, own[piece] ?? radius])) }];
      }),
    );
    made = { ...plan, layout_settings: settings };
    kept.set(radius, made);
  }
  return made;
}

/**
 * The plans a choice needs that the screen shows at once (`studio::look::first_keys`): its own, the same with each other option of the one-person frame and of
 * each group the clip has shots for (what the option tiles show), and those of `also` (the ready-made looks of the gallery).
 */
export function plansNeeded(catalog: StyleCatalog, choice: StyleChoice, look: Pick<StudioLook, "groups">, also: StyleChoice[] = []): string[] {
  const keys = new Set<string>([planKeyOf(catalog, choice, look)]);
  for (const group of groupsOf(catalog)) {
    // (On a gaming video the background is part of a frame's plan, so the background step's tiles need the other background's key too.)
    const background = group.id === "bg" && kindOf(catalog) !== "podcast";
    if (group.id !== "frame" && !background && !(PEOPLE_GROUPS.some(([id]) => id === group.id) && look.groups?.[group.id])) continue;
    for (const option of optionsFor(group, kindOf(catalog)).filter((one) => isPickable(one, kindOf(catalog)))) keys.add(planKeyOf(catalog, choiceWith(catalog, choice, group.id, option.id), look));
  }
  for (const other of also) keys.add(planKeyOf(catalog, other, look));
  return [...keys];
}

/** Whether the engine has not planned a key yet (it is neither planned nor refused). */
export const notPlanned = (look: Pick<StudioLook, "plans" | "unplanned">, key: string): boolean => !(key in look.plans) && !(key in look.unplanned);

/** A look with the plans of another answer for the same clip put with its own (the plans asked for after the screen opened). */
export function withPlans(look: StudioLook, more: Pick<StudioLook, "plans" | "unplanned" | "shaped">): StudioLook {
  const shaped: NonNullable<StudioLook["shaped"]> = { ...look.shaped };
  for (const [at, plans] of Object.entries(more.shaped ?? {})) shaped[at] = { ...shaped[at], ...plans };
  return { ...look, plans: { ...look.plans, ...more.plans }, unplanned: { ...look.unplanned, ...more.unplanned }, shaped };
}

/**
 * The plan with a key (`planKeyOf`: a one-person frame with the choices for the shots with several people, or a card's layout) at a shape and padding: from
 * `look.shaped`, or the usual 9:16 edge-to-edge one. `whole`: the captions are off or over the picture, which a window and the pieces of several people are
 * planned for apart (`{size}|{pad}|whole`); the full-screen frame has one plan, which always fills the frame. Null for a key the engine has not planned
 * (yet: `notPlanned`).
 */
export function planFor(look: StudioLook, key: string | null, size: string, pad: string, whole = false): StudioPlan | null {
  if (!key) return null;
  // Rounded corners change nothing of a plan but its corners: the plan without them, rounded here.
  const flat = ROUND_OF[pad];
  if (flat) {
    const plan = planFor(look, key, size, flat, whole);
    return plan && roundedPlan(plan, look.corner_radius ?? CARD_RADIUS);
  }
  const filled = whole ? look.shaped?.[`${size}|${pad}|whole`]?.[key] : undefined;
  if (filled) return filled;
  const usual = size === "9:16" && pad === "none";
  return (usual ? null : look.shaped?.[`${size}|${pad}`]?.[key]) ?? look.plans[key] ?? null;
}

/**
 * The clip as it would be once the choice is put on it, in the form the captions package reads: the layout's plan, the caption style, and the recipe
 * (how captions arrive and where they sit, the headline, the opening, the end card). What `Styler::put_on` and the planner write, without writing.
 * `plan` is null when the choice has no layout of its own (the clip keeps the one it has). The clip's own effects stay, except those the rules put there.
 */
export function previewClip(look: StudioLook, catalog: StyleCatalog, choice: StyleChoice, openings: Record<string, Opening>): { clip: PreviewClip; layout: string | null; key: string; plan: StudioPlan | null; whole: boolean } {
  const layout = layoutOf(catalog, choice);
  const mappings = mappingsOf(catalog, choice);
  const frame = mappings.find((mapping) => mapping.frame)?.frame;
  const size = mappings.find((mapping) => mapping.size)?.size;
  const pad = mappings.find((mapping) => mapping.pad)?.pad;
  // A card or sticker has its own layout, over the frame's (the frames that show several people are for the usual layouts).
  const place = mappings.find((mapping) => mapping.caption_place)?.caption_place;
  const captionsOff = mappings.some((mapping) => mapping.captions_off);
  const whole = fillsFrame(frame, captionsOff, place);
  const key = planKeyOf(catalog, choice, look);
  const plan = planFor(look, key, size ?? "9:16", pad ?? "none", whole);
  const several = { two: mappings.find((mapping) => mapping.two)?.two, three: mappings.find((mapping) => mapping.three)?.three, four: mappings.find((mapping) => mapping.four)?.four };
  // (A gaming clip keeps the blur its layout makes: `StyleChoice::behind`.)
  const blurred = kindOf(catalog) === "podcast" && mappings.some((mapping) => mapping.background === "blur");
  const base = look.clip as PreviewClip;
  const title = mappings.find((mapping) => mapping.title)?.title;
  const titlePlace = mappings.find((mapping) => mapping.title_place)?.title_place;
  // What is on the card the clip ends on, and how it comes in (which counts only when there is a card).
  const shows = mappings.find((mapping) => mapping.card)?.card;
  const card = shows ? mappings.find((mapping) => mapping.end_card)?.end_card : undefined;
  const opening = mappings.find((mapping) => mapping.opening)?.opening;
  // A part of the moves that is kept is the clip's own: its recipe says it, and the effects the rules put there for it stay.
  const kept = KEPT_GROUPS.filter((group) => choice[group] === KEEP);
  const keptEffects = kept.flatMap((group) => KEPT_EFFECTS[group]);
  const had = base.recipe;
  const handle = choice.handle?.trim();
  const template = mappings.find((mapping) => mapping.template)?.template;
  const emph = mappings.find((mapping) => mapping.emph)?.emph;
  const cuts = mappings.find((mapping) => mapping.cuts)?.cuts;
  // The hook is for gaming videos only (as the engine builds it): a podcast choice that says "on" still plays from the beginning.
  const bestFirst = kindOf(catalog) === "gaming" && mappings.some((mapping) => mapping.best_first);
  const cutout = mappings.find((mapping) => mapping.cutout)?.cutout;
  const follow = mappings.find((mapping) => mapping.follow)?.follow;
  const logoFile = choice.logo?.trim();
  // The person's mark on the picture: their logo or their handle; a place is written only when it is not the top right corner, where it always was.
  const marked = mappings.find((mapping) => mapping.watermark)?.watermark;
  const markPlace = mappings.find((mapping) => mapping.watermark_place)?.watermark_place;
  const at = markPlace && markPlace !== "top_right" ? { place: markPlace as MarkPlace } : {};
  const mark = marked === "logo" && logoFile ? { image: logoFile, ...at } : marked === "handle" && handle ? { text: handle, ...at } : undefined;
  // A card with nothing on it yet is left off, as the engine leaves it.
  const content = shows === "handle" && handle ? { text: handle } : shows === "logo" && logoFile ? { image: logoFile } : null;
  const recipe: Recipe = {
    name: "studio",
    ...(size ? { size: size as Shape } : {}),
    ...(pad ? { pad } : {}),
    ...(frame ? { frame } : {}),
    ...(several.two || several.three || several.four ? { several: JSON.parse(JSON.stringify(several)) as NonNullable<Recipe["several"]> } : {}),
    // A blurred copy of the video behind everything (a colour, a gradient and a picture are drawn from `backgroundOf`).
    ...(blurred ? { bg: { kind: "blur" } } : {}),
    captions: { anim: mappings.find((mapping) => mapping.caption_anim)?.caption_anim as RecipeCaptions["anim"], place: place as RecipeCaptions["place"], ...(captionsOff ? { off: true } : {}) },
    // (A gaming clip whose title the box cannot draw has no title bar, as the engine leaves it off.)
    ...(title ? { title: title.mode === "bar" && look.gaming_title?.off ? ({ mode: "off" } as RecipeTitle) : withPlace(title.mode === "sub" ? { mode: "sub", text: choice.subLine?.trim() ?? "" } : ({ ...title, ...(title.mode === "bar" && look.gaming_title ? { ...(look.gaming_title.text ? { text: look.gaming_title.text } : {}), ...(look.gaming_title.emoji ? { emoji: look.gaming_title.emoji } : {}) } : {}) } as RecipeTitle), titlePlace) } : {}),
    ...(kept.includes("opening") ? (had?.opening ? { opening: had.opening } : {}) : opening && openings[opening] ? { opening: openings[opening] } : {}),
    ...(card || follow || mark ? { ending: { ...(card?.picture_fade ? { fade_out: card.picture_fade } : {}), ...(card && content ? { card: { seconds: card.seconds, fade_in: card.fade_in, ...(card.fade_out ? { fade_out: card.fade_out } : {}), ...(card.text_look && shows === "handle" ? { look: card.text_look } : {}), ...content } } : {}), ...(follow ? { follow } : {}), ...(mark ? { logo: mark } : {}) } } : {}),
    ...(template ? { template: templateWith(template, choice, catalog.limits.poll) } : {}),
    ...(kept.includes("emph") ? (had?.emph ? { emph: had.emph } : {}) : emph ? { emph } : {}),
    ...(kept.includes("cuts") ? (had?.cuts ? { cuts: had.cuts } : {}) : cuts ? { cuts: cuts as CaptionsRecipe["cuts"] } : {}),
    ...(cutout ? { cutout } : {}),
    // (Whether it plays is up to the clip's own best moment: `leadOf` of the captions package.)
    ...(bestFirst ? { best_first: true } : {}),
  };
  const own = (base.effects ?? []).filter((effect) => (effect.source !== "auto" || keptEffects.includes(effect.kind)) && !(mappings.some((mapping) => mapping.look) && effect.kind === "look"));
  // A clip with no best moment of its own is shown with the one the rules would choose when the style is put on it (what the restyle does).
  const moment = bestFirst && !base.best_moment && look.lead ? { best_moment: { start: look.lead.start, end: look.lead.end, by: "rules" } } : {};
  const clip: PreviewClip = {
    ...base,
    ...moment,
    ...(plan ? { parts: plan.parts, zooms: plan.zooms, layout_settings: { ...base.layout_settings, ...plan.layout_settings } } : {}),
    captions: { ...base.captions, style: mappings.find((mapping) => mapping.caption_style)?.caption_style ?? base.captions.style },
    effects: [...own, ...effectsOf(mappings, base.kept), ...emphasisEffects(emph, base)],
    recipe,
  };
  return { clip, layout, key, plan, whole };
}

// ------------------------------------------------------------------------------------------------------------------- what a clip has now

/**
 * The choice a clip has now. For a clip the studio styled it is the choice recorded on the clip file; for any other it is guessed, as far as it can be told from the clip file: for each group, the option whose settings the clip shows. A clip that was
 * never styled in the studio still has a recipe, a caption style, a layout and effects, so most groups are known; a group with nothing to go on gets
 * the option that does nothing, or the list's default. `ending` and `headline` take their text from the clip too.
 */
export function choiceOfClip(catalog: StyleCatalog, clip: StudioLook["clip"], openings: Record<string, Opening>): StyleChoice {
  // A clip the studio styled has the choice recorded as it was made: nothing to guess.
  // (How the clip starts is what the clip's own recipe says, not what was recorded: a choice recorded before it could be chosen would read as the default.)
  const starts = (clip as unknown as { recipe?: Recipe }).recipe?.best_first ? "on" : "off";
  if (clip.studio_choice) return { ...defaultChoice(catalog), ...fromBeforeMarks(clip.studio_choice), bestFirst: starts };
  const kind = kindOf(catalog);
  const choice = defaultChoice(catalog);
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
      // A style that says the frame is read from the frame (the shots with several people have layouts of their own); else the layout is all there is.
      const plain = mapping.layout !== undefined && layouts.has(mapping.layout) && !blurred;
      if (!(mapping.frame && recipe?.frame)) checks.push(plain || (mapping.layout_with_blur !== undefined && layouts.has(mapping.layout_with_blur) && blurred));
    }
    // A blurred background is said by the style, or is the engine's own blurred layout on a clip no style gave a background.
    if (mapping.background === "black" || mapping.background === "blur") checks.push((mapping.background === "blur") === (recipe?.bg?.kind === "blur" || (blurred && !recipe?.bg)) && !recipe?.bg?.colour && !recipe?.bg?.from && !recipe?.bg?.file);
    else if (mapping.background) checks.push(recipe?.bg?.kind === mapping.background);
    if (mapping.size) checks.push(recipe?.size === mapping.size);
    if (mapping.pad) checks.push(recipe?.pad === mapping.pad);
    // A clip made before a style said its frame has none written: its layout is all there is to go on.
    if (mapping.frame && recipe?.frame) checks.push(recipe.frame === mapping.frame);
    if (mapping.two && recipe?.several) checks.push(recipe.several.two === mapping.two);
    if (mapping.three && recipe?.several) checks.push(recipe.several.three === mapping.three);
    if (mapping.four && recipe?.several) checks.push(recipe.several.four === mapping.four);
    // No captions is a flag of the recipe (the clip file keeps the caption style it had); any look is not shown while it is on.
    if (mapping.captions_off) checks.push(recipe?.captions?.off === true);
    else if (mapping.caption_style) checks.push(file.captions?.style === mapping.caption_style && recipe?.captions?.off !== true);
    if (mapping.caption_anim) checks.push(recipe?.captions?.anim === mapping.caption_anim);
    if (mapping.caption_place) checks.push(recipe?.captions?.place === mapping.caption_place);
    if (mapping.title) {
      // A bar with a look of its own is told from the style's own bar by the look, and from the others of its look by its emoji.
      const has = recipe?.title as Mapping["title"] | undefined;
      const look = mapping.title.look;
      checks.push(has?.mode === mapping.title.mode && has.look === look && (!look || (has.emoji ?? null) === (mapping.title.emoji ?? null)));
    }
    if (mapping.title_place) checks.push((recipe?.title as { place?: string } | undefined)?.place === mapping.title_place);
    if (mapping.look) checks.push(looks.has(mapping.look));
    if (mapping.opening) checks.push(same(canonicalOpening(recipe?.opening), canonicalOpening(openings[mapping.opening])));
    if (mapping.effect) checks.push(kinds.has(mapping.effect.kind));
    if (mapping.template) checks.push(recipe?.template?.kind === mapping.template.kind && (mapping.template.dark === undefined || (recipe.template.kind === "post" && recipe.template.dark === mapping.template.dark)));
    if (mapping.emph) checks.push(recipe?.emph === mapping.emph);
    if (mapping.cuts) checks.push(recipe?.cuts === mapping.cuts);
    if (mapping.best_first) checks.push(recipe?.best_first === true);
    // A card is told from the others by the look of its text and by whether it fades away and the picture fades before it, never by its numbers: a clip made
    // before a card's lengths were tuned, or by a preset with a card of another length, still reads as the card it is. (Two of a kind: the nearest length, below.)
    // (The look is of the handle's letters: a card with a logo on it is told by its fades alone.)
    if (mapping.end_card) {
      const [has, wanted] = [recipe?.ending?.card, mapping.end_card];
      checks.push(!!has && (has.image !== undefined || (has.look ?? null) === (wanted.text_look ?? null)) && !!has.fade_out === !!wanted.fade_out && !!recipe?.ending?.fade_out === !!wanted.picture_fade);
    }
    if (mapping.card) checks.push(!!recipe?.ending?.card && (mapping.card === "logo") === (recipe.ending.card.image !== undefined));
    if (mapping.follow) checks.push(recipe?.ending?.follow !== undefined);
    if (mapping.watermark) checks.push(!!recipe?.ending?.logo && (mapping.watermark === "logo") === (recipe.ending.logo.image !== undefined));
    if (mapping.watermark_place) checks.push(!!recipe?.ending?.logo && (recipe.ending.logo.place ?? "top_right") === mapping.watermark_place);
    if (mapping.music?.rise) checks.push(!!(file.music as { rise?: unknown } | undefined)?.rise);
    if (mapping.steady_music) checks.push(!!file.music && !(file.music as { rise?: unknown }).rise);
    if (mapping.music || mapping.clear_music) checks.push(mapping.clear_music ? !file.music : !!file.music);
    return checks.length === 0 ? undefined : checks.every(Boolean);
  };

  const auto = new Set((file.effects ?? []).filter((effect) => effect.source === "auto").map((effect) => effect.kind));
  const has: Partial<Record<string, boolean>> = {
    opening: !!recipe?.opening || KEPT_EFFECTS.opening.some((kind) => auto.has(kind)),
    emph: (!!recipe?.emph && recipe.emph !== "none") || KEPT_EFFECTS.emph.some((kind) => auto.has(kind)),
    cuts: !!recipe?.cuts,
  };
  for (const group of groupsOf(catalog)) {
    const options = optionsFor(group, kind).filter((option) => option.status === "ready");
    const matching = options.filter((option) => shows(mappingOf(option, kind) ?? {}) === true);
    // Two matches: the one that says more (a blurred layout over a plain one); of two cards of a kind, the one whose length is nearest the clip's.
    const cardGap = (option: StyleOption) => Math.abs((mappingOf(option, kind)?.end_card?.seconds ?? 0) - (recipe?.ending?.card?.seconds ?? 0));
    const best = matching.sort((a, b) => Object.keys(mappingOf(b, kind) ?? {}).length - Object.keys(mappingOf(a, kind) ?? {}).length || cardGap(a) - cardGap(b))[0];
    const plain = options.find((option) => Object.keys(mappingOf(option, kind) ?? {}).length === 0);
    const found = best ?? plain;
    if (found) choice[group.id as StyleGroupId] = found.id;
    // A move the clip has that no option of the list is (an opening the list does not offer, zooms the rules put on its big moments with nothing in the
    // recipe to name them) is not "none": it is kept as it is, so that changing something else does not take it away.
    if (!best && has[group.id as (typeof KEPT_GROUPS)[number]]) choice[group.id as StyleGroupId] = KEEP;
  }
  // A clip all on the blur layout is the whole shot on a blurred background. (A gaming video has no such default frame: its first frame is the camera one, which a
  // blurred background is never with; the loop above matched Game centred, which is the whole shot on a blur there.)
  if (blurred && !recipe?.frame) choice.frame = kind === "podcast" ? catalog.defaults[kind].frame : "centered";
  // A clip whose style never said how a shot with several people is shown: a frame that follows the speaker did so in those shots too, the others showed them whole.
  // (`StyleChoice::from_before_groups`: the whole shot followed the talker in a group of three or more.)
  // (A gaming video has one frame for every shot.)
  if (kind === "podcast" && !recipe?.several) for (const [group, people] of PEOPLE_GROUPS) choice[group] = ["solo", "tall", "square"].includes(choice.frame) || (choice.frame === "centered" && people > 2) ? "speaker" : "whole";
  if (recipe?.bg?.kind === "colour") choice.bgColour = recipe.bg.colour ?? null;
  if (recipe?.bg?.kind === "gradient") [choice.bgFrom, choice.bgTo] = [recipe.bg.from ?? null, recipe.bg.to ?? null];
  if (recipe?.bg?.kind === "image") choice.bgImage = recipe.bg.file ?? null;
  const card = recipe?.ending?.card;
  if (card?.text) choice.handle = card.text;
  if (card?.image) choice.logo = card.image;
  if (recipe?.ending?.logo?.image) choice.logo = recipe.ending.logo.image;
  if (recipe?.ending?.logo?.text) choice.handle = recipe.ending.logo.text;
  // The music's numbers come from the bed the clip has: how loud it sits, and where and over how long it rises.
  const bed = file.music as { level?: number; rise?: { peak: number; seconds: number } } | undefined;
  const volume = catalog.sections.flatMap((section) => section.numbers ?? []).find((spec) => spec.id === "volume");
  if (bed?.level !== undefined) choice.musicVolume = volume ? Math.min(volume.max, Math.max(volume.min, bed.level)) : bed.level;
  if (bed?.rise) [choice.musicPeak, choice.musicRise] = [bed.rise.peak, bed.rise.seconds];
  if (recipe?.title?.mode === "sub" && recipe.title.text) choice.subLine = recipe.title.text;
  const words = recipe?.template as Record<string, string | undefined> | undefined;
  if (words?.kind === "post") [choice.name, choice.handle] = [words.name ?? null, words.handle ?? null];
  if (words?.kind === "poll") [choice.pollQuestion, choice.pollA, choice.pollB] = [words.question ?? null, words.a ?? null, words.b ?? null];
  if (words?.kind === "comment") choice.commentText = words.text ?? null;
  return choice;
}

type StudioPart = StudioLook["clip"]["parts"][number];

/** How tall the frame the choice makes is (1080 wide): the captions package's table of frame heights, which the engine's `Shape::height` is the table of. */
export const frameHeightOf = (choice: StyleChoice): number => heightOf(choice.size as Shape);

/** Where in the video as it is played (seconds, the lead counted) to start playing when an ending is clicked, so that it is the first thing seen: a little before the end; the follow badge is on for its own last seconds (and slides up first). */
export function endingStart(clip: Pick<PreviewClip, "kept" | "recipe" | "best_moment">): number {
  return Math.max(0, videoSeconds(clip) - (clip.recipe?.ending?.follow ? (clip.recipe.ending.follow.seconds ?? 2) + 0.5 : 1.5));
}

// ------------------------------------------------------------------------------------------------------------------- the small stills

/** What an option can say it does that one still frame shows: where the picture sits, the words and their place, a card, what is behind, the colours. */
const STILL_KEYS = new Set<string>(["layout", "layout_with_blur", "background", "frame", "two", "three", "four", "size", "pad", "caption_style", "caption_place", "captions_off", "title", "title_place", "look", "template", "watermark", "watermark_place", "cutout"]);

/**
 * Whether the options of a group can be told apart in a still picture: none of them is something that moves or sounds (how words arrive, an opening, a zoom,
 * a cut, an ending, music). Read from what the options say they do, so a new option or group in the list is decided by itself.
 */
export function showsInStill(group: StyleGroup, kind: StyleKind): boolean {
  if (group.play) return false;
  // (What an option is on a podcast video instead, `podcast`, is not something it does on this one.)
  return optionsFor(group, kind).every((option) => Object.keys(mappingOf(option, kind) ?? {}).every((key) => STILL_KEYS.has(key) || (key === "podcast" && kind !== "podcast")));
}

/** The choice with one option picked, and what that option brings along: what a press on it would make (`pickedWith`, `withStarts`). */
export function choiceWith(catalog: StyleCatalog, choice: StyleChoice, group: StyleGroupId, option: string): StyleChoice {
  return withStarts(catalog, { ...choice, [group]: option, ...pickedWith(catalog.picks, group, option) });
}

/** How far into a clip (seconds) its stills are not taken before: every opening is over by then. */
const STILL_AFTER = 2.2;

/**
 * The moment of a clip (seconds) its stills show: the middle of the first word spoken once the opening is over, so that a caption is on screen whatever the
 * look; the middle of the clip when it has no such word.
 */
export function stillMoment(clip: Pick<StudioLook["clip"], "kept"> & { words?: unknown }): number {
  const seconds = clipSeconds(clip.kept);
  const words = Array.isArray(clip.words) ? (clip.words as { start: number; end: number }[]) : [];
  for (const word of words) {
    const middle = (word.start + word.end) / 2;
    if (!isKept(clip.kept, middle)) continue;
    const at = toClip(clip.kept, middle);
    if (at >= Math.min(STILL_AFTER, seconds / 2) && at < seconds - 0.1) return at;
  }
  return seconds / 2;
}

/**
 * The moment of a clip (seconds) the stills of a group's options show, when it is not the usual one: for the groups that say how a shot with two, three or
 * four people is shown, a moment with that many people in the shot (`StudioLook.moments`), since at any other moment every option of the group looks the same.
 */
export function groupMoment(look: Pick<StudioLook, "moments" | "clip">, group: string): number | undefined {
  const at = look.moments?.[group];
  return at === undefined ? undefined : toClip(look.clip.kept, at);
}

/** The ready-made styles for the catalog's kind of video, and the tags they can be filtered by (in the order first met). */
export function stylesOfKind(catalog: StyleCatalog): { styles: ReadyMadeStyle[]; tags: string[] } {
  const styles = catalog.styles.filter((style) => style.kind === kindOf(catalog));
  return { styles, tags: [...new Set(styles.flatMap((style) => style.tags))] };
}

/**
 * The options of a gaming video that this clip cannot have, each with why: a frame with the streamer's face in it needs the streamer's camera, and the engine says
 * (`StudioLook.unplanned`) which frames it could not plan for the clip. Nothing for a podcast video, whose frames are the engine's to fall back from.
 */
export function unavailableFor(catalog: StyleCatalog, look: Pick<StudioLook, "unplanned">): StyleBlocked[] {
  const kind = kindOf(catalog);
  if (kind !== "gaming") return [];
  return groupsOf(catalog).flatMap((group) =>
    optionsFor(group, kind).flatMap((option) => {
      const reason = group.id === "frame" ? look.unplanned[`frame:${option.id}`] : undefined;
      return reason ? [{ group: group.id, option: option.id, reason, fix: "" }] : [];
    }),
  );
}

/** The labels of the options chosen in some groups, for the line under the preview. An option that is called "None" is said with what there is none of ("No captions"). */
export function summaryOf(catalog: StyleCatalog, choice: StyleChoice, groups: StyleGroupId[]): string {
  return groups
    .map((id) => {
      const group = groupsOf(catalog).find((one) => one.id === id);
      const option = group?.options.find((one) => one.id === choice[id]);
      const label = option && labelOf(option, kindOf(catalog));
      return label === "None" ? `No ${group!.label.toLowerCase()}` : label;
    })
    .filter(Boolean)
    .join(" · ");
}
