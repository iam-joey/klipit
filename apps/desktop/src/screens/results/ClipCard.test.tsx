import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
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

describe("a clip card with a song to add in Instagram", () => {
  const song = {
    song: { title: "Locrian Dominant (Slowed)", artist: "Aloboi", slowed: true, start: "0:12", start_seconds: 12.4, exact: true },
    backup: { title: "CANTO DE LUNA", artist: "h6itam", slowed: false, start: "0:30", start_seconds: 30, exact: true },
    peak: "0:20",
    start_line: "Start the song at 0:12, so its big moment lands on your strongest line (0:20 into the clip).",
    volume: 45,
    text: "Song: Locrian Dominant (Slowed) - Aloboi",
  };

  it("names the song, the backup, where to start it and the volume, and copies the card", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const copy = vi.spyOn(bridge, "copyText").mockResolvedValue();
    render(
      <BridgeProvider bridge={bridge}>
        <ClipCard card={{ ...card, song }} ticked onTick={() => {}} />
      </BridgeProvider>,
    );
    expect(screen.getByText("Locrian Dominant (Slowed)")).toBeTruthy();
    expect(screen.getByText(/Backup: CANTO DE LUNA · h6itam \(start at 0:30\)/)).toBeTruthy();
    expect(screen.getByText("Start the song at 0:12, so its big moment lands on your strongest line (0:20 into the clip).")).toBeTruthy();
    expect(screen.getByText("Music volume about 45%; keep the original audio at 100%.")).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Copy the song for People change"));
    expect(copy).toHaveBeenCalledWith("Song: Locrian Dominant (Slowed) - Aloboi");
    expect(await screen.findByText("Copied")).toBeTruthy();
  });

  it("says plainly where the big moment lands when it cannot be on the strongest line, and has no backup line without a backup", () => {
    const line = "Start the song at 0:00. Its big moment then lands at 0:22 into the clip, before your strongest line (0:34).";
    show({}, { ...card, song: { ...song, backup: null, start_line: line } });
    expect(screen.getByText(line)).toBeTruthy();
    expect(screen.queryByText(/Backup/)).toBeNull();
  });

  it("has no song section for a clip with no music", () => {
    show({});
    expect(screen.queryByText("Add in Instagram")).toBeNull();
  });
});

describe("a clip card with an Instagram post", () => {
  const post = "Walking like you're late = as effective as Zoloft? 🚶\n\nSave this. 🔖\n\n🎙 Dr. Daniel Amen on The Raj Shamani Show\n\n#walking #podcastclips";

  function showPost(bridge = createMockBridge("cards", { fast: true, freeze: true }), shown: Card = { ...card, post, cover: "/v/covers/3-people.jpg", cover_version: 7 }) {
    render(
      <BridgeProvider bridge={bridge}>
        <ClipCard card={shown} videoKey="youtube-abc" ticked onTick={() => {}} />
      </BridgeProvider>,
    );
    return bridge;
  }

  it("shows the cover and the caption, copies the caption and saves the cover", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const copy = vi.spyOn(bridge, "copyText").mockResolvedValue();
    const save = vi.spyOn(bridge, "saveCover").mockResolvedValue(true);
    const made = vi.spyOn(bridge, "makeCover");
    showPost(bridge);
    expect(screen.getByAltText("Cover for People change").getAttribute("src")).toBe("/v/covers/3-people.jpg?v=7");
    expect(screen.getByText(/Save this\./)).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Copy the caption for People change"));
    expect(copy).toHaveBeenCalledWith(post);
    fireEvent.click(screen.getByLabelText("Save the cover for People change"));
    expect(save).toHaveBeenCalledWith("youtube-abc", "3-people", "People change - cover.jpg");
    expect(await screen.findByText("Saved")).toBeTruthy();
    // A cover that is made already is not made again.
    expect(made).not.toHaveBeenCalled();
  });

  it("makes the cover when the card has none, and shows it when it is ready", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const made = vi.spyOn(bridge, "makeCover").mockResolvedValue("/v/covers/new.jpg");
    showPost(bridge, { ...card, post, cover: null });
    expect(screen.getByText("Making the cover…")).toBeTruthy();
    expect((screen.getByLabelText("Save the cover for People change") as HTMLButtonElement).disabled).toBe(true);
    expect((await screen.findByAltText("Cover for People change")).getAttribute("src")).toContain("/v/covers/new.jpg");
    expect(made).toHaveBeenCalledWith("youtube-abc", "3-people");
  });

  it("says so when a clip has no caption yet, and does not offer to copy one", () => {
    showPost(undefined, { ...card, post: null, cover: "/v/covers/3-people.jpg" });
    expect(screen.getByText(/No caption yet/)).toBeTruthy();
    expect(screen.queryByLabelText("Copy the caption for People change")).toBeNull();
  });
});
