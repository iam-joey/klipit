// Every way the engine can say a job failed has words of its own on the website. The engine's codes are read from its
// source, so that a new one fails here until it is given words.
import { describe, expect, it } from "vitest";
import problem from "../../../crates/engine/src/problem.rs?raw";
import modalApp from "../../../deploy/modal/app.py?raw";
import orchestrator from "../../../deploy/modal/orchestrator.py?raw";
import runner from "../../../deploy/modal/runner.py?raw";
import { failureWords, NOT_OUR_FAULT, OURS_ALONE } from "../src/failures";

const found = (text: string, pattern: RegExp) => [...text.matchAll(pattern)].map((match) => match[1]!);

/** `enum Code` of the engine's problem.rs, as serde writes it. */
const engine = found(/pub enum Code \{([\s\S]*?)\n\}/.exec(problem)![1]!, /^ {4}([A-Z][A-Za-z]*),/gm).map((name) =>
  name.replace(/(?<!^)[A-Z]/g, "_$&").toLowerCase(),
);
/** What the Modal glue says on its own. "unauthorized" answers a request and is no job's failure. */
const glue = [...found(runner + modalApp, /failed\("([a-z_]+)"/g), ...found(orchestrator, /"code": "([a-z_]+)"/g)].filter((code) => code !== "unauthorized");
/** Failures the engine does not run a step again for. */
const final = found(/^FINAL = \{([\s\S]*?)\}/m.exec(orchestrator)![1]!, /"([a-z_]+)"/g);

describe("why a job failed", () => {
  it("reads the engine's codes", () => {
    expect(engine).toContain("subscribers_only");
    expect(engine.length).toBeGreaterThan(30);
    expect(glue).toEqual(expect.arrayContaining(["crashed", "out_of_memory", "took_too_long"]));
    expect(final).toContain("private");
  });

  it.each([...new Set([...engine, ...glue, ...final])])("has website text for %s", (code) => {
    expect(failureWords(code).code).toBe(code);
  });

  it("does not offer to try a video again that reached its spending limit, and the engine does not either", () => {
    const { message, fix } = failureWords("spend_limit");
    expect(`${message} ${fix}`).not.toMatch(/try again/i);
    expect(final).toContain("spend_limit");
  });

  it("puts each on the video or on us", () => {
    expect(NOT_OUR_FAULT).toEqual(expect.arrayContaining(["too_long", "private", "too_long_for_credits"]));
    expect(OURS_ALONE).toEqual(expect.arrayContaining(["no_space", "service_down", "unexpected"]));
    for (const code of ["spend_limit", "took_too_long", "crashed"]) expect([...NOT_OUR_FAULT, ...OURS_ALONE]).not.toContain(code);
  });
});
