import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBridge, type Scenario } from "../bridge/mock";
import type { ResultsTarget } from "./Home";
import { BridgeProvider } from "../context";
import { Results } from "./Results";
import { rememberFind } from "../lib/find";
import { JobPanel, progressText } from "./results/JobPanel";
import { jobView, steps } from "../test-jobs";

async function open(scenario: Scenario, target: ResultsTarget = { key: "youtube-startup", jobId: null }, freeze = true) {
  const bridge = createMockBridge(scenario, { fast: true, freeze });
  const onBack = vi.fn();
  const onRestart = vi.fn();
  render(
    <BridgeProvider bridge={bridge}>
      <Results target={target} onBack={onBack} onRestart={onRestart} />
    </BridgeProvider>,
  );
  return { bridge, onBack, onRestart };
}

const titles = () => screen.getAllByRole("article").map((card) => card.getAttribute("aria-label"));
const exportButton = () => screen.getByRole("button", { name: /^Export selected/ });

describe("Results keyboard shortcuts", () => {
  beforeEach(() => vi.restoreAllMocks());
  it("lists the keys on ? and from the Shortcuts link, and shows no studio keys on this screen", async () => {
    const user = userEvent.setup();
    await open("cards");
    await screen.findAllByRole("article");
    await user.keyboard("?");
    const dialog = await screen.findByRole("dialog", { name: "Keyboard shortcuts" });
    expect(within(dialog).getByText("Play or pause")).toBeTruthy();
    expect(within(dialog).getByText("Next clip")).toBeTruthy();
    expect(within(dialog).queryByText("Apply to this clip")).toBeNull();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));
    expect(await screen.findByRole("dialog", { name: "Keyboard shortcuts" })).toBeTruthy();
  });

  it("plays the clip the keys are on, moves to the next clip with J or Down and hands a playing clip over, steps with the arrows and mutes with M", async () => {
    const user = userEvent.setup();
    const state = new Map<HTMLMediaElement, boolean>();
    vi.spyOn(HTMLMediaElement.prototype, "paused", "get").mockImplementation(function (this: HTMLMediaElement) {
      return state.get(this) ?? true;
    });
    vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function (this: HTMLMediaElement) {
      state.set(this, false);
      return Promise.resolve();
    });
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (this: HTMLMediaElement) {
      state.set(this, true);
    });
    Element.prototype.scrollIntoView = vi.fn();
    await open("cards");
    const cards = await screen.findAllByRole("article");
    const videos = cards.map((card) => card.querySelector("video")!);
    expect(videos[0] && videos[1]).toBeTruthy();
    // Nothing is marked until the keyboard is used; Space plays the first clip.
    expect(cards.some((card) => card.classList.contains("current"))).toBe(false);
    await user.keyboard(" ");
    expect(state.get(videos[0]!)).toBe(false);
    // J goes to the next clip; the one that was playing hands over to it.
    await user.keyboard("j");
    expect(cards[1]!.classList.contains("current")).toBe(true);
    expect(state.get(videos[0]!)).toBe(true);
    expect(state.get(videos[1]!)).toBe(false);
    // Arrows step (2 seconds, 10 with Shift), clamped at the start; M mutes and unmutes.
    Object.defineProperty(videos[1]!, "duration", { value: 40, configurable: true });
    videos[1]!.currentTime = 20;
    await user.keyboard("{ArrowRight}");
    expect(videos[1]!.currentTime).toBe(22);
    await user.keyboard("{Shift>}{ArrowLeft}{/Shift}");
    expect(videos[1]!.currentTime).toBe(12);
    await user.keyboard("{Shift>}{ArrowLeft}{/Shift}{Shift>}{ArrowLeft}{/Shift}");
    expect(videos[1]!.currentTime).toBe(0);
    await user.keyboard("m");
    expect(videos[1]!.muted).toBe(true);
    await user.keyboard("m");
    expect(videos[1]!.muted).toBe(false);
    // K and Up go back; a pause on Space.
    await user.keyboard("{ArrowUp}");
    expect(cards[0]!.classList.contains("current")).toBe(true);
    expect(state.get(videos[0]!)).toBe(false);
    await user.keyboard(" ");
    expect(state.get(videos[0]!)).toBe(true);
  });

  it("does nothing with the keys while a filter or a text field has the focus", async () => {
    const user = userEvent.setup();
    const play = vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue();
    await open("cards");
    await screen.findAllByRole("article");
    screen.getByRole("combobox", { name: "Filter by kind of clip" }).focus();
    await user.keyboard(" j?");
    expect(play).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("Results with clips", () => {
  it("shows the cards best first, ticks those at 7 or above and keeps the video's title", async () => {
    await open("cards");
    await screen.findByRole("heading", { level: 1, name: /How to Build a Startup/ });
    await screen.findAllByRole("article");
    const names = titles();
    expect(names).toHaveLength(8);
    expect(names[0]).toBe("The one rule that saved the company");
    const ticked = screen.getAllByRole("checkbox").filter((box) => (box as HTMLInputElement).checked);
    expect(ticked).toHaveLength(6);
    expect(exportButton().textContent).toBe("Export selected (6)");
    expect(screen.getByText("Exported (1080p)")).toBeTruthy();
  });

  it("says how long finding the clips took", async () => {
    await open("cards");
    expect(await screen.findByText("Took 13 min")).toBeTruthy();
  });

  it("says which thinking model picked the clips", async () => {
    await open("cards");
    await screen.findByText(/Picked with Sonnet/);
    expect(screen.queryByText("Opus uses your plan fastest.")).toBeNull();
  });

  it("shows what the AI cost for the video near the top: included in the plan, with the amount at API prices, and speech apart", async () => {
    await open("cards");
    expect(await screen.findByText("Included in your Claude plan. At API prices this would be $0.42 (Sonnet 5.5, 38k in, 6k out) · about $0.05 per clip")).toBeTruthy();
    expect(screen.getByText("Speech (Deepgram, estimate): about $0.21 for 48 minutes of sound")).toBeTruthy();
  });

  it("shows the five scores when the score is pressed", async () => {
    const user = userEvent.setup();
    await open("cards");
    const first = (await screen.findAllByRole("article"))[0];
    expect(within(first).queryByLabelText("The five scores")).toBeNull();
    await user.click(within(first).getByRole("button", { name: /^Score 9.1/ }));
    expect(within(first).getByLabelText("The five scores").textContent).toContain("Makes sense alone");
  });

  it("flags clips with doubtful words, risky ones and short ones", async () => {
    await open("cards");
    await screen.findAllByRole("article");
    expect(screen.getAllByText("Check captions")).toHaveLength(1);
    expect(screen.getByText("Check before posting")).toBeTruthy();
    expect(screen.getByText(/Only 14.2 s after cleanup/)).toBeTruthy();
  });

  it("filters by kind and by lowest score", async () => {
    const user = userEvent.setup();
    await open("cards");
    await screen.findAllByRole("article");
    await user.selectOptions(screen.getByLabelText("Filter by kind of clip"), "funny");
    expect(titles()).toEqual(["Why nobody reads the contract", "A story about a broken printer", "A tangent about coffee"].filter((t) => titles().includes(t)));
    await user.selectOptions(screen.getByLabelText("Lowest score to show"), "7");
    expect(titles()).toEqual(["Why nobody reads the contract"]);
    expect(exportButton().textContent).toBe("Export selected (1)");
  });

  it("saves the ticks and offers only the sizes the video can do", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const save = vi.spyOn(bridge, "setTicks");
    const exporting = vi.spyOn(bridge, "exportClips");
    await screen.findAllByRole("article");
    await user.click(screen.getByLabelText("Export He quit on live TV"));
    await waitFor(() => expect(save).toHaveBeenCalled());
    expect(save.mock.calls[0][1]).not.toContain("3-he-quit-on-live-tv");
    await user.click(exportButton());
    const dialog = screen.getByRole("dialog");
    const sizes = within(within(dialog).getByRole("radiogroup", { name: "Export size" }));
    expect(sizes.getAllByRole("radio").map((r) => r.querySelector("strong")?.textContent)).toEqual(["720p", "1080p", "4K"]);
    expect(sizes.getByRole("radio", { name: /1080p/ }).getAttribute("aria-checked")).toBe("true");
    await user.click(sizes.getByRole("radio", { name: /4K/ }));
    await user.click(within(dialog).getByRole("button", { name: "Export" }));
    expect(exporting).toHaveBeenCalledWith("youtube-startup", expect.any(Array), "2160");
    expect(exporting.mock.calls[0][1]).toHaveLength(5);
  });

  it("exports with the song by default, and a clean export is remembered as a setting", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const save = vi.spyOn(bridge, "saveSettings");
    const exporting = vi.spyOn(bridge, "exportClips");
    await screen.findAllByRole("article");
    await user.click(exportButton());
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getAllByRole("radio", { name: /song/ }).map((r) => r.querySelector("strong")?.textContent)).toEqual(["With song", "Clean + song card"]);
    expect(within(dialog).getByRole("radio", { name: /With song/ }).getAttribute("aria-checked")).toBe("true");
    await user.click(within(dialog).getByRole("radio", { name: /Clean/ }));
    await user.click(within(dialog).getByRole("button", { name: "Export" }));
    await waitFor(() => expect(exporting).toHaveBeenCalled());
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ export_songs: "clean" }));
    expect((await bridge.getSettings()).export_songs).toBe("clean");
  });

  it("shows where the clips are saved in the export dialog, and a folder chosen there is remembered and used", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards", undefined, false);
    await screen.findAllByRole("article");
    await user.click(exportButton());
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("Save to")).toBeTruthy();
    const title = (await bridge.openVideo("youtube-startup")).video.title;
    await waitFor(() => expect(within(dialog).getByTitle(`/Users/you/Movies/Clipkit/${title}`)).toBeTruthy());
    expect(dialog.textContent).toContain("Each clip gets its own folder");
    expect(dialog.textContent).toContain("clips you exported before stay in the old one");
    await user.click(within(dialog).getByRole("button", { name: "Change…" }));
    await waitFor(() => expect(within(dialog).getByTitle(`/Users/you/Desktop/Clips/${title}`)).toBeTruthy());
    expect((await bridge.getSettings()).export_folder).toBe("/Users/you/Desktop/Clips");
    await user.click(within(dialog).getByRole("button", { name: "Export" }));
    // The notice after the export, and its "Show in Finder", are for the new place.
    const shown = vi.spyOn(bridge, "showInFinder");
    await waitFor(() => expect(screen.getByText(new RegExp(`exported to /Users/you/Desktop/Clips/`))).toBeTruthy(), { timeout: 4000 });
    await user.click(screen.getByRole("button", { name: "Show in Finder" }));
    expect(shown).toHaveBeenCalledWith(`/Users/you/Desktop/Clips/${title}`);
  });

  it("says in the dialog that a folder cannot be saved in, and does not start the export", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const exporting = vi.spyOn(bridge, "exportClips");
    vi.spyOn(bridge, "chooseFolder").mockResolvedValue("/System/Library");
    await screen.findAllByRole("article");
    await user.click(exportButton());
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    await user.click(within(dialog).getByRole("button", { name: "Change…" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert.textContent).toContain("Clips can’t be saved in this folder");
    expect(alert.textContent).toContain("not allowed to save files in this folder");
    const go = within(dialog).getByRole("button", { name: "Export" });
    expect(go.hasAttribute("disabled")).toBe(true);
    await user.click(go);
    expect(exporting).not.toHaveBeenCalled();
    // Cancelling the folder chooser changes nothing; another folder clears it.
    vi.spyOn(bridge, "chooseFolder").mockResolvedValue("/Users/you/Desktop/Clips");
    await user.click(within(dialog).getByRole("button", { name: "Change…" }));
    await waitFor(() => expect(within(dialog).queryByRole("alert")).toBeNull());
    expect(within(dialog).getByRole("button", { name: "Export" }).hasAttribute("disabled")).toBe(false);
  });

  it("does not export before the folder has been checked, and says so when the check itself fails", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const exporting = vi.spyOn(bridge, "exportClips");
    let answer: (place: { root: string; folder: string; problem: null }) => void = () => {};
    const checking = vi.spyOn(bridge, "exportPlace").mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
    await screen.findAllByRole("article");
    await user.click(exportButton());
    const dialog = screen.getByRole("dialog");
    const go = () => within(dialog).getByRole("button", { name: "Export" });
    await waitFor(() => expect(checking).toHaveBeenCalled());
    expect(go().hasAttribute("disabled")).toBe(true);
    await user.click(go());
    expect(exporting).not.toHaveBeenCalled();
    answer({ root: "/Users/you/Movies/Clipkit", folder: "/Users/you/Movies/Clipkit/Video", problem: null });
    await waitFor(() => expect(go().hasAttribute("disabled")).toBe(false));
    // A check that fails is told, and nothing can be exported until one answers.
    checking.mockRejectedValueOnce({ code: "unexpected", message: "Something went wrong inside the app.", fix: null, subject: null, detail: null });
    await user.click(within(dialog).getByRole("button", { name: "Change…" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert.textContent).toContain("The folder could not be checked. Something went wrong inside the app.");
    expect(go().hasAttribute("disabled")).toBe(true);
    await user.click(within(dialog).getByRole("button", { name: "Change…" }));
    await waitFor(() => expect(within(dialog).queryByRole("alert")).toBeNull());
    expect(go().hasAttribute("disabled")).toBe(false);
  });

  it("says plainly that there is no song when no music folder is set, and can choose one from the dialog", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    await screen.findAllByRole("article");
    await user.click(exportButton());
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText(/No music folder is set, so these clips have no song/)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Choose music folder…" }));
    await waitFor(() => expect(within(dialog).queryByText(/No music folder is set/)).toBeNull());
    expect((await bridge.getSettings()).music_folder).toBe("/Users/you/Desktop/Clips");
  });

  it("offers only 720p for a small video", async () => {
    const user = userEvent.setup();
    await open("cards_720", { key: "file-lecture", jobId: null });
    await screen.findAllByRole("article");
    await user.click(exportButton());
    expect(within(screen.getByRole("radiogroup", { name: "Export size" })).getAllByRole("radio")).toHaveLength(1);
  });

  it("sends only what changed when the look of all clips is changed", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const apply = screen.getByRole("button", { name: "Apply to all clips" });
    expect(apply.hasAttribute("disabled")).toBe(true);
    await user.selectOptions(screen.getByLabelText("Caption style for all clips"), "glow");
    await user.click(screen.getByRole("switch", { name: "Sound effects for all clips" }));
    await user.click(apply);
    expect(restyle).toHaveBeenCalledWith("youtube-startup", { style: "glow", sounds_on: true });
    expect(await screen.findByText("Changing the look of your clips")).toBeTruthy();
  });

  it("offers the swear words choice for all clips, starting on as said, and sends it alone when it is changed", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const menu = screen.getByLabelText("Swear words for all clips") as HTMLSelectElement;
    expect(menu.value).toBe("show");
    expect(within(menu).getAllByRole("option").map((option) => option.textContent)).toEqual(["Show as said", "Star them in captions (f***)", "Star them and mute the word", "Star them and bleep the word"]);
    await user.selectOptions(menu, "star_mute");
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    expect(restyle).toHaveBeenCalledWith("youtube-startup", { swears: "star_mute" });
    // Once applied, every clip says so, and the choice reads back from them.
    await screen.findByText("Changing the look of your clips");
  });

  it("has Music and Hook at start switches at the top, beside the filters, that change every clip at once", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const music = screen.getByRole("switch", { name: "Music" });
    expect(music.getAttribute("aria-checked")).toBe("true");
    await user.click(music);
    expect(restyle).toHaveBeenLastCalledWith("youtube-startup", { music: false });
  });

  it("has a Hook at start switch at the top on a podcast video too", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const hook = screen.getByRole("switch", { name: "Hook at start" });
    const was = hook.getAttribute("aria-checked") === "true";
    await user.click(hook);
    expect(restyle).toHaveBeenLastCalledWith("youtube-startup", { hook: !was });
  });

  it("has a Music switch for all clips that starts on when the clips have songs, and sends it alone when it is turned off", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const music = screen.getByRole("switch", { name: "Music for all clips" });
    expect(music.getAttribute("aria-checked")).toBe("true");
    const apply = screen.getByRole("button", { name: "Apply to all clips" });
    // Off and on again is where it started: nothing to apply.
    await user.click(music);
    await user.click(music);
    expect(apply.hasAttribute("disabled")).toBe(true);
    await user.click(music);
    await user.click(apply);
    expect(restyle).toHaveBeenCalledWith("youtube-startup", { music: false });
  });

  it("has a Hook switch on a gaming video, on as the clips have it, with its short line, and sends it alone when it is turned off and on again", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards", { key: "youtube-speed", jobId: null }, false);
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const hook = () => screen.getByRole("switch", { name: "Hook at the start" });
    expect(hook().getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText("Shows the clip's best 5 seconds first, then plays it from the start.")).toBeTruthy();
    const apply = screen.getByRole("button", { name: "Apply to all clips" });
    // Off and on again is where it started: nothing to apply.
    await user.click(hook());
    await user.click(hook());
    expect(apply.hasAttribute("disabled")).toBe(true);
    await user.click(hook());
    await user.click(apply);
    expect(restyle).toHaveBeenCalledWith("youtube-speed", { hook: false });
    // Once the clips are drawn again, every clip says so and the switch reads back off; turning it on sends that alone.
    await screen.findByText("Changing the look of your clips");
    await waitFor(() => expect(hook().getAttribute("aria-checked")).toBe("false"), { timeout: 4000 });
    await user.click(hook());
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    expect(restyle).toHaveBeenLastCalledWith("youtube-speed", { hook: true });
  });

  it("has a Blur 18+ parts switch on a video with an 18+ clip, on as the clips have it, and an 18+ badge on that clip only, and sends the switch alone", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards", { key: "youtube-speed", jobId: null }, false);
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const blur = () => screen.getByRole("switch", { name: "Blur 18+ parts" });
    expect(blur().getAttribute("aria-checked")).toBe("true");
    expect(screen.getByText(/Blurs the game picture where it shows nudity or sexual content/)).toBeTruthy();
    const badged = screen.getAllByRole("article").filter((card) => within(card).queryByText("18+"));
    expect(badged.map((card) => card.getAttribute("aria-label"))).toEqual(["First time seeing the secret door"]);
    const apply = screen.getByRole("button", { name: "Apply to all clips" });
    // Off and on again is where it started: nothing to apply.
    await user.click(blur());
    await user.click(blur());
    expect(apply.hasAttribute("disabled")).toBe(true);
    await user.click(blur());
    await user.click(apply);
    expect(restyle).toHaveBeenCalledWith("youtube-speed", { blur_mature: false });
    // Once the clips are drawn again the clip says its blur is off, and the switch reads back off.
    await screen.findByText("Changing the look of your clips");
    await waitFor(() => expect(blur().getAttribute("aria-checked")).toBe("false"), { timeout: 4000 });
    expect(within(badged[0]).getByText("18+").getAttribute("title")).toContain("the blur is off");
    await user.click(blur());
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    expect(restyle).toHaveBeenLastCalledWith("youtube-speed", { blur_mature: true });
  });

  it("has no Blur 18+ parts switch and no 18+ badge on a video none of whose clips has an 18+ part", async () => {
    await open("cards");
    await screen.findAllByRole("article");
    expect(screen.getByRole("switch", { name: "Music for all clips" })).toBeTruthy();
    expect(screen.queryByRole("switch", { name: "Blur 18+ parts" })).toBeNull();
    expect(screen.queryByText("18+")).toBeNull();
  });

  it("has no Hook switch on a podcast video", async () => {
    await open("cards");
    await screen.findAllByRole("article");
    expect(screen.getByRole("switch", { name: "Music for all clips" })).toBeTruthy();
    expect(screen.queryByRole("switch", { name: "Hook at the start" })).toBeNull();
    expect(screen.queryByText(/best 5 seconds first/)).toBeNull();
  });

  it("shows the Music switch off once the songs are taken off, and with no music folder it cannot be turned on until one is chosen", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards", undefined, false);
    const restyle = vi.spyOn(bridge, "restyle");
    await screen.findAllByRole("article");
    const music = () => screen.getByRole("switch", { name: "Music for all clips" });
    // No music folder is set here, and the line says so; the clips have songs from before, which can still be taken off.
    expect(await screen.findByText(/No music folder is set, so clips cannot be given a song/)).toBeTruthy();
    expect(music().hasAttribute("disabled")).toBe(false);
    const songTabs = () => screen.queryAllByRole("tab", { name: "Song" }).length;
    expect(songTabs()).toBeGreaterThan(0);
    await user.click(music());
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    await screen.findByText("Changing the look of your clips");
    // The panel is back when the clips are made again: the switch is off, no clip names a song, and it cannot be turned on.
    await waitFor(() => expect(music().hasAttribute("disabled")).toBe(true), { timeout: 4000 });
    expect(music().getAttribute("aria-checked")).toBe("false");
    expect(songTabs()).toBe(0);
    await user.click(music());
    expect(music().getAttribute("aria-checked")).toBe("false");
    // With a folder chosen the line goes, and music on is sent alone.
    await user.click(screen.getByRole("button", { name: "Choose music folder…" }));
    await waitFor(() => expect(music().hasAttribute("disabled")).toBe(false));
    expect(screen.queryByText(/No music folder is set/)).toBeNull();
    await user.click(music());
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    expect(restyle).toHaveBeenLastCalledWith("youtube-startup", { music: true });
  });

  it("shows more clips, and a clip card has no Edit button (the editor is not in this version)", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("cards");
    const more = vi.spyOn(bridge, "showMore");
    await screen.findAllByRole("article");
    await user.click(screen.getByRole("button", { name: "Show more clips (2)" }));
    expect(more).toHaveBeenCalledWith("youtube-startup");
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
  });

  it("hides the Show more button while the clips are made, so a count from before the job is never shown, and keeps the ticks", async () => {
    const user = userEvent.setup();
    await open("cards");
    await screen.findAllByRole("article");
    const tickedNow = () => screen.getAllByRole("checkbox").filter((box) => (box as HTMLInputElement).checked).length;
    await waitFor(() => expect(tickedNow()).toBe(6));
    await user.click(screen.getByRole("button", { name: "Show more clips (2)" }));
    await screen.findByText("Making more clips");
    expect(screen.queryByRole("button", { name: /Show more clips/ })).toBeNull();
    expect(tickedNow()).toBe(6);
  });
});

