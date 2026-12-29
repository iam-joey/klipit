// What the screens say about boosting a reel: the amounts, the total in plain words, the limit, and what each stage of a boost means.

import type { Boost, BoostGoal, BoostStage } from "../bridge/boost";

export const DEFAULTS = { daily: 100, days: 2, country: "IN", ageMin: 18, ageMax: 34, goal: "profile_visits" as BoostGoal };

/** The goals, in the order shown; the first is the default. */
export const GOALS: { id: BoostGoal; label: string; hint: string }[] = [
  { id: "profile_visits", label: "Profile visits", hint: "People who tap through to your Instagram profile." },
  { id: "profile_engagement", label: "Followers and profile activity", hint: "People who follow you or do something on your profile. Use this if Meta does not allow profile visits for your ad account." },
  { id: "post_engagement", label: "Likes and comments on the reel", hint: "People who like, comment on, share or save this reel." },
];

/** The countries to choose from (the European Union is left out: Meta wants extra paperwork there). */
export const COUNTRIES: [string, string][] = [
  ["IN", "India"], ["US", "United States"], ["GB", "United Kingdom"], ["CA", "Canada"], ["AU", "Australia"], ["AE", "United Arab Emirates"], ["SA", "Saudi Arabia"],
  ["SG", "Singapore"], ["PK", "Pakistan"], ["BD", "Bangladesh"], ["NP", "Nepal"], ["LK", "Sri Lanka"], ["PH", "Philippines"], ["ID", "Indonesia"], ["MY", "Malaysia"],
  ["NG", "Nigeria"], ["ZA", "South Africa"], ["BR", "Brazil"], ["MX", "Mexico"], ["NZ", "New Zealand"],
];

export const countryName = (code: string) => COUNTRIES.find(([id]) => id === code)?.[1] ?? code;

/** "₹200", or "₹42.50" when the cents matter. */
export function moneyText(amount: number, currency: string, cents = false): string {
  const whole = Number.isInteger(amount) && !cents;
  try {
    return new Intl.NumberFormat("en-US", { style: "currency", currency, minimumFractionDigits: whole ? 0 : 2, maximumFractionDigits: whole ? 0 : 2 }).format(amount);
  } catch {
    return `${amount} ${currency}`;
  }
}

const days = (n: number) => `${n} ${n === 1 ? "day" : "days"}`;

/** The most a boost can cost: the daily amount times the days; null when either is not a whole number above nothing. */
export function totalOf(daily: number, daysCount: number): number | null {
  if (!Number.isInteger(daily) || !Number.isInteger(daysCount) || daily < 1 || daysCount < 1) return null;
  return daily * daysCount;
}

/** The sentence that says what the person agrees to. */
export function totalWords(daily: number, daysCount: number, currency: string): string | null {
  const total = totalOf(daily, daysCount);
  return total === null ? null : `You'll spend at most ${moneyText(total, currency)} over ${days(daysCount)}.`;
}

export interface BoostForm {
  daily: number;
  days: number;
  country: string;
  ageMin: number;
  ageMax: number;
}

/** The first thing wrong with a boost as asked, in plain words; null when it can go ahead. The engine checks all of this again. */
export function problemWith(form: BoostForm, cap: number | null, currency: string, mostDays: number): string | null {
  const total = totalOf(form.daily, form.days);
  if (!Number.isInteger(form.daily) || form.daily < 1) return "Type a daily amount of at least 1, as a whole number.";
  if (!Number.isInteger(form.days) || form.days < 1 || form.days > mostDays) return `A boost runs for 1 to ${mostDays} days.`;
  if (cap === null) return `Set the most you will ever spend on one boost first, in ${currency}.`;
  if (total !== null && total > cap) return `That is up to ${moneyText(total, currency)}, over your limit of ${moneyText(cap, currency)} per boost. Lower the amount or the days, or raise the limit.`;
  if (!Number.isInteger(form.ageMin) || !Number.isInteger(form.ageMax) || form.ageMin < 18 || form.ageMax > 65 || form.ageMin > form.ageMax) return "Ages must be between 18 and 65, the first not above the second.";
  return null;
}

/** A fresh key for a dialog: submitting twice with it is one boost. */
export function newKey(): string {
  const random = typeof crypto !== "undefined" && "randomUUID" in crypto ? crypto.randomUUID() : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
  return `boost-${random}`;
}

export const STAGE_WORDS: Record<BoostStage, string> = {
  creating: "Setting up…",
  failed: "Could not start",
  in_review: "In review",
  running: "Running",
  paused: "Paused",
  finished: "Finished",
  rejected: "Rejected",
  needs_payment: "Needs a payment method",
  stopped: "Stopped",
  problem: "Needs attention",
};

/** Still going or waiting: the reel cannot be boosted again until it is over. */
export const isOpenBoost = (boost: Boost) => ["creating", "in_review", "running", "paused", "needs_payment", "problem"].includes(boost.stage);

/** "₹100 a day for 2 days · India, ages 18–34 · Profile visits". */
export function planWords(boost: Boost): string {
  const goal = GOALS.find((goal) => goal.id === boost.goal)?.label ?? boost.goal;
  return `${moneyText(boost.daily, boost.currency)} a day for ${days(boost.days)} · ${boost.countries.map(countryName).join(", ")}, ages ${boost.age_min}–${boost.age_max} · ${goal}`;
}

/** The numbers of a boost, each only when Meta gave it. */
export function resultWords(boost: Boost): string[] {
  const n = boost.numbers;
  if (!n) return [];
  const words = [`Spent ${moneyText(n.spend, boost.currency, true)} of ${moneyText(boost.total, boost.currency)}`, `${n.reach.toLocaleString("en-US")} ${n.reach === 1 ? "person" : "people"} reached`];
  if (n.results !== null) words.push(`${n.results.toLocaleString("en-US")} ${n.result_label}`);
  if (n.cost_per_result !== null) words.push(`${moneyText(n.cost_per_result, boost.currency, true)} per result`);
  return words;
}

/** The newest boost first. */
export const newestFirst = (boosts: Boost[]) => [...boosts].sort((a, b) => b.created_at - a.created_at || (a.id < b.id ? 1 : -1));
