// Small helpers for the Home and Results screens: what is shown, in plain words.

import type { Card, JobView, RestyleOptions, SizeOption, StepId, SwearMode } from "../bridge/types";
import { ordinal } from "./format";

/** Clips at this score or above start ticked. The engine decides; this is only for telling the person why. */

export function isActive(job: JobView | null | undefined): boolean {
  return job?.state === "queued" || job?.state === "running";
}

/** The first step of a job that is not done, or null when they all are. */
export function firstUndone(job: JobView): StepId | null {
  return job.steps.find((step) => step.state !== "done")?.id ?? null;
}

/** Whether a job is sitting in a line: not started yet, or between two of its steps. */
export function isWaiting(job: JobView): boolean {
  return job.state === "queued" || (job.state === "running" && (job.waiting !== null || !!job.slot_wait));
}

/**
 * Clipkit Cloud: the place in line for a free slot among everyone's videos, or null when the job is not waiting for one.
 * The worker reports it as `slot_wait: { position }` (1 is next); it is set while the job is running but has no slot yet.
 */
export function slotPlace(job: JobView): number | null {
  return job.slot_wait ? job.slot_wait.position : null;
}

/** "Waiting for a free slot (2nd in line)". */
export const slotText = (place: number): string => `Waiting for a free slot (${ordinal(place)} in line)`;

/** What a waiting job says about its wait, in plain words; null when it is not waiting. */
export function waitingText(job: JobView): string | null {
  if (!isWaiting(job)) return null;
  const slot = slotPlace(job);
  if (slot !== null) return `${slotText(slot)}. Your video starts as soon as one opens; you can leave this page.`;
  if (!job.waiting) return "Waiting to start.";
  const { place, behind } = job.waiting;
  const turn = `(${ordinal(place)} in line)`;
  if (job.kind !== "find") return `Waiting in line — starts when “${behind}” finishes ${turn}.`;
  switch (firstUndone(job)) {
    case "picking":
      return `Downloaded and written down. Waiting to pick clips — starts when “${behind}” finishes picking ${turn}.`;
    case "rendering":
      return `Clips picked. Waiting to make them — starts when “${behind}” finishes ${turn}.`;
    default:
      return `Waiting in line — starts when “${behind}” finishes getting its video and transcript ${turn}.`;
  }
}

/** The short name of the step a job is on, for the Home list. */
const STEP_NAMES: Record<StepId, string> = { download: "Download", transcript: "Transcript", picking: "Picking clips", rendering: "Rendering" };
export const stepName = (job: JobView): string => STEP_NAMES[firstUndone(job) ?? "rendering"];