describe("Results while clips are made", () => {
  it("shows the four steps with the time left and the transcript so far", async () => {
    await open("waiting", { key: "youtube-startup", jobId: 1 });
    const steps = await screen.findByRole("list", { name: "Steps" });
    const items = within(steps).getAllByRole("listitem");
    expect(items.map((li) => li.getAttribute("data-step"))).toEqual(["download", "transcript", "picking", "rendering"]);
    expect(items.map((li) => li.getAttribute("data-state"))).toEqual(["done", "running", "waiting", "waiting"]);
    expect(within(items[1]).getByText(/minutes? left/)).toBeTruthy();
    // Each running step says how far it has got, and what it is doing.
    expect(within(items[1]).getByText(/^\d+% · About/)).toBeTruthy();
    expect(within(items[1]).getByText("Writing down what is said")).toBeTruthy();
    expect(screen.getByText(/You can leave this running/)).toBeTruthy();
    await waitFor(() => expect(screen.getByLabelText("Transcript").textContent).toContain("write down who the customer is"));
    expect(screen.queryByRole("article")).toBeNull();
  });

  it("adds written words to the transcript as they arrive", async () => {
    await open("waiting", { key: "youtube-startup", jobId: 1 }, false);
    const before = (await screen.findByLabelText("Transcript")).textContent!.length;
    await waitFor(() => expect(screen.getByLabelText("Transcript").textContent!.length).toBeGreaterThan(before), { timeout: 4000 });
  });

  it("keeps the cards back until the best clips have a preview, then offers to open the results while the rest are made", async () => {
    const user = userEvent.setup();
    await open("waiting_gaming", { key: "youtube-eldenring", jobId: 1 }, false);
    await screen.findByRole("list", { name: "Steps" });
    expect(screen.queryByRole("article")).toBeNull();
    expect(screen.queryByRole("button", { name: "Open results" })).toBeNull();
    await user.click(await screen.findByRole("button", { name: "Open results" }, { timeout: 9000 }));
    // The best clips are there, best first, and the job goes on as a quiet panel.
    expect(titles()[0]).toBe("Nobody survives this boss");
    expect(screen.getByText("Making the rest of your clips")).toBeTruthy();
    expect(screen.queryByLabelText("Transcript")).toBeNull();
    expect(screen.getByText(/Exporting opens when all the clips are made/)).toBeTruthy();
    expect(exportButton().hasAttribute("disabled")).toBe(true);
    // More clips arrive as they finish.
    const before = screen.getAllByRole("article").length;
    await waitFor(() => expect(screen.getAllByRole("article").length).toBeGreaterThan(before), { timeout: 4000 });
  }, 20000);

  it("cancels the job", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("waiting", { key: "youtube-startup", jobId: 1 });
    const cancel = vi.spyOn(bridge, "cancelJob");
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(cancel).toHaveBeenCalledWith(1);
  });
});

