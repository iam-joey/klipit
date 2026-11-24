import { describe, expect, it } from "vitest";
import type { AiCost, ModelChoice } from "../bridge/types";
import { aiLine, cheapest, costLines, listCost, modelLine, money, priceText, speechLine, tokens, usageLine } from "./cost";

const cost = (over: Partial<AiCost> = {}): AiCost => ({ calls: 9, unpriced_calls: 0, usd: 0.42, input_tokens: 38_000, output_tokens: 6_000, cache_read_tokens: 0, cache_write_tokens: 0, models: ["Sonnet 5.5"], included_in_plan: false, ...over });
const choice = (label: string, input: number | null, output = 0): ModelChoice => ({ id: label, label, note: "", older: false, price: input === null ? null : { id: label, label, input, output, cache_read: null } });

describe("cost words", () => {
  it("says money and tokens in short plain forms", () => {
    expect(money(0.42)).toBe("$0.42");
    expect(money(12.3)).toBe("$12.30");
    expect(money(0.001)).toBe("less than $0.01");
    expect(money(0)).toBe("$0.00");
    expect(tokens(950)).toBe("950");
    expect(tokens(38_000)).toBe("38k");
    expect(tokens(1_200_000)).toBe("1.2M");
    expect(tokens(2_000_000)).toBe("2M");
  });

  it("writes a price and marks the default and the cheapest", () => {
    expect(priceText({ id: "x", label: "X", input: 2, output: 10, cache_read: null })).toBe("$2 in / $10 out per 1M tokens");
    expect(priceText(null)).toBe("price not known");
    const menu = [choice("Sonnet", 2, 10), choice("Haiku", 0.1, 0.5)];
    expect(cheapest(menu)?.label).toBe("Haiku");
    expect(modelLine(menu[0], menu)).toBe("Sonnet: $2 in / $10 out per 1M tokens (default)");
    expect(modelLine(menu[1], menu)).toBe("Haiku: $0.10 in / $0.50 out per 1M tokens (cheapest)");
    // With no prices there is nothing to call cheapest or default.
    const codex = [choice("A", null), choice("B", null)];
    expect(cheapest(codex)).toBeNull();
    expect(modelLine(codex[0], codex)).toBe("A: price not known");
  });
});

describe("the cost line of a video", () => {
  it("says what it cost, with the model, the tokens and the cost of a clip", () => {
    expect(aiLine(cost(), 8)).toBe("AI cost for this video: $0.42 (Sonnet 5.5, 38k in, 6k out) · about $0.05 per clip");
    expect(aiLine(cost({ cache_read_tokens: 120_000 }), 0)).toBe("AI cost for this video: $0.42 (Sonnet 5.5, 158k in (120k cached), 6k out)");
  });

  it("counts everything sent to the model as input: new, saved to the cache and read from it", () => {
    expect(aiLine(cost({ input_tokens: 30, cache_write_tokens: 30_000, cache_read_tokens: 41_000, output_tokens: 37_000 }), 0)).toBe("AI cost for this video: $0.42 (Sonnet 5.5, 71k in (41k cached), 37k out)");
  });

  it("says a Claude plan includes it, and what it would have cost", () => {
    expect(aiLine(cost({ included_in_plan: true }), 8)).toBe("Included in your Claude plan. At API prices this would be $0.42 (Sonnet 5.5, 38k in, 6k out) · about $0.05 per clip");
  });

  it("says when the cost is not known or only partly known, and says nothing when the model was never asked", () => {
    expect(aiLine(cost({ usd: null, models: ["gpt-4o"] }), 3)).toMatch(/^AI cost for this video: not known, no price for this model \(gpt-4o, 38k in/);
    expect(aiLine(cost({ unpriced_calls: 2 }), 0)).toMatch(/: at least \$0\.42 \(/);
    expect(aiLine(null, 3)).toBeNull();
  });

  it("puts speech on its own line, only for a cloud service, as an estimate", () => {
    expect(speechLine({ service: "Deepgram", minutes: 48.2, usd: 0.2073 })).toBe("Speech (Deepgram, estimate): about $0.21 for 48 minutes of sound");
    expect(speechLine(null)).toBeNull();
    expect(costLines({ ai: cost(), speech: { service: "Deepgram", minutes: 60, usd: 0.258 } }, 5)).toHaveLength(2);
    expect(costLines({ ai: null, speech: null }, 5)).toEqual([]);
  });

  it("is small in the list of videos", () => {
    expect(listCost(cost())).toBe("$0.42 AI");
    expect(listCost(cost({ included_in_plan: true }))).toBe("$0.42 AI (in your plan)");
    expect(listCost(cost({ usd: null }))).toBeNull();
    expect(listCost(null)).toBeNull();
  });

  it("is one row of tokens and money in the usage section", () => {
    expect(usageLine({ usd: 3.1, input_tokens: 1_500_000, output_tokens: 20_000, cache_read_tokens: 12_000, cache_write_tokens: 3_000 } as never)).toBe("$3.10 · 1.5M in (12k cached), 20k out");
    expect(usageLine({ usd: null, input_tokens: 5, output_tokens: 1, cache_read_tokens: 0, cache_write_tokens: 0 } as never)).toBe("price not known · 5 in, 1 out");
  });
});
