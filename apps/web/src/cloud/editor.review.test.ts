// SECURITY-REVIEW-editor.md. Each test states what must hold; they fail until fixed.
import { describe, expect, it } from "vitest";
import { cleanAddress } from "./scrub";

describe("error reports and analytics on the editor's page", () => {
  it("L1: do not carry the video's id in the address", () => {
    const job = "0123456789abcdef0123456789abcdef";
    expect(cleanAddress(`${location.origin}/edit/${job}/1`)).not.toContain(job);
    expect(cleanAddress(`/edit/${job}/2?x=1`)).not.toContain(job);
  });
});
