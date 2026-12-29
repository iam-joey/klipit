// The guard between the preview and the engine: `previewClip` rebuilds by hand what the engine writes into a clip for a choice (the recipe, the effects, the caption
// look), and the window draws its preview from that. `studioGuard.json` is what the engine itself wrote for about a dozen varied choices on one clip
// (`studio::tests`, written again with `UPDATE_FIXTURES=1 cargo test --lib studio::`); the preview must come to the same for each.

import { describe, expect, it } from "vitest";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import { studioCatalog } from "../bridge/mockStudio";
import type { StudioLook, StyleChoice } from "../bridge/types";
import guard from "./studioGuard.json";
import { backgroundOf, drawsWithMatte, previewClip, type Opening } from "./studio";
import { blurFills } from "./studioFrame";

const catalog = studioCatalog();
const openings = openingsFile as Record<string, Opening>;
/** What the engine wrote for each choice, and the clip it wrote it on. */
const { clip, cases } = guard as unknown as { clip: StudioLook["clip"]; cases: { name: string; choice: StyleChoice; recipe: unknown; effects: unknown[]; captions_style: string; fills_frame: boolean; blur_fills: boolean; draws_with_matte: boolean }[] };
const look = { clip, picture: null, picture_missing: null, plans: {}, unplanned: {}, shaped: {}, groups: {}, blocked: [] } as unknown as StudioLook;
/**
 * As a clip file is written: a field that is not there and one that is `undefined` are the same. And two things the engine writes that the window does not, and
 * the captions package never reads: the recipe's `bg` when it is a colour, a gradient or a picture, and its `music` (the window draws those backgrounds itself, from
 * `backgroundOf`, and plays no music; a blurred background is in the recipe on both sides, and is compared), and the
 * opening's start width when it is the whole (the engine leaves a usual value out; the openings file spells it).
 */
const written = (recipe: unknown) => {
  const { bg, music: _music, ...rest } = JSON.parse(JSON.stringify(recipe)) as { bg?: { kind?: string }; music?: unknown; opening?: { start_width?: number } };
  if (rest.opening?.start_width === 1) delete rest.opening.start_width;
  return bg?.kind === "blur" ? { ...rest, bg } : rest;
};

/** Times that come to the same moment by another sum can differ in the last digit of a float. */
const rounded = (value: unknown) => JSON.parse(JSON.stringify(value), (_key, found: unknown) => (typeof found === "number" ? Math.round(found * 1e6) / 1e6 : found)) as unknown;

describe("the preview's clip and the clip the engine writes", () => {
  it.each(cases.map((one) => [one.name, one] as const))("are the same for %s", (_name, expected) => {
    const preview = previewClip(look, catalog, expected.choice, openings);
    const made = preview.clip;
    // The two things the founder saw differ between the preview and the finished clip, held to what the engine says: whether the one-person picture fills the
    // whole frame (full screen always does), and whether a blurred copy of the video fills the frame behind everything.
    expect(preview.whole).toBe(expected.fills_frame);
    expect(blurFills(made)).toBe(expected.blur_fills);
    expect(drawsWithMatte(made.recipe)).toBe(expected.draws_with_matte);
    expect(written(made.recipe)).toEqual(written(expected.recipe));
    expect(rounded(made.effects)).toEqual(rounded(expected.effects));
    expect(made.captions.style).toBe(expected.captions_style);
    // The background the window draws behind the picture is what the recipe says (kind apart: the engine says `colour` where the list says `color`).
    const { kind, ...behind } = backgroundOf(catalog, expected.choice) ?? { kind: undefined };
    const { kind: wanted, ...own } = ((expected.recipe as { bg?: { kind: string } }).bg ?? { kind: undefined }) as { kind?: string };
    expect([kind, behind]).toEqual(wanted === "blur" ? [undefined, {}] : [wanted, own]);
  });

  it("has choices that put something of each kind on the clip, so that the check is not empty", () => {
    const recipes = cases.map((one) => one.recipe as { template?: unknown; ending?: { card?: unknown; follow?: unknown; logo?: unknown }; emph?: string; title?: { mode: string } });
    expect(recipes.some((recipe) => recipe.template)).toBe(true);
    expect(recipes.some((recipe) => recipe.ending?.card) && recipes.some((recipe) => recipe.ending?.follow) && recipes.some((recipe) => recipe.ending?.logo)).toBe(true);
    expect(recipes.some((recipe) => recipe.emph === "zoom") && recipes.some((recipe) => recipe.emph === "shake")).toBe(true);
    expect(recipes.some((recipe) => recipe.title?.mode === "sub")).toBe(true);
    expect(cases.some((one) => one.effects.length > 0)).toBe(true);
    // Captions off, over the picture and in its middle are all there, and so are captions under it.
    expect(cases.filter((one) => one.fills_frame).length).toBeGreaterThanOrEqual(3);
    expect(cases.some((one) => !one.fills_frame)).toBe(true);
    // Full screen with the captions below fills the frame all the same, and a blurred background is there for a window and for the whole shot.
    const framed = cases.map((one) => ({ ...one, recipe: one.recipe as { frame?: string; captions?: { place?: string }; bg?: { kind?: string }; several?: { two?: string; four?: string } } }));
    expect(framed.some((one) => one.recipe.frame === "solo" && one.recipe.captions?.place === "below" && one.fills_frame)).toBe(true);
    expect(framed.filter((one) => one.recipe.bg?.kind === "blur" && one.blur_fills).map((one) => one.recipe.frame).sort()).toEqual(["centered", "square"]);
    expect(framed.some((one) => one.recipe.several?.two === "side" && one.recipe.several.four === "grid")).toBe(true);
    // Looks drawn with the matte, looks that are not, and the one that only seems to be (behind the speaker, captions off).
    expect(cases.filter((one) => one.draws_with_matte).length).toBeGreaterThanOrEqual(2);
    expect(cases.some((one) => !one.draws_with_matte && (one.recipe as { captions?: { place?: string } }).captions?.place === "behind")).toBe(true);
  });
});
