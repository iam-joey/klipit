// The mock engine's Style Studio: the list is the real file (crates/engine/src/studio/catalog.json), so the screen is built against the
// same data as the engine. The checking is a small stand-in for `StyleChoice::check`: it refuses what is not built yet, in the same words.

import catalogFile from "../../../../crates/engine/src/studio/catalog.json";
import { toProblem } from "../lib/problem";
import { mockStudioLook } from "./mockStudioLook";
import type { Bridge, StudioLook, StyleBlocked, StyleCatalog, StyleChoice, StyleGroupId } from "./types";

type Methods = Pick<Bridge, "styleCatalog" | "checkStyle" | "applyStyle" | "applyStyleToAll" | "myStyle" | "saveMyStyle" | "clearMyStyle" | "studioLook" | "studioPreviewCopy" | "styleBlocked">;

/** The list as the engine serves it: a ready-made style is ready when every option in it is. */
export function studioCatalog(): StyleCatalog {
  const file = catalogFile as unknown as StyleCatalog;
  const ready = (group: string, option: string) => file.sections.flatMap((s) => s.groups).find((g) => g.id === group)?.options.find((o) => o.id === option)?.status === "ready";
  return {
    ...file,
    styles: file.styles.map((style) => {
      const values = { ...file.defaults[style.kind], ...style.set };
      return { ...style, status: Object.entries(values).every(([group, option]) => ready(group, option)) ? "ready" : "to_build" };
    }),
  };
}

/** `lookFile`: the address of a JSON file with the real data of a clip, to hand out instead of the invented (`?studiolook=` in a browser; for pictures of real clips). */
export function createStudioMock({ restyle, lookFile }: { restyle: Bridge["restyle"]; lookFile?: string }): Methods {
  const catalog = studioCatalog();
  let saved: StyleChoice | null = null;

  const check = (choice: StyleChoice) => {
    const waiting: string[] = [];
    for (const group of catalog.sections.flatMap((s) => s.groups)) {
      const option = group.options.find((o) => o.id === choice[group.id as StyleGroupId]);
      if (!option) throw toProblem({ code: "bad_input", message: `"${choice[group.id as StyleGroupId]}" is not one of the choices for ${group.label.toLowerCase()}.`, fix: "Pick one from the list.", subject: null, detail: null });
      if (option.status === "to_build") waiting.push(`${group.label} “${option.label}”`);
    }
    if (waiting.length) throw toProblem({ code: "bad_input", message: `Not ready yet: ${waiting.join(", ")}. They are in the list so that you can see what is coming.`, fix: "Pick others for now.", subject: null, detail: null });
    if (choice.headline === "sub" && !choice.subLine?.trim()) throw toProblem({ code: "bad_input", message: "The headline with a second line needs the second line.", fix: "Type the line that goes under the headline.", subject: null, detail: null });
    if (choice.ending === "logo" && !choice.logo?.trim()) throw toProblem({ code: "bad_input", message: "The logo watermark needs your logo.", fix: "Pick the picture of your logo (a PNG with a see-through background looks best).", subject: null, detail: null });
    if (choice.music === "rise" && choice.musicPeak <= choice.musicVolume) throw toProblem({ code: "bad_input", message: "The music has to rise to louder than it sits under the voice.", fix: "Pick a higher peak, or a lower volume.", subject: null, detail: null });
    if (choice.ending === "handle" && !choice.handle?.trim()) throw toProblem({ code: "bad_input", message: "The handle card needs your handle.", fix: "Type your handle, for example @yourname.", subject: null, detail: null });
  };

  /** `StyleChoice::conflict` and `with_pick`: choices that do not go together (a card or sticker decides the frame; a card is for the tall frame and has its captions under the picture). */
  const several = ["split", "pip", "trio"];
  const templateKind = (id: string) => ((catalog.sections.flatMap((s) => s.groups).find((g) => g.id === "template")?.options.find((o) => o.id === id)?.maps_to?.template as { kind?: string } | undefined))?.kind;
  const conflict = (choice: StyleChoice): { message: string; fix: string } | null => {
    const kind = templateKind(choice.template);
    const card = kind === "post" || kind === "news";
    const sticker = kind !== undefined && !card;
    if (card && choice.size !== "9:16") return { message: "The post card and the news card are made for the tall 9:16 frame.", fix: "Pick 9:16 for the size, or no card." };
    if (card && choice.frame !== "centered") return { message: "A post card or news card shows the whole picture in its window, so it goes with the Centred frame.", fix: "Pick Centred for the frame, or no card." };
    if (sticker && choice.frame !== "solo") return { message: "A hook box, poll or comment goes over the full-frame picture, so it goes with the Solo frame.", fix: "Pick Solo for the frame, or no sticker." };
    if (card && choice.capPos !== "below") return { message: "The captions of a post card or news card are on the card, under the picture.", fix: "Pick Below for the captions, or no card." };
    if (several.includes(choice.frame) && choice.capPos !== "below") return { message: "Split, Picture in picture and Trio put the captions under the pictures.", fix: "Pick Below for the captions, or another frame." };
    if (choice.ending === "logo" && kind === "news") return { message: "The news card has its own banner in the corner where the logo goes.", fix: "Pick another ending, or another card." };
    if (choice.ending === "logo" && (choice.size !== "9:16" || several.includes(choice.frame)) && choice.headline !== "off") return { message: "On the square and portrait frames, and with Split, Picture in picture and Trio, the headline sits where the logo goes.", fix: "Turn the headline off, or pick 9:16 and another frame, or another ending." };
    return null;
  };
  const picked = (choice: StyleChoice, group: string, option: string): StyleChoice => {
    const next = { ...choice, [group]: option } as StyleChoice;
    const kind = group === "template" ? templateKind(option) : undefined;
    if (kind === "post" || kind === "news") return { ...next, frame: "centered", size: "9:16", capPos: "below" };
    if (kind) return { ...next, frame: "solo" };
    return group === "frame" && several.includes(option) ? { ...next, capPos: "below" } : next;
  };
  const blocked = (choice: StyleChoice): StyleBlocked[] =>
    conflict(choice)
      ? []
      : catalog.sections.flatMap((s) => s.groups).flatMap((group) =>
          group.options.filter((o) => o.status === "ready" && o.id !== choice[group.id as StyleGroupId]).flatMap((option) => {
            const found = conflict(picked(choice, group.id, option.id));
            return found ? [{ group: group.id, option: option.id, reason: `${found.message} ${found.fix}` }] : [];
          }),
        );

  return {
    styleCatalog: async () => catalog,
    styleBlocked: async (choice) => blocked(choice),
    checkStyle: async (choice) => check(choice),
    async applyStyle(key, clip, choice) {
      check(choice);
      return restyle(key, { studio: choice, clip });
    },
    async applyStyleToAll(key, choice) {
      check(choice);
      return restyle(key, { studio: choice });
    },
    studioLook: async (_key, clip) => (lookFile ? ((await (await fetch(lookFile)).json()) as StudioLook) : mockStudioLook(clip, "Why tiny changes transform how you speak")),
    studioPreviewCopy: async (_key, clip) => {
      const look = lookFile ? ((await (await fetch(lookFile)).json()) as StudioLook) : mockStudioLook(clip, "Why tiny changes transform how you speak");
      if (!look.picture) throw toProblem({ code: "bad_file", message: "This video's picture is not on this Mac right now.", fix: null, subject: null, detail: null });
      return { ...look.picture, playable: true };
    },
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