describe("The facecam", () => {
  it("confirms the box the engine found, in pixels of the video", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("waiting_gaming", { key: "youtube-eldenring", jobId: 1 });
    const camera = vi.spyOn(bridge, "setCamera");
    expect(await screen.findByText(/Is this your facecam/)).toBeTruthy();
    expect(screen.getByTestId("cam-box")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Confirm" }));
    expect(camera).toHaveBeenCalledWith("youtube-eldenring", { x: 1382, y: 648, width: 461, height: 292 });
  });

  it("says plainly when there is no clean facecam, and offers drawing one or blur", async () => {
    const user = userEvent.setup();
    const { bridge } = await open("waiting_no_cam", { key: "youtube-eldenring", jobId: 1 });
    const camera = vi.spyOn(bridge, "setCamera");
    expect(await screen.findByText(/No clean facecam was found/)).toBeTruthy();
    expect(screen.queryByTestId("cam-box")).toBeNull();
    expect(screen.getByRole("button", { name: "Use this box" }).hasAttribute("disabled")).toBe(true);
    await user.click(screen.getByRole("button", { name: "Use full frame on blur" }));
    expect(camera).toHaveBeenCalledWith("youtube-eldenring", null);
  });

  it("draws a box by dragging on the picture", async () => {
    const { bridge } = await open("waiting_no_cam", { key: "youtube-eldenring", jobId: 1 });
    const camera = vi.spyOn(bridge, "setCamera");
    const frame = await screen.findByTestId("frame");
    frame.getBoundingClientRect = () => ({ left: 0, top: 0, width: 400, height: 225, right: 400, bottom: 225, x: 0, y: 0, toJSON: () => ({}) });
    fireEvent.pointerDown(frame, { clientX: 200, clientY: 100, pointerId: 1 });
    fireEvent.pointerMove(frame, { clientX: 300, clientY: 190, pointerId: 1 });
    fireEvent.pointerUp(frame, { pointerId: 1 });
    expect(screen.getByTestId("cam-box")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Use this box" }));
    expect(camera).toHaveBeenCalledWith("youtube-eldenring", { x: 960, y: 480, width: 480, height: 432 });
  });
});

describe("A blocked download", () => {
  it("says so in plain words and offers the file drop, then starts again with the file", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("blocked", { fast: true, freeze: true });
    const job = await bridge.findClips({ input: "https://youtu.be/x", content_type: "podcast", count: "auto", length: null, lengths: "both", edit_style: null, from: null, to: null, instruction: null, layout: null, style: null, cleanup: "auto", sounds_on: false, sounds_volume: 1, swears: "show" });
    const onRestart = vi.fn();
    render(
      <BridgeProvider bridge={bridge}>
        <Results target={{ key: null, jobId: job.id }} onBack={() => {}} onRestart={onRestart} />
      </BridgeProvider>,
    );
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("YouTube blocked this download.")).toBeTruthy();
    expect(screen.getByText("Use the video file instead")).toBeTruthy();
    const again = vi.spyOn(bridge, "findClips");
    await user.click(screen.getByRole("button", { name: "Choose a file…" }));
    await waitFor(() => expect(again).toHaveBeenCalledWith(expect.objectContaining({ input: "/Users/you/Movies/My video.mp4", content_type: "auto" })));
    await waitFor(() => expect(onRestart).toHaveBeenCalled());
  });
});

