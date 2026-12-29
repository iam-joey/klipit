import { describe, expect, it } from "vitest";
import type { QuickLook } from "../bridge/types";
import { lookSource, lookSummary } from "./look";

const look: QuickLook = {
  clip: "3-people-change",
  file: "/videos/youtube-abc/drafts/3-people-change/draft.mp4",
  version: "0a1b2c3d4e5f6071",
  seconds: 42.3,
  width: 540,
  height: 960,
  pieces: 16,
  made: 1,
  bases_made: 0,
  captions_redrawn: false,
  sound_kept: true,
  unchanged: false,
  timings: { captions: 0, sound: 0, pieces: 0.54, join: 0.1, total: 0.86 },
};

describe("the quick look", () => {
  it("is played from the same file with the version in the address, so that a new picture is asked for", () => {
    const bridge = { assetUrl: (path: string) => `asset://localhost${path}` };
    const first = lookSource(bridge, look);
    const next = lookSource(bridge, { ...look, version: "ffffffffffffffff" });
    expect(first).toBe("asset://localhost/videos/youtube-abc/drafts/3-people-change/draft.mp4?v=0a1b2c3d4e5f6071");
    expect(next.split("?")[0]).toBe(first.split("?")[0]);
    expect(next).not.toBe(first);
  });

  it("says in a few words what was done", () => {
    expect(lookSummary(look)).toBe("Updated in 0.9 s (1 of 16 pieces)");
    expect(lookSummary({ ...look, unchanged: true, made: 0 })).toBe("Nothing changed");
  });
});
