import { describe, expect, it } from "vitest";
import type { Card } from "../bridge/types";
import { jobView, steps } from "../test-jobs";
import { categoriesOf, formatClock, hasMature, isWaiting, parseClock, relativeDate, restyleChanges, sizeNote, stepName, visibleCards, waitingText } from "./results";

const card = (id: string, total: number, category: string): Card => ({
  id, title: id, total, shown: total, label: "", category, category_label: category, reason: "", scores: null, seconds: 30, risky: false, doubtful_words: 0, length_note: null,
  preview: null, preview_version: 0, poster: null, layout: "auto", style: "bold", sounds_on: false, music_on: false, hook_on: false, mature: [], blur_mature: false, swears: "show", ticked: total >= 7, exported: [],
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
    // The minimum is on the score that is shown; the order is the raw total's, which the engine ranks by.
    const stretched = [{ ...card("x", 5.0, "funny"), shown: 6.1 }, { ...card("y", 5.6, "funny"), shown: 7.0 }];
    expect(visibleCards(stretched, "all", 7).map((c) => c.id)).toEqual(["y"]);
    expect(visibleCards(stretched, "all", 6).map((c) => c.id)).toEqual(["y", "x"]);
    expect(categoriesOf(cards).map((c) => c.id)).toEqual(["funny", "fail"]);
  });

  it("sends only what changed in a restyle", () => {
    const was = { soundsOn: false, volume: 1, musicOn: true, hookOn: true, blurOn: true, swears: "show" as const };
    expect(restyleChanges({ layout: "", style: "", soundsOn: false, volume: 1, musicOn: true, hookOn: true, blurOn: true, swears: "show" }, was)).toEqual({});
    expect(restyleChanges({ layout: "auto", style: "glow", soundsOn: true, volume: 1, musicOn: true, hookOn: true, blurOn: true, swears: "show" }, was)).toEqual({ layout: "auto", style: "glow", sounds_on: true });
    expect(restyleChanges({ layout: "", style: "", soundsOn: false, volume: 1, musicOn: true, hookOn: true, blurOn: true, swears: "star_bleep" }, was)).toEqual({ swears: "star_bleep" });
    // The music is sent only when the switch is not where it started: off for clips with songs, on for clips with none.
    expect(restyleChanges({ layout: "", style: "", soundsOn: false, volume: 1, musicOn: false, hookOn: true, blurOn: true, swears: "show" }, was)).toEqual({ music: false });
    expect(restyleChanges({ layout: "", style: "", soundsOn: false, volume: 1, musicOn: true, hookOn: true, blurOn: true, swears: "show" }, { ...was, musicOn: false })).toEqual({ music: true });
    expect(restyleChanges({ layout: "", style: "", soundsOn: false, volume: 1, musicOn: false, hookOn: true, blurOn: true, swears: "show" }, { ...was, musicOn: false })).toEqual({});
  });

  it("sends the hook only when its switch is not where it started, on its own or with the rest", () => {
    const was = { soundsOn: false, volume: 1, musicOn: true, hookOn: true, blurOn: true, swears: "show" as const };
    const now = { layout: "", style: "", soundsOn: false, volume: 1, musicOn: true, blurOn: true, swears: "show" as const };
    expect(restyleChanges({ ...now, hookOn: true }, was)).toEqual({});
    expect(restyleChanges({ ...now, hookOn: false }, was)).toEqual({ hook: false });
    expect(restyleChanges({ ...now, hookOn: true }, { ...was, hookOn: false })).toEqual({ hook: true });
    expect(restyleChanges({ ...now, hookOn: false }, { ...was, hookOn: false })).toEqual({});
    expect(restyleChanges({ ...now, style: "glow", musicOn: false, hookOn: false }, was)).toEqual({ style: "glow", music: false, hook: false });
  });
});

describe("the 18+ blur in a restyle", () => {
  it("knows a clip has 18+ parts only when it lists some, and a clip made before they were recorded has none", () => {
    const range = { start: 10, end: 12, kind: "nudity", reason: "bare" };
    expect(hasMature({ ...card("a", 8, "funny"), mature: [range], blur_mature: true })).toBe(true);
    expect(hasMature({ ...card("a", 8, "funny"), mature: [] })).toBe(false);
    const before = card("a", 8, "funny");
    delete before.mature;
    expect(hasMature(before)).toBe(false);
  });

  it("sends the blur only when its switch is not where it started, on its own or with the rest", () => {
    const was = { soundsOn: false, volume: 1, musicOn: true, hookOn: true, blurOn: true, swears: "show" as const };
    const now = { layout: "", style: "", soundsOn: false, volume: 1, musicOn: true, hookOn: true, swears: "show" as const };
    expect(restyleChanges({ ...now, blurOn: true }, was)).toEqual({});
    expect(restyleChanges({ ...now, blurOn: false }, was)).toEqual({ blur_mature: false });
    expect(restyleChanges({ ...now, blurOn: true }, { ...was, blurOn: false })).toEqual({ blur_mature: true });
    expect(restyleChanges({ ...now, blurOn: false }, { ...was, blurOn: false })).toEqual({});
    expect(restyleChanges({ ...now, style: "glow", hookOn: false, blurOn: false }, was)).toEqual({ style: "glow", hook: false, blur_mature: false });
  });
});

describe("waitingText", () => {
  const behind = { place: 2, behind: "Big interview" };

  it("says what a find is waiting for, by the first step that is not done", () => {
    expect(waitingText(jobView({ state: "queued", steps: steps(0, true), waiting: behind }))).toBe("Waiting in line — starts when “Big interview” finishes getting its video and transcript (2nd in line).");
    expect(waitingText(jobView({ steps: steps(2, true), waiting: { place: 3, behind: "Big interview" } }))).toBe("Downloaded and written down. Waiting to pick clips — starts when “Big interview” finishes picking (3rd in line).");
    expect(waitingText(jobView({ steps: steps(3, true), waiting: behind }))).toBe("Clips picked. Waiting to make them — starts when “Big interview” finishes (2nd in line).");
  });

  it("is plainer for the jobs that only render, and for a job about to start", () => {
    expect(waitingText(jobView({ kind: "restyle", state: "queued", waiting: behind }))).toBe("Waiting in line — starts when “Big interview” finishes (2nd in line).");
    expect(waitingText(jobView({ state: "queued", waiting: null }))).toBe("Waiting to start.");
  });

  it("is nothing for a job that is working or has ended", () => {
    expect(waitingText(jobView())).toBeNull();
    expect(waitingText(jobView({ state: "done", waiting: null }))).toBeNull();
    expect(isWaiting(jobView({ waiting: behind }))).toBe(true);
    expect(stepName(jobView({ steps: steps(2) }))).toBe("Picking clips");
  });
});

describe("sizeNote", () => {
  it("says in plain words that 4K of a video that is not 4K has sharper text and graphics but a video only as sharp as the original", () => {
    const real = { id: "2160" as const, label: "4K" as const, is_default: false, picture_fills: true };
    expect(sizeNote(real)).toBe("Biggest and sharpest. Takes longest and makes large files.");
    const soft = sizeNote({ ...real, picture_fills: false });
    expect(soft).toMatch(/text and graphics are drawn extra sharp/i);
    expect(soft).toMatch(/only as sharp as the original/);
    expect(sizeNote({ id: "1080", label: "1080p", is_default: true, picture_fills: true })).toMatch(/Reels/);
  });
});