/** "4:07", "1:02:30": a length in seconds. */
export function formatClock(seconds: number): string {
  const whole = Math.max(0, Math.round(seconds));
  const h = Math.floor(whole / 3600);
  const m = Math.floor((whole % 3600) / 60);
  const s = whole % 60;
  const two = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

/** Reads "90", "1:30" or "1:02:30" as seconds; null for empty, NaN for something that is not a time. */
export function parseClock(text: string): number | null {
  const trimmed = text.trim();
  if (!trimmed) return null;
  if (!/^\d+(:\d{1,2}){0,2}$/.test(trimmed)) return Number.NaN;
  return trimmed.split(":").reduce((total, part) => total * 60 + Number(part), 0);
}

/** "today", "yesterday", "3 days ago", or the date. `now` is in unix seconds. */
export function relativeDate(unixSeconds: number, now = Date.now() / 1000): string {
  const days = Math.floor((now - unixSeconds) / 86400);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 7) return `${days} days ago`;
  return new Date(unixSeconds * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

export function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** The cards to show: one category (or all) and a minimum shown score, best first (by the raw total, which the engine ranks by). */
export function visibleCards(cards: Card[], category: string, minScore: number): Card[] {
  return cards.filter((card) => (category === "all" || card.category === category) && card.shown >= minScore).sort((a, b) => b.total - a.total);
}

/** The categories that the cards have, in the order first seen. */
export function categoriesOf(cards: Card[]): { id: string; label: string }[] {
  const seen = new Map<string, string>();
  for (const card of cards) if (!seen.has(card.category)) seen.set(card.category, card.category_label);
  return [...seen].map(([id, label]) => ({ id, label }));
}

/** The names of the five scores, as shown. */
export const SCORE_LABELS: [keyof NonNullable<Card["scores"]>, string][] = [
  ["hook", "Hook"],
  ["moment", "The moment"],
  ["stands_alone", "Makes sense alone"],
  ["energy", "Energy"],
  ["share", "Worth sharing"],
];

export const scoreText = (shown: number) => shown.toFixed(1);

const RECIPE_LABELS: Record<string, string> = { podcast_punch: "Podcast Punch", title_bar_podcast: "Title-Bar Podcast", dark_one_word: "Dark One-Word", gaming_seam: "Gaming", gaming_game_top: "Gaming: game on top", gaming_inset: "Gaming: game with inset", gaming_nocam: "Gaming: no camera" };
/** A style preset as a person reads it: "podcast_punch" is "Podcast Punch"; one the app does not know is its name with spaces. */
export const recipeLabel = (name: string) => RECIPE_LABELS[name] ?? name.replace(/_/g, " ");

/** What each export size is, in a few plain words. */
const SIZE_NOTES: Record<SizeOption["id"], string> = {
  "720": "Small and quick. Good for a first look.",
  "1080": "The usual size for Reels, TikTok and Shorts.",
  "2160": "Biggest and sharpest. Takes longest and makes large files.",
};

/** What an export size is, in a few plain words. 4K of a video that is not 4K says what is sharper and what is not: the text and graphics are, the video is only as sharp as the original. */
export function sizeNote(size: SizeOption): string {
  if (size.id === "2160" && !size.picture_fills) return "Text and graphics are drawn extra sharp. The video itself is only as sharp as the original. Files are about two to three times bigger than 1080p.";
  return SIZE_NOTES[size.id];
}

/** Whether a clip has 18+ parts (nudity or sexual content in its frames, as the model said). A clip made before they were recorded has none. */
export function hasMature(card: Card): boolean {
  return (card.mature?.length ?? 0) > 0;
}

/** The changes in a restyle bar, without what is as it was. Empty when nothing changed. */
export function restyleChanges(now: { layout: string; style: string; soundsOn: boolean; volume: number; musicOn: boolean; hookOn: boolean; blurOn: boolean; swears: SwearMode }, was: { soundsOn: boolean; volume: number; musicOn: boolean; hookOn: boolean; blurOn: boolean; swears: SwearMode }): RestyleOptions {
  const changes: RestyleOptions = {};
  if (now.layout) changes.layout = now.layout;
  if (now.style) changes.style = now.style;
  if (now.soundsOn !== was.soundsOn) changes.sounds_on = now.soundsOn;
  if (now.volume !== was.volume) changes.sounds_volume = now.volume;
  if (now.musicOn !== was.musicOn) changes.music = now.musicOn;
  if (now.hookOn !== was.hookOn) changes.hook = now.hookOn;
  if (now.blurOn !== was.blurOn) changes.blur_mature = now.blurOn;
  if (now.swears !== was.swears) changes.swears = now.swears;
  return changes;
}

/** The id `by` places on in `ids` from `id` (negative: back), stopping at the ends; the first or last when `id` is not in the list (or none is given). null when there are none. */
export function neighbour(ids: string[], id: string | null, by: number): string | null {
  if (ids.length === 0) return null;
  const at = id === null ? -1 : ids.indexOf(id);
  return ids[Math.min(ids.length - 1, Math.max(0, (at === -1 ? (by > 0 ? -1 : ids.length) : at) + by))] ?? null;
}
