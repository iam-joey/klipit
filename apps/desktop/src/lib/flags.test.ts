import { afterEach, describe, expect, it, vi } from "vitest";
import { musicEnabled } from "./flags";

afterEach(() => vi.unstubAllEnvs());

describe("the music flag", () => {
  it("is off unless the build says VITE_CLIPKIT_MUSIC=1 (the public build has no music)", () => {
    vi.stubEnv("VITE_CLIPKIT_MUSIC", "");
    expect(musicEnabled()).toBe(false);
    vi.stubEnv("VITE_CLIPKIT_MUSIC", "1");
    expect(musicEnabled()).toBe(true);
  });
});
