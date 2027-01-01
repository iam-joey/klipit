// How a template is said to a person.

import type { Ending, TemplateStyle } from "@editdoc/index.ts";

/** A name as a person reads it: "giant_caps" is "Giant caps". */
export const named = (name: string) => `${name.slice(0, 1).toUpperCase()}${name.slice(1).replace(/_/g, " ")}`;

export const LOOK_NAMES: Record<string, string> = { bw: "Black and white" };
export const lookName = (look: string) => LOOK_NAMES[look] ?? named(look);

/** The endings the form offers; `custom` is one saved from a clip that the form has no words for. */
export type EndingKind = "none" | "fade" | "card" | "follow" | "custom";

export function endingKind(ending: Ending): EndingKind {
  const parts = Object.keys(ending);
  if (!parts.length) return "none";
  if (ending.logo || (ending.card && ending.follow)) return "custom";
  return ending.card ? "card" : ending.follow ? "follow" : "fade";
}

const ENDINGS: Record<EndingKind, string> = { none: "No ending", fade: "Fade out", card: "End card", follow: "Follow line", custom: "Its own ending" };

/** One line that says what a template does. */
export function summary({ captions, look, zoom, ending, title }: TemplateStyle): string {
  return [
    captions && (captions.off ? "No captions" : `${named(captions.style)} captions`),
    look && (look.name === "none" ? "No colour look" : `${lookName(look.name)} look`),
    zoom !== undefined && (zoom <= 1 ? "No close-ups" : `Close-ups ${zoom}x`),
    ending && ENDINGS[endingKind(ending)],
    title === "off" && "No title",
  ]
    .filter(Boolean)
    .join(" · ");
}
