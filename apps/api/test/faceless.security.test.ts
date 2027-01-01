// SECURITY-REVIEW-faceless.md, M1 and M2. The picture filter is the engine's, which is not built: what can be held to
// account now is the contract it will be built from. These state what must hold; they fail until it does.
import { describe, expect, it } from "vitest";
import contract from "../../../docs/phase3-faceless.md?raw";

/** The text from `start` to `end`, which must both be there. */
const between = (start: string, end: string): string => {
  const from = contract.indexOf(start);
  const to = contract.indexOf(end, from + start.length);
  expect([start, from >= 0, end, to >= 0]).toEqual([start, true, end, true]);
  return contract.slice(from, to);
};

describe("what may reach the image prompt (docs/phase3-faceless.md)", () => {
  it("M1: descriptions the pictures step writes itself are filtered before anything is drawn", () => {
    // The voice step filters before these exist, so the pictures step has to say that it filters them.
    expect(between("3. `pictures`:", "4. `render`:")).toMatch(/filter/i);
  });

  it("M2: addresses are refused, like real people and brands", () => {
    expect(between("## Safety", "## Engine")).toMatch(/address/i);
  });
});
