// The mock engine's Style Studio: the list is the real file (crates/engine/src/studio/catalog.json), so the screen is built against the
// same data as the engine. The checking is a small stand-in for `StyleChoice::check`: it refuses what is not built yet, in the same words.

import catalogFile from "../../../../crates/engine/src/studio/catalog.json";
import { toProblem } from "../lib/problem";
import { mockStudioLook } from "./mockStudioLook";
import type { Bridge, StudioLook, StyleCatalog, StyleChoice, StyleGroupId } from "./types";

type Methods = Pick<Bridge, "styleCatalog" | "checkStyle" | "applyStyle" | "applyStyleToAll" | "myStyle" | "saveMyStyle" | "clearMyStyle" | "studioLook" | "studioPreviewCopy">;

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

  return {
    styleCatalog: async () => catalog,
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
