import { describe, expect, it } from "vitest";
import { addSample, approxSize, formatBytes, minutesLeft, minutesLeftText, ordinal, percent, shortPath, tookText } from "./format";

describe("sizes", () => {
  it("writes bytes the way people read them", () => {
    expect(formatBytes(574_000_000)).toBe("574 MB");
    expect(formatBytes(1_230_000_000)).toBe("1.2 GB");
    expect(formatBytes(12_000)).toBe("12 KB");
  });

  it("says a model is about 0.6 GB, as the Setup screen does", () => {
    expect(approxSize(574)).toBe("about 0.6 GB");
    expect(approxSize(150)).toBe("about 150 MB");
  });
});

describe("minutes left", () => {
  const total = 600_000_000;

  it("is worked out from the recent speed", () => {
    // 10 MB a second, with 540 MB to go: 54 seconds, which rounds up to a minute.
    expect(minutesLeft([{ at: 0, done: 0 }, { at: 6000, done: 60_000_000 }], 60_000_000, total)).toBe(1);
    // 1 MB a second, 540 MB to go: 9 minutes.
    expect(minutesLeft([{ at: 0, done: 0 }, { at: 60_000, done: 60_000_000 }], 60_000_000, total)).toBe(9);
  });

  it("waits for enough to judge by", () => {
    expect(minutesLeft([], 0, total)).toBeNull();
    expect(minutesLeft([{ at: 0, done: 5 }], 5, total)).toBeNull();
    expect(minutesLeft([{ at: 0, done: 5 }, { at: 100, done: 9 }], 9, total)).toBeNull();
    expect(minutesLeft([{ at: 0, done: 5 }, { at: 5000, done: 5 }], 5, total)).toBeNull();
  });

  it("forgets what is older than a few seconds and a download that started again", () => {
    let samples = addSample([], { at: 0, done: 100 });
    samples = addSample(samples, { at: 5000, done: 200 });
    samples = addSample(samples, { at: 20_000, done: 300 });
    expect(samples).toEqual([{ at: 20_000, done: 300 }]);
    // Back to a lower number means a new download: the old readings no longer mean anything.
    expect(addSample([{ at: 0, done: 900 }], { at: 1000, done: 10 })).toEqual([{ at: 1000, done: 10 }]);
  });

  it("is said in words", () => {
    expect(minutesLeftText(12)).toBe("About 12 minutes left");
    expect(minutesLeftText(1)).toBe("About 1 minute left");
    expect(minutesLeftText(0)).toBe("Less than a minute left");
    expect(minutesLeftText(null)).toBe("Working out the time left…");
  });

  it("gives a percentage that never passes 100", () => {
    expect(percent(50, 200)).toBe(25);
    expect(percent(300, 200)).toBe(100);
    expect(percent(5, 0)).toBe(0);
  });
});

describe("how long finding the clips took", () => {
  it("is said in minutes, then hours, and under a minute for a quick one", () => {
    expect(tookText(20)).toBe("Took under a minute");
    expect(tookText(754)).toBe("Took 13 min");
    expect(tookText(3600)).toBe("Took 1 h");
    expect(tookText(3900)).toBe("Took 1 h 5 min");
  });
});

describe("ordinal", () => {
  it("writes a place in line the way people say it", () => {
    expect([1, 2, 3, 4, 10, 11, 12, 13, 21, 22, 23, 101, 111].map(ordinal)).toEqual(["1st", "2nd", "3rd", "4th", "10th", "11th", "12th", "13th", "21st", "22nd", "23rd", "101st", "111th"]);
  });
});

describe("shortPath", () => {
  it("leaves a short path as it is and leaves out the middle of a long one, keeping where it is and its own name", () => {
    expect(shortPath("/Users/you/Movies/Clipkit/Sleep")).toBe("/Users/you/Movies/Clipkit/Sleep");
    const long = "/Users/you/Movies/Clipkit/How to Get a Deeper Voice, Improve Voice Quality & Speak Confidently";
    const short = shortPath(long);
    expect(short).toHaveLength(56);
    expect(short.startsWith("/Users/you/Movies/")).toBe(true);
    expect(short).toContain("…");
    expect(short.endsWith("Speak Confidently")).toBe(true);
  });
});
