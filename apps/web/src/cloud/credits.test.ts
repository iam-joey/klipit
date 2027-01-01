import { describe, expect, it } from "vitest";
import { editMinutes } from "./credits";

describe("what credits buy", () => {
  it("is whole minutes of Edit my video, 12 credits each, and nothing under one", () => {
    expect(editMinutes(100)).toBe("about 8 minutes of “Edit my video”");
    expect(editMinutes(12)).toBe("about 1 minute of “Edit my video”");
    expect(editMinutes(11)).toBeNull();
    expect(editMinutes(-5)).toBeNull();
  });
});
