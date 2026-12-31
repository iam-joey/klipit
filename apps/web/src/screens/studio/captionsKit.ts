// The captions package in the window: the styles and fonts it draws with, bundled with the app (no files to fetch), and one call that makes the
// scene of a clip, the same code the export draws its captions and headline with (packages/captions).

import { CANVAS } from "@captions/clipfile.ts";
import type { ClipFile } from "@captions/clipfile.ts";
import { drawEndCard } from "@captions/endcard.ts";
import { Problem } from "@captions/problem.ts";
import { createScene } from "@captions/scene.ts";
import type { Scene } from "@captions/scene.ts";
import { parseStyle, StyleSet } from "@captions/styles.ts";
import fontNames from "../../../../../packages/captions/fonts/fonts.json";
import stickerIndex from "../../../../../packages/captions/stickers/index.json";

const styleFiles = import.meta.glob("../../../../../packages/captions/styles/*.json", { eager: true, import: "default" });
const fontUrls = import.meta.glob("../../../../../packages/captions/fonts/*.ttf", { eager: true, query: "?url", import: "default" }) as Record<string, string>;
const stickerUrls = import.meta.glob("../../../../../packages/captions/stickers/*.svg", { eager: true, query: "?url", import: "default" }) as Record<string, string>;

export { CANVAS, drawEndCard };

const styles = new StyleSet(Object.entries(styleFiles).map(([path, style]) => parseStyle(style, path)));

/** The caption styles there are, by name. */
export const captionStyleNames = (): string[] => styles.names();

let fonts: Promise<void> | null = null;
const stickers = new Map<string, HTMLImageElement>();

/** Loads the sticker pictures (the emoji at the end of a headline, sticker effects). One that does not load is left out. */
async function loadStickers(): Promise<void> {
  await Promise.all(
    Object.entries(stickerIndex as Record<string, { file: string }>).map(async ([name, { file }]) => {
      const url = Object.entries(stickerUrls).find(([path]) => path.endsWith(`/${file}`))?.[1];
      if (!url) return;
      const image = new Image();
      image.src = url;
      await image.decode().then(() => stickers.set(name, image), () => {});
    }),
  );
}

/** The picture of the person's logo, loaded for the scene: null until it is, or when it cannot be (then the preview shows the clip without it). */
export function loadLogo(address: string): Promise<HTMLImageElement | null> {
  const image = new Image();
  image.src = address;
  // A window that cannot decode pictures at all draws the clip without the logo, like one whose logo does not load.
  try {
    return image.decode().then(() => image, () => null);
  } catch {
    return Promise.resolve(null);
  }
}

/** Loads the caption fonts and sticker pictures once; resolves when they can be drawn with. Never rejects: one that does not load leaves the text in the fallback. */
export function loadCaptionFonts(): Promise<void> {
  fonts ??= typeof FontFace === "undefined"
    ? Promise.resolve()
    : Promise.all(
        Object.entries(fontNames as Record<string, string>).map(async ([family, file]) => {
          const url = Object.entries(fontUrls).find(([path]) => path.endsWith(`/${file}`))?.[1];
          if (!url) return;
          document.fonts.add(await new FontFace(family, `url(${url})`).load());
        }),
      ).then(
        () => loadStickers(),
        () => loadStickers(),
      );
  return fonts;
}

export interface SceneResult {
  scene: Scene | null;
  /** Why the captions cannot be drawn, in words for the person. */
  problem: string | null;
}

/** The scene of a clip. A sticker whose picture did not load is left out; any other trouble is said in the Problem's own words. */
export function sceneOf(whole: ClipFile, logo?: HTMLImageElement | null): SceneResult {
  // The logo watermark is drawn once its picture is loaded; until then (or when it cannot be) the clip is drawn without it.
  const wanted = whole.recipe?.ending?.logo;
  const clip = wanted?.image && !logo ? ({ ...whole, recipe: { ...whole.recipe, ending: { ...whole.recipe!.ending, logo: undefined } } } as ClipFile) : whole;
  const attempt = (file: ClipFile) => {
    try {
      return { scene: createScene(file, styles, { fps: 30, stickers, logo: logo ?? undefined }), problem: null };
    } catch (thrown) {
      return { scene: null, problem: thrown instanceof Problem ? `${thrown.message}${thrown.fix ? ` ${thrown.fix}` : ""}` : "The captions could not be drawn for this clip.", sticker: thrown instanceof Problem && /sticker/i.test(thrown.message) };
    }
  };
  const first = attempt(clip);
  if (first.scene || !("sticker" in first && first.sticker)) return { scene: first.scene, problem: first.problem };
  const without = { ...clip, effects: (clip.effects ?? []).filter((effect) => effect.kind !== "sticker"), recipe: clip.recipe?.title?.mode === "bar" ? { ...clip.recipe, title: { ...clip.recipe.title, emoji: undefined } } : clip.recipe } as ClipFile;
  const second = attempt(without);
  return { scene: second.scene, problem: second.problem };
}
