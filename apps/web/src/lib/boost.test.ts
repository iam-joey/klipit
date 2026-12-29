import { describe, expect, it } from "vitest";
import type { Boost } from "../bridge/boost";
import { isOpenBoost, moneyText, planWords, problemWith, resultWords, totalOf, totalWords } from "./boost";

const form = { daily: 100, days: 2, country: "IN", ageMin: 18, ageMax: 34 };

const boost = (patch: Partial<Boost> = {}): Boost => ({
  id: "b1", key: "k", post_id: "p", media_id: "m", account: "a", username: "podcastpage", ad_account: "act_1", currency: "INR", goal: "profile_visits", daily: 100, days: 2, total: 200, countries: ["IN"], age_min: 18, age_max: 34,
  stage: "running", reason: null, created_at: 1, start_at: 1, end_at: 2, numbers: null, last_checked: 0, final_read: false, leftovers: [], ...patch,
});

describe("what a boost costs, in words", () => {
  it("says the most it can cost in plain words", () => {
    expect(totalWords(100, 2, "INR")).toBe("You'll spend at most ₹200 over 2 days.");
    expect(totalWords(250, 1, "INR")).toBe("You'll spend at most ₹250 over 1 day.");
    expect(totalWords(5, 3, "USD")).toBe("You'll spend at most $15 over 3 days.");
  });

  it("gives no total for an amount that is not a whole number above nothing", () => {
    for (const [daily, days] of [[0, 2], [100, 0], [10.5, 2], [100, 1.5], [Number.NaN, 2], [-5, 2]]) expect(totalOf(daily, days), `${daily} x ${days}`).toBeNull();
    expect(totalWords(0, 2, "INR")).toBeNull();
  });

  it("writes a currency it does not know without failing", () => {
    expect(moneyText(200, "ZZZZ")).toBe("200 ZZZZ");
    expect(moneyText(42.5, "INR", true)).toBe("₹42.50");
  });
});

describe("the limit", () => {
  it("lets a boost up to the limit and refuses one over it", () => {
    expect(problemWith(form, 500, "INR", 30)).toBeNull();
    expect(problemWith({ ...form, daily: 250 }, 500, "INR", 30)).toBeNull();
    expect(problemWith({ ...form, daily: 251 }, 500, "INR", 30)).toContain("over your limit of ₹500");
  });

  it("wants a limit to be set first when there is none", () => {
    expect(problemWith(form, null, "USD", 30)).toContain("Set the most you will ever spend");
  });

  it("checks the days and the ages", () => {
    expect(problemWith({ ...form, days: 31 }, 100000, "INR", 30)).toContain("1 to 30 days");
    expect(problemWith({ ...form, ageMin: 13 }, 500, "INR", 30)).toContain("Ages");
    expect(problemWith({ ...form, ageMin: 40, ageMax: 30 }, 500, "INR", 30)).toContain("Ages");
    expect(problemWith({ ...form, daily: 0 }, 500, "INR", 30)).toContain("at least 1");
  });
});

describe("a boost in words", () => {
  it("describes the plan", () => {
    expect(planWords(boost())).toBe("₹100 a day for 2 days · India, ages 18–34 · Profile visits");
  });

  it("lists the numbers Meta gave, and only those", () => {
    expect(resultWords(boost())).toEqual([]);
    const words = resultWords(boost({ numbers: { spend: 83.2, reach: 6100, impressions: 9700, clicks: 240, results: 188, result_label: "profile visits", cost_per_result: 0.44, taken_at: 1 } }));
    expect(words).toEqual(["Spent ₹83.20 of ₹200", "6,100 people reached", "188 profile visits", "₹0.44 per result"]);
    const none = resultWords(boost({ numbers: { spend: 0, reach: 0, impressions: 0, clicks: 0, results: null, result_label: "x", cost_per_result: null, taken_at: 1 } }));
    expect(none).toEqual(["Spent ₹0.00 of ₹200", "0 people reached"]);
  });

  it("knows which boosts are still open", () => {
    for (const stage of ["creating", "in_review", "running", "paused", "needs_payment", "problem"] as const) expect(isOpenBoost(boost({ stage })), stage).toBe(true);
    for (const stage of ["failed", "finished", "rejected", "stopped"] as const) expect(isOpenBoost(boost({ stage })), stage).toBe(false);
  });
});
