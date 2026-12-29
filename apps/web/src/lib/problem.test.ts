import { describe, expect, it } from "vitest";
import { toProblem } from "./problem";

describe("toProblem", () => {
  it("passes the engine's problem through as it is", () => {
    const sent = { code: "key_refused", message: "Deepgram did not accept the key.", fix: "Check the key, or save a new one.", subject: "deepgram", detail: "HTTP 401" };
    expect(toProblem(sent)).toEqual(sent);
  });

  it("fills what is missing with nothing", () => {
    expect(toProblem({ code: "no_key", message: "No key." })).toEqual({ code: "no_key", message: "No key.", fix: null, subject: null, detail: null });
  });

  it("turns anything else into a plain message with the technical text under Details", () => {
    expect(toProblem(new Error("boom"))).toMatchObject({ code: "unexpected", message: "Something went wrong.", detail: "boom" });
    expect(toProblem("just text").detail).toBe("just text");
  });
});
