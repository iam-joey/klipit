import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { BridgeProvider } from "../context";
import { Home } from "./Home";
import { Results } from "./Results";

beforeEach(() => {
  // jsdom cannot draw; the preview then draws nothing and everything else still runs.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  // The app runs on a Mac: Cmd is the shortcuts' modifier key.
  vi.spyOn(navigator, "platform", "get").mockReturnValue("MacIntel");
});

async function openStudio(prepare: (bridge: ReturnType<typeof createMockBridge>) => void = () => {}, waitForScreen = true) {
  const bridge = createMockBridge("cards", { fast: true, freeze: true });
  prepare(bridge);
  const user = userEvent.setup();
  render(
    <BridgeProvider bridge={bridge}>
      <Results target={{ key: "youtube-startup", jobId: null }} onBack={() => {}} onRestart={() => {}} />
    </BridgeProvider>,
  );
  const buttons = await screen.findAllByRole("button", { name: /^Change the style of/ });
  await user.click(buttons[1]!);
  await screen.findByRole("heading", { name: "Style Studio" });
  if (waitForScreen) await screen.findByRole("group", { name: "One person on screen" });
  return { bridge, user };
}

const option = (group: string, name: RegExp | string) => within(screen.getByRole("group", { name: group })).getByRole("button", { name });

