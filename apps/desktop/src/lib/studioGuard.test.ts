// The guard between the preview and the engine: `previewClip` rebuilds by hand what the engine writes into a clip for a choice (the recipe, the effects, the caption
// look), and the window draws its preview from that. `studioGuard.json` is what the engine itself wrote for about a dozen varied choices on one clip
// (`studio::tests`, written again with `UPDATE_FIXTURES=1 cargo test --lib studio::`); the preview must come to the same for each.

import { describe, expect, it } from "vitest";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import { studioCatalog } from "../bridge/mockStudio";
import type { StudioLook, StyleChoice } from "../bridge/types";
import guard from "./studioGuard.json";
import { backgroundOf, previewClip, type Opening } from "./studio";

const catalog = studioCatalog();
const openings = openingsFile as Record<string, Opening>;
/** What the engine wrote for each choice, and the clip it wrote it on. */
const { clip, cases } = guard as unknown as { clip: StudioLook["clip"]; cases: { name: string; choice: StyleChoice; recipe: unknown; effects: unknown[]; captions_style: string; captions_on_picture: boolean }[] };
const look = { clip, picture: null, picture_missing: null, plans: {}, unplanned: {}, shaped: {} } as unknown as StudioLook;
/**
 * As a clip file is written: a field that is not there and one that is `undefined` are the same. And two things the engine writes that the window does not, and
 * the captions package never reads: the recipe's `bg` and `music` (the window draws the background itself, from `backgroundOf`, and plays no music), and the
 * opening's start width when it is the whole (the engine leaves a usual value out; the openings file spells it).
 */
const written = (recipe: unknown) => {
  const { bg: _bg, music: _music, ...rest } = JSON.parse(JSON.stringify(recipe)) as { bg?: unknown; music?: unknown; opening?: { start_width?: number } };
  if (rest.opening?.start_width === 1) delete rest.opening.start_width;
  return rest;
};

/** Times that come to the same moment by another sum can differ in the last digit of a float. */
const rounded = (value: unknown) => JSON.parse(JSON.stringify(value), (_key, found: unknown) => (typeof found === "number" ? Math.round(found * 1e6) / 1e6 : found)) as unknown;

describe("the preview's clip and the clip the engine writes", () => {
  it.each(cases.map((one) => [one.name, one] as const))("are the same for %s", (_name, expected) => {
    const preview = previewClip(look, catalog, expected.choice, openings);
    const made = preview.clip;
    // The solo frame fills the frame when the engine says the captions are not under the picture.
    expect(preview.whole).toBe(expected.captions_on_picture);
    expect(written(made.recipe)).toEqual(written(expected.recipe));
    expect(rounded(made.effects)).toEqual(rounded(expected.effects));
    expect(made.captions.style).toBe(expected.captions_style);
    // The background the window draws behind the picture is what the recipe says (kind apart: the engine says `colour` where the list says `color`).
    const { kind, ...behind } = backgroundOf(catalog, expected.choice) ?? { kind: undefined };
    const { kind: wanted, ...own } = ((expected.recipe as { bg?: { kind: string } }).bg ?? { kind: undefined }) as { kind?: string };
    expect([kind, behind]).toEqual([wanted, own]);
  });

  it("has choices that put something of each kind on the clip, so that the check is not empty", () => {
    const recipes = cases.map((one) => one.recipe as { template?: unknown; ending?: { card?: unknown; follow?: unknown; logo?: unknown }; emph?: string; title?: { mode: string } });
    expect(recipes.some((recipe) => recipe.template)).toBe(true);
    expect(recipes.some((recipe) => recipe.ending?.card) && recipes.some((recipe) => recipe.ending?.follow) && recipes.some((recipe) => recipe.ending?.logo)).toBe(true);
    expect(recipes.some((recipe) => recipe.emph === "zoom") && recipes.some((recipe) => recipe.emph === "shake")).toBe(true);
    expect(recipes.some((recipe) => recipe.title?.mode === "sub")).toBe(true);
    expect(cases.some((one) => one.effects.length > 0)).toBe(true);
    // Captions off, over the picture and in its middle are all there, and so are captions under it.
    expect(cases.filter((one) => one.captions_on_picture).length).toBeGreaterThanOrEqual(3);
    expect(cases.some((one) => !one.captions_on_picture)).toBe(true);
  });
});
