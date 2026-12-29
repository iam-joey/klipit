import { describe, expect, it } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { needsSetup } from "./needsSetup";

describe("needsSetup", () => {
  it("is false on a Mac with a speech key and a signed-in Claude Code", async () => {
    expect(await needsSetup(createMockBridge("ready", { fast: true, freeze: true }))).toBe(false);
  });

  it("is true when Claude Code has been signed out", async () => {
    expect(await needsSetup(createMockBridge("signed_out", { fast: true, freeze: true }))).toBe(true);
  });

  it("is true when the speech key is gone and no speech model is downloaded", async () => {
    const bridge = createMockBridge("ready", { fast: true, freeze: true });
    await bridge.removeSpeechKey("deepgram");
    expect(await needsSetup(bridge)).toBe(true);
  });

  it("never keeps the app closed when the check itself fails", async () => {
    const bridge = createMockBridge("ready", { fast: true, freeze: true });
    bridge.speechSources = () => Promise.reject(new Error("no"));
    expect(await needsSetup(bridge)).toBe(false);
  });
});
