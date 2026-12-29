import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../../bridge/mock";
import type { Card, QuickLook } from "../../bridge/types";
import { BridgeProvider } from "../../context";
import { ClipCard } from "./ClipCard";

const card = { id: "3-people", title: "People change", total: 5.6, shown: 8, label: "Banger", category: "funny", category_label: "Funny", reason: "x", scores: null, seconds: 42, preview: "/v/previews/3.mp4", preview_version: 3, poster: null, exported: [], doubtful_words: 0, risky: false, length_note: null } as unknown as Card;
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

describe("a clip card with 18+ parts", () => {
  const range = { start: 21340.5, end: 21345, kind: "nudity", reason: "A character is shown unclothed in a cutscene." };

  it("has an 18+ badge that names what is shown and says the parts are blurred", () => {
    show({}, { ...card, mature: [range], blur_mature: true });
    const badge = screen.getByText("18+");
    expect(badge.getAttribute("title")).toContain("A character is shown unclothed in a cutscene.");
    expect(badge.getAttribute("title")).toContain("Blurred in the reel.");
  });

  it("says when the blur is off, and has no badge for a clip with no 18+ part or one made before they were recorded", () => {
    show({}, { ...card, mature: [range], blur_mature: false });
    expect(screen.getByText("18+").getAttribute("title")).toContain("the blur is off");
    cleanup();
    show({}, { ...card, mature: [], blur_mature: false });
    expect(screen.queryByText("18+")).toBeNull();
    cleanup();
    show({});
    expect(screen.queryByText("18+")).toBeNull();
  });
});