describe("Style Studio", () => {
  it("brings a card or sticker's frame with it, and switches off what does not go with it, saying why", async () => {
    const { user } = await openStudio();
    // From the usual choice a hook box can be picked at once: it sets the Full screen frame itself.
    await user.click(option("Card", /Hook box/));
    expect(option("One person on screen", "Full screen").getAttribute("aria-pressed")).toBe("true");
    expect((option("One person on screen", /Whole shot/) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(/switched off\. A hook box, poll or comment needs the Full screen frame/)).toBeTruthy();
    // A post card is made for the tall frame with the captions under the picture: the others are off, with the reason.
    await user.click(option("Card", /Post card, light/));
    expect(option("One person on screen", "Whole shot").getAttribute("aria-pressed")).toBe("true");
    expect((option("Size", /Square/) as HTMLButtonElement).disabled).toBe(true);
    expect((option("Position", /Over the picture/) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getAllByText(/switched off\. The post card and the news card are made for the tall 9:16 frame/).length).toBeGreaterThan(0);
    // With no card, they can be picked again.
    await user.click(option("Card", /No card/));
    expect((option("Size", /Square/) as HTMLButtonElement).disabled).toBe(false);
  });

  it("brings what a card needs with it even when what is switched off has not been answered yet", async () => {
    // The answer for the usual choice never comes: a pick in the first moments still brings the frame, size and captions' place.
    const { user } = await openStudio((bridge) => void vi.spyOn(bridge, "styleBlocked").mockReturnValue(new Promise(() => {})));
    await user.click(option("One person on screen", "Full screen"));
    await user.click(option("Size", /Square/));
    await user.click(option("Position", /Over the picture/));
    await user.click(option("Card", /Post card, light/));
    expect(option("One person on screen", "Whole shot").getAttribute("aria-pressed")).toBe("true");
    expect(option("Size", /9:16/).getAttribute("aria-pressed")).toBe("true");
    expect(option("Position", /Below the picture/).getAttribute("aria-pressed")).toBe("true");
  });

  it("starts the small copy of a picture the window cannot play before the clip's look is back", async () => {
    let release = () => {};
    const held = new Promise<void>((resolve) => (release = resolve));
    let copy: ReturnType<typeof vi.spyOn> | undefined;
    await openStudio((bridge) => {
      const real = bridge.studioLook.bind(bridge);
      vi.spyOn(bridge, "studioPicture").mockResolvedValue({ picture: { file: "/elsewhere/talk.mkv", source_start: 0, playable: false }, picture_missing: null });
      vi.spyOn(bridge, "studioLook").mockImplementation(async (key, clip) => {
        await held;
        return real(key, clip);
      });
      copy = vi.spyOn(bridge, "studioPreviewCopy");
    }, false);
    await waitFor(() => expect(copy).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole("group", { name: "One person on screen" })).toBeNull();
    release();
    await screen.findByRole("group", { name: "One person on screen" });
    // The look comes back (its picture here is one the window plays), and the copy is not asked for again.
    expect(copy).toHaveBeenCalledTimes(1);
  });

  it("is opened from a clip's Style button, on that clip", async () => {
    await openStudio();
    const clip = screen.getByRole("combobox", { name: "Choose a clip" }) as HTMLSelectElement;
    expect(clip.selectedOptions[0]!.textContent).toMatch(/^2\. /);
  });

  it("has no Style button on a gaming video", async () => {
    const bridge = createMockBridge("waiting_gaming", { fast: true, freeze: true });
    render(
      <BridgeProvider bridge={bridge}>
        <Results target={{ key: "youtube-eldenring", jobId: null }} onBack={() => {}} onRestart={() => {}} />
      </BridgeProvider>,
    );
    await screen.findByRole("heading", { level: 1 });
    expect(screen.queryAllByRole("button", { name: /^Change the style of/ })).toHaveLength(0);
  });

  it("selects the default look and shows what is not built yet switched off, marked Coming soon", async () => {
    await openStudio();
    expect(option("One person on screen", "Whole shot").getAttribute("aria-pressed")).toBe("true");
    expect(option("Look", "Bold Caps").getAttribute("aria-pressed")).toBe("true");
    // An option the list has not built yet is shown switched off (whichever it is now), and the frames built for podcasts can be picked.
    const catalog = await (await import("../bridge/mock")).createMockBridge("cards", { fast: true, freeze: true }).styleCatalog();
    const waiting = catalog.sections.flatMap((s) => s.groups.map((g) => ({ s, g }))).flatMap(({ g }) => g.options.filter((o) => o.status === "to_build" && o.applies.includes("podcast")).map((o) => ({ g, o })))[0];
    if (waiting) {
      const unbuilt = within(screen.getByRole("group", { name: waiting.g.label })).getByRole("button", { name: new RegExp(waiting.o.label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")) }) as HTMLButtonElement;
      expect(unbuilt.disabled).toBe(true);
      expect(unbuilt.textContent).toContain("Coming soon");
    }
    // The frame is one short list in plain words, with no paragraph under it; the lists for two, three and four people are not there for a clip that has
    // one person in every shot.
    expect(within(screen.getByRole("group", { name: "One person on screen" })).getAllByRole("button").map((button) => button.textContent)).toEqual(["Full screen", "Tall window", "Square window", "Wide close-up", "Whole shot"]);
    for (const name of ["Two people on screen", "Three people on screen", "Four people on screen"]) expect(screen.queryByRole("group", { name })).toBeNull();
    expect(screen.queryByText(/Tall window and Square window show the speaker/)).toBeNull();
    expect(option("One person on screen", "Full screen").getAttribute("title")).toContain("fills the whole screen");
  });

  it("picks an option on a press, and a ready-made style sets every section, with the unbuilt ones switched off", async () => {
    const { user } = await openStudio();
    await user.click(option("One person on screen", "Full screen"));
    expect(option("One person on screen", "Full screen").getAttribute("aria-pressed")).toBe("true");
    expect(option("One person on screen", "Whole shot").getAttribute("aria-pressed")).toBe("false");
    await user.click(screen.getByRole("button", { name: /Dark, one word/ }));
    expect(option("One person on screen", "Full screen").getAttribute("aria-pressed")).toBe("true");
    expect(option("Colour look", "Dark").getAttribute("aria-pressed")).toBe("true");
    expect(option("Headline", "No headline").getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("button", { name: /Dark, one word/ }).getAttribute("aria-pressed")).toBe("true");
  });

  it("asks for the headline's second line only when that headline is chosen", async () => {
    const { user } = await openStudio();
    expect(screen.queryByLabelText(/Second line under the headline/)).toBeNull();
    await user.click(option("Headline", /sub-line/));
    const line = screen.getByLabelText(/Second line under the headline/) as HTMLInputElement;
    expect(line.maxLength).toBe(60);
  });

  it("applies to this clip: the restyle job starts for that clip with the choice, and the screen goes back to the clips with the job's steps", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    await user.click(option("One person on screen", "Full screen"));
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    const [key, clip, choice] = apply.mock.calls[0]!;
    expect(key).toBe("youtube-startup");
    expect(clip).toBeTruthy();
    expect(choice).toMatchObject({ frame: "solo", capLook: "bold" });
    expect(await screen.findByText("Changing the look of your clips")).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Style Studio" })).toBeNull();
  });

  it("shows the engine's own words when a choice is refused, and starts nothing", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyleToAll");
    await user.click(option("Headline", /sub-line/));
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    expect(await screen.findByText("The headline with a second line needs the second line.")).toBeTruthy();
    expect(screen.getByText("Type the line that goes under the headline.")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Style Studio" })).toBeTruthy();
    // Typing the line clears the refusal, and the same press goes through with the line.
    await user.type(screen.getByLabelText(/Second line under the headline/), "From the full episode");
    expect(screen.queryByText("The headline with a second line needs the second line.")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    await waitFor(() => expect(apply).toHaveBeenCalled());
    expect(apply.mock.calls.at(-1)![1]).toMatchObject({ headline: "sub", subLine: "From the full episode" });
  });

  it("asks for the handle for the handle ending", async () => {
    const { bridge, user } = await openStudio();
    await user.click(option("Ending", /Handle card/));
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    expect(await screen.findByText("The handle card needs your handle.")).toBeTruthy();
    const apply = vi.spyOn(bridge, "applyStyle");
    await user.type(screen.getByLabelText(/Your handle/), "@yourname");
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalled());
    expect(apply.mock.calls[0]![2]).toMatchObject({ ending: "handle", handle: "@yourname" });
  });

  it("saves the choice as the person's own style, says so, and shows how to stop using it", async () => {
    const { bridge, user } = await openStudio();
    await user.click(option("One person on screen", "Full screen"));
    await user.click(screen.getByRole("button", { name: "Save as my style" }));
    expect(await screen.findByText("Saved. New videos you make will use this style.")).toBeTruthy();
    expect((await bridge.myStyle())?.frame).toBe("solo");
    await user.click(await screen.findByRole("button", { name: "Stop using it" }));
    await waitFor(() => expect(screen.queryByRole("button", { name: "Stop using it" })).toBeNull());
    expect(await bridge.myStyle()).toBeNull();
  });

  it("changes the clip from the picker without losing the choice", async () => {
    const { user } = await openStudio();
    await user.click(option("One person on screen", "Full screen"));
    const clip = screen.getByRole("combobox", { name: "Choose a clip" });
    await user.selectOptions(clip, (clip as HTMLSelectElement).options[3]!.value);
    await screen.findByRole("group", { name: "One person on screen" });
    expect(option("One person on screen", "Full screen").getAttribute("aria-pressed")).toBe("true");
  });

  it("asks the engine what is switched off only when a group's pick changes, not for words typed or the music's numbers", async () => {
    const { bridge, user } = await openStudio();
    const asked = vi.spyOn(bridge, "styleBlocked");
    await user.click(option("Headline", /sub-line/));
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(1));
    await user.type(screen.getByLabelText(/Second line under the headline/), "From the full episode");
    const volume = screen.getByRole("slider", { name: /^Music volume/ }) as HTMLInputElement;
    const quieter = String(Number(volume.value) - 1);
    fireEvent.change(volume, { target: { value: quieter } });
    expect((screen.getByRole("slider", { name: /^Music volume/ }) as HTMLInputElement).value).toBe(quieter);
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(asked).toHaveBeenCalledTimes(1);
    await user.click(option("One person on screen", "Full screen"));
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(2));
  });

  it("applies the music numbers that were set, with the rest of the choice", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    const volume = screen.getByRole("slider", { name: /^Music volume/ }) as HTMLInputElement;
    fireEvent.change(volume, { target: { value: "-20" } });
    await user.click(option("One person on screen", "Full screen"));
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalled());
    expect(apply.mock.calls[0]![2]).toMatchObject({ frame: "solo", musicVolume: -20 });
  });

  it("answers the keyboard: sections by number, Cmd+Return applies to the clip, Cmd+S saves, Esc goes back, ? lists the keys; nothing while typing", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    // 1 to 6 go to the six sections (the one that has the focus is the section named in the shortcut's list).
    await user.keyboard("3");
    await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-templates"));
    expect(scroll).toHaveBeenCalled();
    await user.keyboard("5");
    await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-music"));
    // The list of keys opens on "?" and from the Shortcuts link, and closes on Esc without leaving the studio.
    await user.keyboard("?");
    const dialog = await screen.findByRole("dialog", { name: "Keyboard shortcuts" });
    expect(within(dialog).getByText("Apply to this clip")).toBeTruthy();
    expect(within(dialog).getByText("Go to 3. Templates")).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("heading", { name: "Style Studio" })).toBeTruthy();
    // Nothing is made by a key while a box is open, or while a field has the focus.
    const field = screen.getByRole("combobox", { name: "Choose a clip" });
    field.focus();
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    expect(apply).not.toHaveBeenCalled();
    (document.activeElement as HTMLElement).blur();
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
  });

  it("saves as my style on Cmd+S and goes back on Esc", async () => {
    const { bridge, user } = await openStudio();
    const save = vi.spyOn(bridge, "saveMyStyle");
    await user.keyboard("{Meta>}s{/Meta}");
    await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
    await screen.findByText(/Saved\./);
    await user.keyboard("{Escape}");
    expect((await screen.findAllByRole("article")).length).toBeGreaterThan(0);
  });

  it("goes back to the clips without making anything", async () => {
    const { user } = await openStudio();
    await user.click(screen.getByRole("button", { name: "← Back to clips" }));
    expect((await screen.findAllByRole("article")).length).toBeGreaterThan(0);
  });
});

describe("Home and the person's own style", () => {
  it("says the style is used for new videos, and stops using it on a press", async () => {
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    const user = userEvent.setup();
    const choice = { ...(await bridge.styleCatalog()).defaults.podcast, musicVolume: 15, musicPeak: 85, musicRise: 5, handle: null, subLine: null };
    await bridge.saveMyStyle(choice as never);
    render(
      <BridgeProvider bridge={bridge}>
        <Home onOpen={() => {}} />
      </BridgeProvider>,
    );
    expect(await screen.findByText(/New videos use your own style from Style Studio/)).toBeTruthy();
    await user.click(within(screen.getByRole("group", { name: "Edit style" })).getByRole("button", { name: "Punch" }));
    expect(await screen.findByText(/this video will not use it/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Stop using it" }));
    await waitFor(() => expect(screen.queryByText(/Style Studio/)).toBeNull());
    expect(await bridge.myStyle()).toBeNull();
  });

  it("says nothing when there is no saved style", async () => {
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    render(
      <BridgeProvider bridge={bridge}>
        <Home onOpen={() => {}} />
      </BridgeProvider>,
    );
    await screen.findByRole("button", { name: "Find clips" });
    expect(screen.queryByText(/Style Studio/)).toBeNull();
  });
});
