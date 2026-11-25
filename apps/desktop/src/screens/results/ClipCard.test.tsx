import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { createMockBridge } from "../../bridge/mock";
import type { Card, QuickLook } from "../../bridge/types";
import { BridgeProvider } from "../../context";
import { ClipCard } from "./ClipCard";

const card = { id: "3-people", title: "People change", total: 8, category: "funny", category_label: "Funny", reason: "x", scores: null, seconds: 42, preview: "/v/previews/3.mp4", preview_version: 3, poster: null, exported: [], doubtful_words: 0, risky: false, length_note: null } as unknown as Card;
const look: QuickLook = { clip: "3-people", file: "/v/drafts/3-people/draft.mp4", version: "abc", seconds: 42, width: 540, height: 960, pieces: 16, made: 1, bases_made: 0, captions_redrawn: false, sound_kept: true, unchanged: false, timings: { captions: 0, sound: 0, pieces: 0.2, join: 0.1, total: 0.4 } };

function show(extra: { edited?: boolean; look?: QuickLook }, shown: Card = card) {
  render(
    <BridgeProvider bridge={createMockBridge("cards", { fast: true, freeze: true })}>
      <ClipCard card={shown} ticked onTick={() => {}} {...extra} />
    </BridgeProvider>,
  );
}

describe("a clip card after the chat changed the clip", () => {
  it("plays the card's own preview until there is a quick look, then plays the look, with its version in the address", () => {
    show({ edited: true });
    expect(screen.getByLabelText("Preview of People change").getAttribute("src")).toBe("/v/previews/3.mp4?v=3");
  });

  it("plays the quick look of the clip as it is now", () => {
    show({ edited: true, look });
    expect(screen.getByLabelText("Quick look at People change with your changes").getAttribute("src")).toBe("/v/drafts/3-people/draft.mp4?v=abc");
    expect(screen.queryByLabelText("Preview of People change")).toBeNull();
  });
});

describe("a clip card says how the clip was picked", () => {
  it("shows its length kind and the style it has", () => {
    show({}, { ...card, length_kind: "short", recipe: "podcast_punch" });
    expect(screen.getByText("Short · Podcast Punch")).toBeTruthy();
  });

  it("shows just the length kind while it has no style, and nothing for a clip from before", () => {
    show({}, { ...card, length_kind: "long", recipe: null });
    expect(screen.getByText("Long")).toBeTruthy();
  });

  it("has no badge for a clip made before the length was recorded", () => {
    show({});
    expect(screen.queryByText(/^(Short|Long)/)).toBeNull();
  });
});
