// Small helpers for the Home and Results screens: what is shown, in plain words.

import type { Card, JobView, RestyleOptions, SizeOption, SwearMode } from "../bridge/types";

/** Clips at this score or above start ticked. The engine decides; this is only for telling the person why. */

export function isActive(job: JobView | null | undefined): boolean {
  return job?.state === "queued" || job?.state === "running";
}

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

/** The cards to show: one category (or all) and a minimum score, best first. */
export function visibleCards(cards: Card[], category: string, minScore: number): Card[] {
  return cards.filter((card) => (category === "all" || card.category === category) && card.total >= minScore).sort((a, b) => b.total - a.total);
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

export const scoreText = (total: number) => total.toFixed(1);

const RECIPE_LABELS: Record<string, string> = { podcast_punch: "Podcast Punch", title_bar_podcast: "Title-Bar Podcast", dark_one_word: "Dark One-Word" };
/** A style preset as a person reads it: "podcast_punch" is "Podcast Punch"; one the app does not know is its name with spaces. */
export const recipeLabel = (name: string) => RECIPE_LABELS[name] ?? name.replace(/_/g, " ");

/** What each export size is, in a few plain words. */
export const SIZE_NOTES: Record<SizeOption["id"], string> = {
  "720": "Small and quick. Good for a first look.",
  "1080": "The usual size for Reels, TikTok and Shorts.",
  "2160": "Biggest and sharpest. Takes longest and makes large files.",
};

/** The changes in a restyle bar, without what is as it was. Empty when nothing changed. */
export function restyleChanges(now: { layout: string; style: string; soundsOn: boolean; volume: number; swears: SwearMode }, was: { soundsOn: boolean; volume: number; swears: SwearMode }): RestyleOptions {
  const changes: RestyleOptions = {};
  if (now.layout) changes.layout = now.layout;
  if (now.style) changes.style = now.style;
  if (now.soundsOn !== was.soundsOn) changes.sounds_on = now.soundsOn;
  if (now.volume !== was.volume) changes.sounds_volume = now.volume;
  if (now.swears !== was.swears) changes.swears = now.swears;
  return changes;
}