describe("a clip card with a song to add in Instagram", () => {
  const song = {
    song: { title: "Locrian Dominant (Slowed)", artist: "Aloboi", start: "0:12", start_seconds: 12.4, exact: true },
    backup: { title: "CANTO DE LUNA", artist: "h6itam", start: "0:30", start_seconds: 30, exact: true },
    peak: "0:20",
    start_line: "Start the song at 0:12, so its big moment lands on your strongest line (0:20 into the clip).",
    volume: 45,
    text: "Song: Locrian Dominant (Slowed) - Aloboi",
  };

  it("shows the song on one line with where to start it and the volume, keeps the rest for Details, and copies the card", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const copy = vi.spyOn(bridge, "copyText").mockResolvedValue();
    render(
      <BridgeProvider bridge={bridge}>
        <ClipCard card={{ ...card, song }} ticked onTick={() => {}} />
      </BridgeProvider>,
    );
    const line = screen.getByRole("group", { name: "Song to add in Instagram for People change" });
    expect(line.querySelector(".song-line")?.textContent).toBe("♪ Locrian Dominant (Slowed) — Aloboi · start 0:12 · 45%");
    // The backup and the sentences are not shown until Details is pressed.
    expect(screen.queryByText(/Backup/)).toBeNull();
    expect(screen.queryByText(/keep the original audio/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.getByText(/Backup: CANTO DE LUNA · h6itam \(start at 0:30\)/)).toBeTruthy();
    expect(screen.getByText("Start the song at 0:12, so its big moment lands on your strongest line (0:20 into the clip).")).toBeTruthy();
    expect(screen.getByText("Music volume about 45%; keep the original audio at 100%.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Hide details" }));
    expect(screen.queryByText(/Backup/)).toBeNull();
    fireEvent.click(screen.getByLabelText("Copy the song for People change"));
    expect(copy).toHaveBeenCalledWith("Song: Locrian Dominant (Slowed) - Aloboi");
    expect(await screen.findByText("Copied")).toBeTruthy();
  });

  it("says plainly where the big moment lands when it cannot be on the strongest line, and has no backup line without a backup", () => {
    const line = "Start the song at 0:00. Its big moment then lands at 0:22 into the clip, before your strongest line (0:34).";
    show({}, { ...card, song: { ...song, backup: null, start_line: line } });
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.getByText(line)).toBeTruthy();
    expect(screen.queryByText(/Backup/)).toBeNull();
  });

  it("has no song tab for a clip with no music", () => {
    show({});
    expect(screen.queryByRole("tab", { name: "Song" })).toBeNull();
    expect(screen.queryByLabelText("Song to add in Instagram for People change")).toBeNull();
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
    expect(screen.getByText(/Save this\./)).toBeTruthy();
    fireEvent.click(screen.getByLabelText("Copy the caption for People change"));
    expect(copy).toHaveBeenCalledWith(post);
    fireEvent.click(screen.getByRole("tab", { name: "Cover" }));
    expect(screen.getByAltText("Cover for People change").getAttribute("src")).toBe("/v/covers/3-people.jpg?v=7");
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
    fireEvent.click(screen.getByRole("tab", { name: "Cover" }));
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

describe("a clip card keeps its caption, cover and song in tabs, one open at a time", () => {
  const post = "A caption.";
  const song = { song: { title: "Song One", artist: "Ann", start: "0:12", start_seconds: 12, exact: true }, backup: null, peak: "0:20", start_line: "Start.", volume: 30, text: "Song: Song One - Ann" };

  function showAll(extra: Partial<Card> = {}) {
    render(
      <BridgeProvider bridge={createMockBridge("cards", { fast: true, freeze: true })}>
        <ClipCard card={{ ...card, post, song, cover: "/v/covers/3-people.jpg", ...extra }} videoKey="youtube-abc" ticked onTick={() => {}} />
      </BridgeProvider>,
    );
  }

  it("opens the caption first and shows only the panel of the tab that is selected", () => {
    showAll();
    expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual(["Caption", "Cover", "Song"]);
    expect(screen.getByRole("tab", { name: "Caption" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getAllByRole("tabpanel")).toHaveLength(1);
    expect(screen.getByText("A caption.")).toBeTruthy();
    expect(screen.queryByLabelText("Save the cover for People change")).toBeNull();
    fireEvent.click(screen.getByRole("tab", { name: "Song" }));
    expect(screen.getByRole("tab", { name: "Song" }).getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("tab", { name: "Caption" }).getAttribute("aria-selected")).toBe("false");
    expect(screen.queryByText("A caption.")).toBeNull();
    expect(screen.getByLabelText("Copy the song for People change")).toBeTruthy();
  });

  it("moves between the tabs with the arrow keys", () => {
    showAll();
    fireEvent.keyDown(screen.getByRole("tab", { name: "Caption" }), { key: "ArrowRight" });
    expect(screen.getByRole("tab", { name: "Cover" }).getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(screen.getByRole("tab", { name: "Cover" }), { key: "ArrowLeft" });
    fireEvent.keyDown(screen.getByRole("tab", { name: "Caption" }), { key: "ArrowLeft" });
    expect(screen.getByRole("tab", { name: "Song" }).getAttribute("aria-selected")).toBe("true");
  });

  it("has no tabs for a clip with nothing to show", () => {
    show({});
    expect(screen.queryByRole("tablist")).toBeNull();
  });
});

describe("the Check captions chip", () => {
  const doubtful = { ...card, doubtful_words: 3 } as Card;

  it("explains itself and, when the clip can be edited with chat, opens the chat on press", () => {
    const chat = vi.fn();
    render(
      <BridgeProvider bridge={createMockBridge("cards", { fast: true, freeze: true })}>
        <ClipCard card={doubtful} ticked onTick={() => {}} onChat={chat} />
      </BridgeProvider>,
    );
    const chip = screen.getByRole("button", { name: /^Check captions: 3 words the speech model was not sure of/ });
    expect(chip.getAttribute("title")).toContain("Edit with chat can fix the wording");
    fireEvent.click(chip);
    expect(chat).toHaveBeenCalledOnce();
  });

  it("is a plain chip with the explanation while the clip cannot be edited, and is not there when nothing is doubtful", () => {
    show({}, doubtful);
    expect(screen.getByText("Check captions").getAttribute("title")).toContain("3 words the speech model was not sure of");
    expect(screen.queryByRole("button", { name: /Check captions/ })).toBeNull();
  });
});

describe("the preview of a clip shows the whole upright picture", () => {
  it("fits the video in a 9:16 box without cropping, on the card and in full screen", () => {
    const css = readFileSync(resolve(__dirname, "../../ui/styles.css"), "utf8");
    const rule = (selector: string) => css.slice(css.indexOf(`${selector} {`), css.indexOf("}", css.indexOf(`${selector} {`)));
    expect(rule(".clip-media")).toMatch(/aspect-ratio:\s*9\s*\/\s*16/);
    expect(rule(".clip-media video,\n.clip-media img")).toMatch(/object-fit:\s*contain/);
    expect(rule(".clip-media video:fullscreen,\n.clip-media video:-webkit-full-screen")).toMatch(/object-fit:\s*contain/);
    expect(css).not.toMatch(/\.clip-media[^{]*\{[^}]*object-fit:\s*cover/);
  });
});

describe("the score of a clip says how it came about", () => {
  const scored = {
    ...card,
    total: 5.0,
    shown: 6.6,
    label: "Good",
    scores: { hook: 7, moment: 8, stands_alone: 6, energy: 5, share: 6 },
    adjustments: [
      { points: 0.4, reason: "Opens with a quote, which did well in hit podcast reels" },
      { points: -0.3, reason: "The liveliest moment comes only at the very end" },
    ],
  } as Card;

  it("opens the five ratings, what moved the score with its sign and the honest line, and Escape puts it away", () => {
    show({}, scored);
    expect(screen.queryByRole("group", { name: "How the score of People change was worked out" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /^Score 6\.6 out of 10/ }));
    const pop = screen.getByRole("group", { name: "How the score of People change was worked out" });
    expect(pop.textContent).toContain("Makes sense alone");
    expect(within(pop).getAllByRole("progressbar")).toHaveLength(5);
    const moves = within(within(pop).getByLabelText("What moved the score")).getAllByRole("listitem").map((item) => item.textContent);
    expect(moves).toEqual(["+0.4Opens with a quote, which did well in hit podcast reels", "−0.3The liveliest moment comes only at the very end"]);
    expect(pop.textContent).toContain("Claude's judgment of the clip's hook, whether it stands alone, the moment, how shareable it is and its energy. It is not real views, which depend a lot on your page and audience.");
    expect(pop.textContent).toContain("Weak under 5 · Good 5–6.9 · Strong 7–7.9 · Banger 8 and up.");
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("group", { name: "How the score of People change was worked out" })).toBeNull();
  });

  it("shows only what is known: no list of moves for a clip made before they were kept, and the line even without ratings", () => {
    show({}, { ...scored, adjustments: [] });
    fireEvent.click(screen.getByRole("button", { name: /^Score 6\.6 out of 10/ }));
    expect(screen.queryByLabelText("What moved the score")).toBeNull();
    expect(screen.getByLabelText("The five scores")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /^Score 6\.6 out of 10/ }));
    show({}, { ...scored, scores: null, adjustments: undefined });
    fireEvent.click(screen.getAllByRole("button", { name: /^Score 6\.6 out of 10/ })[1]);
    expect(screen.getAllByText(/It is not real views, which depend a lot on your page and audience/)).toHaveLength(1);
  });

  it("shows the label beside the score that is shown, not the raw total", () => {
    show({}, scored);
    const chip = screen.getByRole("button", { name: /^Score 6\.6 out of 10, Good/ });
    expect(chip.textContent).toBe("6.6 / 10 · Good");
    expect(screen.queryByText(/5\.0/)).toBeNull();
  });

  it("opens on pointing at the chip too", () => {
    show({}, scored);
    fireEvent.mouseEnter(screen.getByRole("button", { name: /^Score 6\.6/ }).parentElement!);
    expect(screen.getByRole("group", { name: "How the score of People change was worked out" })).toBeTruthy();
  });
});
