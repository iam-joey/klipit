import { describe, expect, it } from "vitest";
import type { Card } from "../bridge/types";
import { categoriesOf, formatClock, parseClock, relativeDate, restyleChanges, visibleCards } from "./results";

const card = (id: string, total: number, category: string): Card => ({
  id, title: id, total, category, category_label: category, reason: "", scores: null, seconds: 30, risky: false, doubtful_words: 0, length_note: null,
  preview: null, preview_version: 0, poster: null, layout: "auto", style: "bold", sounds_on: false, swears: "show", ticked: total >= 7, exported: [],
});

describe("results helpers", () => {
  it("writes and reads clock times", () => {
    expect(formatClock(247)).toBe("4:07");
    expect(formatClock(3750)).toBe("1:02:30");
    expect(parseClock("1:30")).toBe(90);
    expect(parseClock("90")).toBe(90);
    expect(parseClock("1:02:30")).toBe(3750);
    expect(parseClock("  ")).toBeNull();
    expect(parseClock("soon")).toBeNaN();
  });

  it("says how long ago in words", () => {
    const now = 1_700_000_000;
    expect(relativeDate(now - 100, now)).toBe("Today");
    expect(relativeDate(now - 86400 * 1.5, now)).toBe("Yesterday");
    expect(relativeDate(now - 86400 * 3, now)).toBe("3 days ago");
  });

  it("filters by category and minimum score, best first", () => {
    const cards = [card("a", 6.1, "funny"), card("b", 8.4, "fail"), card("c", 7.2, "funny")];
    expect(visibleCards(cards, "all", 0).map((c) => c.id)).toEqual(["b", "c", "a"]);
    expect(visibleCards(cards, "funny", 7).map((c) => c.id)).toEqual(["c"]);
    expect(categoriesOf(cards).map((c) => c.id)).toEqual(["funny", "fail"]);
  });

  it("sends only what changed in a restyle", () => {
    const was = { soundsOn: false, volume: 1, swears: "show" as const };
    expect(restyleChanges({ layout: "", style: "", soundsOn: false, volume: 1, swears: "show" }, was)).toEqual({});
    expect(restyleChanges({ layout: "auto", style: "glow", soundsOn: true, volume: 1, swears: "show" }, was)).toEqual({ layout: "auto", style: "glow", sounds_on: true });
    expect(restyleChanges({ layout: "", style: "", soundsOn: false, volume: 1, swears: "star_bleep" }, was)).toEqual({ swears: "star_bleep" });
  });
});
