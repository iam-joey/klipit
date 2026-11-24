// What the AI cost, in the words the screens use. The numbers come from the engine (crates/engine/src/costs.rs); nothing here
// adds them up. All amounts are API prices: a Claude plan is not charged them, and the screens say so.

import type { AiCost, ModelChoice, ModelUsage, Price, SpeechCost, UsagePeriod, VideoCost } from "../bridge/types";

/** US dollars for a person: "$0.42", "$12.30", "less than $0.01". */
export function money(usd: number): string {
  if (usd > 0 && usd < 0.005) return "less than $0.01";
  return `$${usd.toFixed(2)}`;
}

/** A price per million tokens without cents when there are none: "$2", "$0.10", "$0.50". */
function rate(usd: number): string {
  return Number.isInteger(usd) ? `$${usd}` : `$${usd.toFixed(2)}`;
}

/** Tokens in short form: 950, "38k", "1.2M". */
export function tokens(count: number): string {
  if (count >= 1_000_000) return `${(count / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
  if (count >= 1_000) return `${Math.round(count / 1_000)}k`;
  return String(count);
}

/** "$2 in / $10 out per 1M tokens", or "price not known". */
export function priceText(price: Price | null): string {
  return price ? `${rate(price.input)} in / ${rate(price.output)} out per 1M tokens` : "price not known";
}

/** The cheapest model of a menu (input and output rates added), when at least two have a price. */
export function cheapest(models: ModelChoice[]): ModelChoice | null {
  const priced = models.filter((choice) => choice.price);
  if (priced.length < 2) return null;
  const total = (choice: ModelChoice) => choice.price!.input + choice.price!.output;
  return priced.reduce((best, choice) => (total(choice) < total(best) ? choice : best));
}

/** One line of a model menu: "Sonnet 5.5: $2 in / $10 out per 1M tokens (default, cheapest)". */
export function modelLine(choice: ModelChoice, models: ModelChoice[]): string {
  const marks = [choice === models[0] && choice.price ? "default" : null, choice === cheapest(models) ? "cheapest" : null].filter(Boolean);
  return `${choice.label}: ${priceText(choice.price)}${marks.length ? ` (${marks.join(", ")})` : ""}`;
}

function tokenWords(cost: { input_tokens: number; output_tokens: number; cache_read_tokens: number }): string {
  const cached = cost.cache_read_tokens > 0 ? `, ${tokens(cost.cache_read_tokens)} cached` : "";
  return `${tokens(cost.input_tokens)} tokens in, ${tokens(cost.output_tokens)} out${cached}`;
}

/** The line for the top of a video's results; null when the model was not asked anything. `clips` is how many it made. */
export function aiLine(cost: AiCost | null, clips: number): string | null {
  if (!cost) return null;
  const detail = `(${[...cost.models, tokenWords(cost)].join(", ")})`;
  if (cost.usd === null) return `AI cost for this video: not known, no price for this model ${detail}`;
  const amount = `${cost.unpriced_calls > 0 ? "at least " : ""}${money(cost.usd)}`;
  const perClip = clips > 0 ? ` · about ${money(cost.usd / clips)} per clip` : "";
  return cost.included_in_plan ? `Included in your Claude plan. At API prices this would be ${amount} ${detail}${perClip}` : `AI cost for this video: ${amount} ${detail}${perClip}`;
}

/** The speech line, which is only there when a cloud service made the transcript. */
export function speechLine(cost: SpeechCost | null): string | null {
  return cost ? `Speech (${cost.service}, estimate): about ${money(cost.usd)} for ${Math.round(cost.minutes)} minutes of sound` : null;
}

export const costLines = (cost: VideoCost, clips: number): string[] => [aiLine(cost.ai, clips), speechLine(cost.speech)].filter((line): line is string => line !== null);

/** The small cost in the list of past videos; null when nothing is known. */
export function listCost(cost: AiCost | null): string | null {
  if (!cost || cost.usd === null) return null;
  return `${cost.unpriced_calls > 0 ? "at least " : ""}${money(cost.usd)} AI${cost.included_in_plan ? " (in your plan)" : ""}`;
}

/** One row of the Usage section: "$3.10 · 1.5M tokens in, 20k out, 12k cached". */
export function usageLine(period: UsagePeriod | ModelUsage): string {
  const usd = period.usd === null ? "price not known" : money(period.usd);
  return `${usd} · ${tokenWords(period)}`;
}
