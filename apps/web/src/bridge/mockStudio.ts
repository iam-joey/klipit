// The mock engine's Style Studio. The list is what the engine serves (`servedCatalog.json`, written by a test of the engine, which fails when the
// engine serves something else), so the screen is built against the engine's own data: the options, what each becomes, the status of each ready-made
// style, the limits of typed words. The checking and the conflicts are a small stand-in for `StyleChoice::check` and `conflict`, in the same words.

import served from "./servedCatalog.json";
import servedGaming from "./servedGaming.json";
import { toProblem } from "../lib/problem";
import { mockStudioLook } from "./mockStudioLook";
import type { Bridge, StudioLook, StyleBlocked, StyleCatalog, StyleChoice, StyleGroupId, StyleKind, StylePick } from "./types";

type Methods = Pick<Bridge, "styleCatalog" | "applyStyle" | "applyStyleToAll" | "myStyle" | "saveMyStyle" | "clearMyStyle" | "studioLook" | "studioPicture" | "studioPreviewCopy" | "studioFrame" | "styleBlocked">;

/** The list as the engine serves it for a kind of video: the same list, with the kind and what each pick brings along on that kind (`servedGaming.json`). */
export function studioCatalog(kind: StyleKind = "podcast"): StyleCatalog {
  return (kind === "gaming" ? { ...served, ...servedGaming } : served) as unknown as StyleCatalog;
}