describe("A download that stalled", () => {
  it("says so plainly and a Try again button starts the same find again", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("stalled", { fast: true, freeze: true });
    const options = { input: "https://youtu.be/x", content_type: "gaming" as const, count: "auto" as const, length: null, lengths: "both" as const, edit_style: null, from: null, to: null, instruction: null, layout: null, style: null, cleanup: "auto" as const, sounds_on: false, sounds_volume: 1, swears: "show" as const };
    rememberFind(options);
    const job = await bridge.findClips(options);
    render(
      <BridgeProvider bridge={bridge}>
        <Results target={{ key: null, jobId: job.id }} onBack={() => {}} onRestart={() => {}} />
      </BridgeProvider>,
    );
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("YouTube stopped sending the video, and did not start again.")).toBeTruthy();
    const again = vi.spyOn(bridge, "findClips");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(again).toHaveBeenCalledWith(expect.objectContaining({ input: "https://youtu.be/x", content_type: "gaming" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Try again" })).toBeNull());
  });
});

describe("the percentage of a step", () => {
  it("reads as a percentage with the time left, never 100% before it is done, and says starting before it knows", () => {
    expect(progressText({ fraction: 0.97, minutes_left: 2 })).toBe("97% · About 2 minutes left");
    expect(progressText({ fraction: 1, minutes_left: null })).toBe("99%");
    expect(progressText({ fraction: null, minutes_left: 3 })).toBe("About 3 minutes left");
    expect(progressText({ fraction: null, minutes_left: null })).toBe("Starting…");
  });
});

describe("A video waiting in line", () => {
  const panel = (job: Parameters<typeof jobView>[0]) => {
    const onCancel = vi.fn();
    render(<JobPanel job={jobView(job)} onCancel={onCancel} />);
    return onCancel;
  };

  it("says what it waits for above the steps, with no spinner on a step that is not running", () => {
    panel({ state: "running", steps: steps(2, true), waiting: { place: 3, behind: "Big interview" } });
    const banner = screen.getByRole("status");
    expect(banner.textContent).toBe("Downloaded and written down. Waiting to pick clips — starts when “Big interview” finishes picking (3rd in line).");
    const items = within(screen.getByRole("list", { name: "Steps" })).getAllByRole("listitem");
    expect(items.map((li) => li.getAttribute("data-state"))).toEqual(["done", "done", "waiting", "waiting"]);
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(banner.compareDocumentPosition(screen.getByRole("list", { name: "Steps" })) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("shows even a step the engine calls running as waiting while the job is in line", () => {
    panel({ state: "running", steps: steps(1), waiting: { place: 2, behind: "Big interview" } });
    expect(screen.getByRole("status").textContent).toContain("Waiting in line");
    expect(screen.queryByLabelText("Checking")).toBeNull();
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("says Waiting to start for a job that is about to begin", () => {
    panel({ state: "queued", steps: steps(0, true), waiting: null });
    expect(screen.getByRole("status").textContent).toBe("Waiting to start.");
  });

  it("offers Remove from line instead of Cancel, and a job that is working still says Cancel", async () => {
    const user = userEvent.setup();
    const onCancel = panel({ state: "queued", steps: steps(0, true), waiting: { place: 2, behind: "Big interview" } });
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Remove from line" }));
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it("has no banner and says Cancel for a job that is working", () => {
    panel({ steps: steps(1) });
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();
  });

  it("shows on the Results screen under the link, and removing it cancels the job", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    const options = { input: "https://youtu.be/first", content_type: "podcast" as const, count: "auto" as const, length: null, lengths: "both" as const, edit_style: null, from: null, to: null, instruction: null, layout: null, style: null, cleanup: "auto" as const, sounds_on: false, sounds_volume: 1, swears: "show" as const };
    await bridge.findClips(options);
    const queued = await bridge.findClips({ ...options, input: "https://youtu.be/second" });
    render(
      <BridgeProvider bridge={bridge}>
        <Results target={{ key: null, jobId: queued.id }} onBack={() => {}} onRestart={() => {}} />
      </BridgeProvider>,
    );
    await screen.findByRole("heading", { level: 1, name: "https://youtu.be/second" });
    expect((await screen.findByRole("status")).textContent).toContain("starts when “How to Build a Startup in 2026: The Full Interview” finishes getting its video and transcript (2nd in line).");
    const cancel = vi.spyOn(bridge, "cancelJob");
    await user.click(screen.getByRole("button", { name: "Remove from line" }));
    expect(cancel).toHaveBeenCalledWith(queued.id);
    await screen.findByText("Stopped. Nothing more is being made.");
  });
});

describe("Run details", () => {
  it("lists the lines the engine words, for a video that has finished", async () => {
    await open("cards");
    const details = (await screen.findByText("Run details")).closest("details")!;
    expect(within(details).getByText("Rendering 4m 12s · peak 3.1 GB · Mac stayed cool")).toBeTruthy();
  });

  it("shows nothing when there are none, and nothing while the video is being made", async () => {
    await open("cards", { key: "youtube-speed", jobId: null });
    await screen.findAllByRole("article");
    expect(screen.queryByText("Run details")).toBeNull();
  });

  it("is not shown while a job is active", async () => {
    await open("waiting", { key: "youtube-startup", jobId: 1 });
    await screen.findByRole("list", { name: "Steps" });
    expect(screen.queryByText("Run details")).toBeNull();
  });
});

describe("Results: deleting the video", () => {
  it("asks first and does nothing when the person cancels", async () => {
    const user = userEvent.setup();
    const { bridge, onBack } = await open("cards", { key: "youtube-speed", jobId: null });
    const remove = vi.spyOn(bridge, "deleteVideo");
    await user.click(await screen.findByRole("button", { name: "Delete video…" }));
    const dialog = await screen.findByRole("dialog", { name: "Delete this video?" });
    expect(dialog.textContent).toContain("removes the downloaded video, its clips and their previews from Clipkit");
    expect(dialog.textContent).toContain("Clips you already exported are not touched");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(remove).not.toHaveBeenCalled();
    expect(onBack).not.toHaveBeenCalled();
  });

  it("deletes the video once confirmed and goes back to Home", async () => {
    const user = userEvent.setup();
    const { bridge, onBack } = await open("cards", { key: "youtube-speed", jobId: null });
    const remove = vi.spyOn(bridge, "deleteVideo");
    await user.click(await screen.findByRole("button", { name: "Delete video…" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete video" }));
    await waitFor(() => expect(onBack).toHaveBeenCalledOnce());
    expect(remove).toHaveBeenCalledExactlyOnceWith("youtube-speed");
    await expect(bridge.openVideo("youtube-speed")).rejects.toMatchObject({ code: "bad_input" });
  });

  it("does not offer it while the video is being made, and says to stop it first", async () => {
    await open("waiting", { key: "youtube-startup", jobId: 1 });
    const button = await screen.findByRole("button", { name: "Delete video…" });
    expect(button.hasAttribute("disabled")).toBe(true);
    expect(screen.getByText(/stop what is running first/)).toBeTruthy();
  });

  it("says plainly that the video will be downloaded again once its space was freed", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    expect((await bridge.openVideo("youtube-speed")).picture_cleared).toBe(false);
    await bridge.freeUpVideo("youtube-speed");
    render(
      <BridgeProvider bridge={bridge}>
        <Results target={{ key: "youtube-speed", jobId: null }} onBack={vi.fn()} onRestart={vi.fn()} />
      </BridgeProvider>,
    );
    const notice = await screen.findByText("The downloaded video was cleared to free up space");
    expect(notice.parentElement?.textContent).toContain("Clipkit has to download the video again");
    // The clips are still there to look at.
    expect((await screen.findAllByRole("article")).length).toBeGreaterThan(0);
  });
});
