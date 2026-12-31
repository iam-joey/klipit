// SECURITY-REVIEW-wire.md. The test states what must hold; it fails until fixed.
import { describe, expect, it } from "vitest";
import { cleanAddress } from "./scrub";

describe("error reports of the editor over the real API", () => {
  it("L1: do not carry an edit's id in the address of a request", () => {
    const edit = "0123456789abcdef0123456789abcdef";
    for (const url of [`${location.origin}/api/edits/${edit}`, `/api/edits/${edit}/media`]) expect(cleanAddress(url)).not.toContain(edit);
  });
});