/** `lookFile`: the address of a JSON file with the real data of a clip, to hand out instead of the invented (`?studiolook=` in a browser; for pictures of real clips). */
export function createStudioMock({ restyle, lookFile }: { restyle: Bridge["restyle"]; lookFile?: string }): Methods {
  const catalog = studioCatalog();
  const groups = catalog.sections.flatMap((s) => s.groups);
  let saved: StyleChoice | null = null;

  const check = (choice: StyleChoice) => {
    const waiting: string[] = [];
    for (const group of groups) {
      const option = group.options.find((o) => o.id === choice[group.id as StyleGroupId]);
      // The moves can be left as each clip has them (`KEEP` in the engine).
      if (!option && choice[group.id as StyleGroupId] === "keep" && ["opening", "emph", "cuts"].includes(group.id)) continue;
      if (!option) throw toProblem({ code: "bad_input", message: `"${choice[group.id as StyleGroupId]}" is not one of the choices for ${group.label.toLowerCase()}.`, fix: "Pick one from the list.", subject: null, detail: null });
      if (option.status === "to_build") waiting.push(`${group.label} “${option.label}”`);
    }
    if (waiting.length) throw toProblem({ code: "bad_input", message: `Not ready yet: ${waiting.join(", ")}. They are in the list so that you can see what is coming.`, fix: "Pick others for now.", subject: null, detail: null });
    if (choice.headline === "sub" && !choice.subLine?.trim()) throw toProblem({ code: "bad_input", message: "The headline with a second line needs the second line.", fix: "Type the line that goes under the headline.", subject: null, detail: null });
    for (const [what, wanted] of [["card", choice.ending === "logocard"], ["watermark", choice.watermark === "logo"]] as const) {
      if (wanted && !choice.logo?.trim()) throw toProblem({ code: "bad_input", message: `The logo ${what} needs your logo.`, fix: "Pick the picture of your logo (a PNG with a see-through background looks best).", subject: null, detail: null });
    }
    if (choice.watermark === "handle" && !choice.handle?.trim()) throw toProblem({ code: "bad_input", message: "The handle watermark needs your handle.", fix: "Type your handle, for example @yourname.", subject: null, detail: null });
    if (choice.music === "rise" && choice.musicPeak <= choice.musicVolume) throw toProblem({ code: "bad_input", message: "The music has to rise to louder than it sits under the voice.", fix: "Pick a higher peak, or a lower volume.", subject: null, detail: null });
    if (choice.ending === "handle" && !choice.handle?.trim()) throw toProblem({ code: "bad_input", message: "The handle card needs your handle.", fix: "Type your handle, for example @yourname.", subject: null, detail: null });
  };

  /** `StyleChoice::conflict` and `with_pick`: choices that do not go together (a card or sticker decides the frame; a card is for the tall frame and has its captions under the picture). */
  const several = ["frame2", "frame3", "frame4"] as const;
  const optionOf = (group: string, id: string) => groups.find((g) => g.id === group)?.options.find((o) => o.id === id);
  const templateKind = (id: string) => (optionOf("template", id)?.maps_to?.template as { kind?: string } | undefined)?.kind;
  const conflict = (choice: StyleChoice): { message: string; fix: string } | null => {
    const kind = templateKind(choice.template);
    const card = kind === "post" || kind === "news";
    const sticker = kind !== undefined && !card;
    if (card && choice.size !== "9:16") return { message: "The post card and the news card are made for the tall 9:16 frame.", fix: "Pick 9:16 for the size, or no card." };
    if (card && choice.frame !== "centered") return { message: "A post card or news card needs the Whole shot frame.", fix: "Pick Whole shot for the frame, or no card." };
    if (sticker && choice.frame !== "solo") return { message: "A hook box, poll or comment needs the Full screen frame.", fix: "Pick Full screen for the frame, or no sticker." };
    if (card && several.some((group) => choice[group] !== "whole")) return { message: "A post card or news card shows the whole shot in its window.", fix: "Pick Whole shot for the shots with several people, or no card." };
    if (sticker && several.some((group) => choice[group] !== "speaker")) return { message: "A hook box, poll or comment goes over one full-screen picture.", fix: "Pick Speaker only for the shots with several people, or no sticker." };
    if (card && choice.capPos !== "below") return { message: "A post card or news card keeps its captions under the picture.", fix: "Pick Below for the captions, or no card." };
    if (card && choice.pad !== "0") return { message: "A post card or news card has a page of its own, so padding round the picture would not show.", fix: "Pick Edge to edge for the video card, or no card." };
    if (card && choice.bg !== "black") return { message: "A post card or news card has a page of its own, so a background behind the picture would not show.", fix: "Pick Black for the background, or no card." };
    if (choice.bg === "head" && choice.frame !== "head") return { message: "The line-drawn head is made for the Head window frame.", fix: "Pick Head window for the frame, or another background." };
    const lined = choice.cutout !== "none";
    if (card && lined) return { message: "A post card or news card shows the picture as filmed.", fix: "Pick None for the speaker, or no card." };
    if (lined && several.some((group) => choice[group] === "pip")) return { message: "A line round the speaker does not go with the round window of picture in picture.", fix: "Pick another frame for two people, or None for the speaker." };
    if (lined && ["r", "c"].includes(choice.pad)) return { message: "A line round the speaker needs a picture with square corners.", fix: "Pick None or Padding for the edges, or None for the speaker." };
    if (choice.capPos === "behind" && choice.capLook !== "none" && (card || several.some((group) => ["stacked", "grid", "pip"].includes(choice[group])))) return { message: "Words behind the speaker need one picture.", fix: "Pick Whole shot or Speaker only for the shots with several people, or another place for the captions." };
    if (choice.frame2 === "side" && choice.capPos !== "below" && choice.capLook !== "none") return { message: "Side by side keeps the captions under the two pictures.", fix: "Pick Below for the captions, or another frame for two people." };
    const markAtTop = choice.watermark !== "none" && ["tl", "tr"].includes(choice.markPos);
    if (markAtTop && kind === "news") return { message: "The news card has its banner where the watermark would go.", fix: "Pick a place at the bottom for the watermark, or another card." };
    if (markAtTop && kind === undefined && (choice.size !== "9:16" || several.some((group) => ["stacked", "side", "pip", "grid"].includes(choice[group]))) && choice.headline !== "off" && ["auto", "top"].includes(choice.titlePos)) return { message: "The title sits where the watermark would go on this frame.", fix: "Pick a place at the bottom for the watermark, or turn the title off." };
    return null;
  };
  /** What picking an option sets besides the option: the engine's own list (`StyleChoice::picks`, served with the catalog). */
  const needs = (group: string, option: string): StylePick["set"] => catalog.picks.find((pick) => pick.group === group && pick.option === option)?.set ?? {};
  const picked = (choice: StyleChoice, group: string, option: string): StyleChoice => ({ ...choice, [group]: option, ...needs(group, option) }) as StyleChoice;
  const blocked = (choice: StyleChoice): StyleBlocked[] =>
    conflict(choice)
      ? []
      : groups.flatMap((group) =>
          group.options.filter((o) => o.status === "ready" && o.id !== choice[group.id as StyleGroupId]).flatMap((option) => {
            const found = conflict(picked(choice, group.id, option.id));
            return found ? [{ group: group.id, option: option.id, reason: found.message, fix: found.fix }] : [];
          }),
        );

  const lookOf = async (clip: string): Promise<StudioLook> => (lookFile ? ((await (await fetch(lookFile)).json()) as StudioLook) : mockStudioLook(clip, "Why tiny changes transform how you speak"));

  return {
    styleCatalog: async (kind) => studioCatalog(kind),
    styleBlocked: async (choice) => blocked(choice),
    async applyStyle(key, clip, choice) {
      check(choice);
      return restyle(key, { studio: choice, clip });
    },
    async applyStyleToAll(key, choice) {
      check(choice);
      return restyle(key, { studio: choice });
    },
    // Every plan the mock has comes with the look: plans asked for later are refused in words, as the engine refuses a frame it cannot plan.
    studioLook: async (_key, clip, keys) => {
      const look = await lookOf(clip);
      if (!keys) return look;
      return { ...look, unplanned: { ...look.unplanned, ...Object.fromEntries(keys.filter((key) => !(key in look.plans)).map((key) => [key, "This frame is not planned in the mock-up."])) } };
    },
    studioPicture: async (_key, clip) => {
      const { picture, picture_missing } = await lookOf(clip);
      return { picture, picture_missing };
    },
    studioPreviewCopy: async (_key, clip) => {
      const look = await lookOf(clip);
      if (!look.picture) throw toProblem({ code: "bad_file", message: "This video's picture is not on this Mac right now.", fix: null, subject: null, detail: null });
      return { ...look.picture, playable: true };
    },
    // No picture file is made here: the stills take their frame from the video the browser plays.
    studioFrame: async () => null,
    myStyle: async () => saved,
    async saveMyStyle(choice) {
      check(choice);
      saved = choice;
      return choice;
    },
    clearMyStyle: async () => {
      saved = null;
    },
  };
}
