import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import served from "../bridge/servedCatalog.json";
import type { StyleCatalog } from "../bridge/types";
import { BridgeProvider } from "../context";
import { Home } from "./Home";
import { ClipEditor } from "./ClipEditor";

beforeEach(() => {
  // jsdom cannot draw; the preview then draws nothing and everything else still runs.
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  // The app runs on a Mac: Cmd is the shortcuts' modifier key.
  vi.spyOn(navigator, "platform", "get").mockReturnValue("MacIntel");
});


/** A clip's own page with the studio open (the page keeps that in its address; here a switch does). */
function ClipPageWithStudio({ videoKey, clip }: { videoKey: string; clip: string }) {
  const [studio, setStudio] = useState(true);
  return <ClipEditor videoKey={videoKey} clip={clip} studio={studio} post={false} onStudio={setStudio} onPost={() => {}} onBack={() => {}} />;
}

/** Shows the clip page of the `index`-th clip of a video (best first) with the Style Studio open on it. */
async function renderStudio(bridge: ReturnType<typeof createMockBridge>, videoKey: string, index: number) {
  const clip = (await bridge.openVideo(videoKey)).clips[index]!.id;
  render(
    <BridgeProvider bridge={bridge}>
      <ClipPageWithStudio videoKey={videoKey} clip={clip} />
    </BridgeProvider>,
  );
}

/** Opens the studio on the second clip. It opens on the templates; `mode` "manual" (the usual here) then shows the steps. */
async function openStudio(prepare: (bridge: ReturnType<typeof createMockBridge>) => void = () => {}, waitForScreen = true, mode: "manual" | "templates" = "manual", video: { key: string; button: number } = { key: "youtube-startup", button: 1 }) {
  const bridge = createMockBridge("cards", { fast: true, freeze: true });
  prepare(bridge);
  const user = userEvent.setup();
  await renderStudio(bridge, video.key, video.button);
  await screen.findByRole("heading", { name: "Style Studio" });
  if (waitForScreen) {
    await screen.findByRole("group", { name: "Templates" });
    if (mode === "manual") {
      toManual();
      // The keyboard lands on the panel that is shown, a moment after the switch.
      await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-frame"));
    }
  }
  return { bridge, user };
}

/** Lets the moment pass in which the last step's main button does not yet apply (it stands where "Next" stood). */
const afterStep = () => new Promise((resolve) => setTimeout(resolve, 550));

/** The two halves of the toggle. */
const toManual = () => fireEvent.click(within(screen.getByRole("group", { name: "How to choose" })).getByRole("button", { name: "Manual" }));
const toTemplates = () => fireEvent.click(within(screen.getByRole("group", { name: "How to choose" })).getByRole("button", { name: "Templates" }));

/** Shows a step of Manual, by its name in the step line. */
const toStep = (title: string) => {
  if (!screen.queryByRole("list", { name: "Steps" })) toManual();
  fireEvent.click(within(screen.getByRole("list", { name: "Steps" })).getByRole("button", { name: new RegExp(`^${title}`) }));
};

/** A template's tile, in the templates. */
const template = (name: RegExp | string) => {
  if (!screen.queryByRole("group", { name: "Templates" })) toTemplates();
  return within(screen.getByRole("group", { name: "Templates" })).getByRole("button", { name });
};

/** The steps of Manual: the sections the list offers. */
const STEPS = (served as unknown as StyleCatalog).sections.filter((section) => section.offered).map((section) => section.title);

/** An option's button, found in its group. One step is on screen at a time, so the step that holds the group is shown first. */
const option = (group: string, name: RegExp | string) => {
  const section = (served as unknown as StyleCatalog).sections.find((one) => one.offered && one.groups.some((g) => g.label === group));
  if (section && !screen.queryByRole("group", { name: group })) toStep(section.title);
  return within(screen.getByRole("group", { name: group })).getByRole("button", { name });
};

describe("Style Studio", () => {
  it("brings a card or sticker's frame with it, switches off what does not go with it saying why, and takes the card off again from Manual", async () => {
    const { user } = await openStudio();
    // A hook box is picked as a template: it sets the Full screen frame itself.
    await user.click(template(/Hook box/));
    expect(option("One person on screen", "Full screen").getAttribute("aria-pressed")).toBe("true");
    expect((option("One person on screen", /Whole shot/) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(/switched off\. A hook box, poll or comment needs the Full screen frame/)).toBeTruthy();
    // A post card is made for the tall frame with the captions under the picture: the others are off, with the reason.
    await user.click(template(/Post card, light/));
    expect(option("One person on screen", "Whole shot").getAttribute("aria-pressed")).toBe("true");
    expect((option("Size", /Square/) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getAllByText(/switched off\. The post card and the news card are made for the tall 9:16 frame/).length).toBeGreaterThan(0);
    expect((option("Position", /Over the picture/) as HTMLButtonElement).disabled).toBe(true);
    // Manual has no step for cards: one line names the card, on every step, with the button that takes it off.
    expect(screen.queryByRole("group", { name: "Card" })).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("Post card, light");
    toStep("Frame");
    await user.click(screen.getByRole("button", { name: "Remove card" }));
    expect(screen.queryByRole("button", { name: "Remove card" })).toBeNull();
    expect((option("Size", /Square/) as HTMLButtonElement).disabled).toBe(false);
  });

  it("sets everything from a template, whatever was picked before and even when what is switched off has not been answered yet", async () => {
    // The answer for the usual choice never comes: a template still brings the frame, size and captions' place.
    const { user } = await openStudio((bridge) => void vi.spyOn(bridge, "styleBlocked").mockReturnValue(new Promise(() => {})));
    await user.click(option("One person on screen", "Full screen"));
    await user.click(option("Size", /Square/));
    await user.click(option("Position", /Over the picture/));
    await user.click(template(/Post card, light/));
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
    expect(screen.queryByRole("group", { name: "Templates" })).toBeNull();
    release();
    await screen.findByRole("group", { name: "Templates" });
    // The look comes back (its picture here is one the window plays), and the copy is not asked for again.
    expect(copy).toHaveBeenCalledTimes(1);
  });

  it("is opened from a clip's Style button, on that clip", async () => {
    await openStudio();
    const clip = screen.getByRole("combobox", { name: "Choose a clip" }) as HTMLSelectElement;
    expect(clip.selectedOptions[0]!.textContent).toMatch(/^2\. /);
  });

  it("opens the studio for a gaming clip too", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const asked = vi.spyOn(bridge, "styleCatalog");
    const user = userEvent.setup();
    await renderStudio(bridge, "youtube-speed", 0);
    await screen.findByRole("heading", { name: "Style Studio" });
    expect(asked).toHaveBeenCalledWith("gaming");
    // There is no style to save as the one new videos get: that is for podcasts.
    expect(screen.queryByRole("button", { name: "Save as my style" })).toBeNull();
    // And the list of shortcuts leaves that one out.
    await user.click(screen.getByRole("button", { name: "Keyboard shortcuts" }));
    const list = within(await screen.findByRole("dialog", { name: "Keyboard shortcuts" }));
    expect(list.getByText("Apply to this clip")).toBeTruthy();
    expect(list.queryByText("Save as my style")).toBeNull();
  });

  it("does not offer to stop using the person's podcast style from a gaming video", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    await bridge.saveMyStyle((await bridge.styleCatalog()).defaults.podcast as never);
    await renderStudio(bridge, "youtube-speed", 0);
    await screen.findByRole("heading", { name: "Style Studio" });
    await screen.findByRole("group", { name: "Templates" });
    expect(screen.queryByRole("button", { name: "Stop using it" })).toBeNull();
    expect(await bridge.myStyle()).not.toBeNull();
  });

  it("selects the default look and shows what is not built yet switched off, marked Coming soon", async () => {
    await openStudio();
    expect(option("One person on screen", "Whole shot").getAttribute("aria-pressed")).toBe("true");
    expect(option("Captions", "Bold Caps").getAttribute("aria-pressed")).toBe("true");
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
    toStep("Frame");
    expect(within(screen.getByRole("group", { name: "One person on screen" })).getAllByRole("button").map((button) => button.textContent)).toEqual(["Full screen", "Tall window", "Square window", "Wide close-up", "Head window", "Whole shot"]);
    expect(screen.getByRole("heading", { name: "One person on screen" })).toBeTruthy();
    for (const name of ["Two people on screen", "Three people on screen", "Four people on screen"]) expect(screen.queryByRole("group", { name })).toBeNull();
    expect(screen.queryByText(/Tall window and Square window show the speaker/)).toBeNull();
    expect(option("One person on screen", "Full screen").getAttribute("title")).toContain("fills the whole screen");
  });

  it("opens on the templates, in the page: None first, a pick sets every step and can be applied at once", async () => {
    const { bridge, user } = await openStudio(undefined, true, "templates");
    const apply = vi.spyOn(bridge, "applyStyle");
    // No steps, no Back or Next, no dialog: the tiles, with Apply as the main button.
    expect(screen.queryByRole("list", { name: "Steps" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Next/ })).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("button", { name: "Start from a ready-made look" })).toBeNull();
    expect(screen.getAllByRole("button", { name: "Apply to this clip" })).toHaveLength(1);
    expect(screen.getByRole("button", { name: "Apply to this clip" }).className).toContain("primary");
    const tiles = within(screen.getByRole("group", { name: "Templates" })).getAllByRole("button");
    const looks = (served as unknown as StyleCatalog).styles.filter((style) => style.kind === "podcast");
    expect(tiles.map((tile) => tile.textContent)).toEqual(looks.map((style) => style.label));
    expect(tiles[0]!.textContent).toBe("None");
    // The cards are templates too.
    for (const name of ["Post card, light", "Post card, dark", "Breaking news", "Hook box", "Poll sticker", "Comment reply"]) expect(template(name)).toBeTruthy();
    // None is a plain clip, applied straight away: no captions, title, card, background, colour look, music, ending or watermark.
    await user.click(template("None"));
    expect(template("None").getAttribute("aria-pressed")).toBe("true");
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    expect(apply.mock.calls[0]![2]).toMatchObject({ frame: "solo", frame2: "speaker", capLook: "none", headline: "off", template: "none", bg: "black", pad: "0", look: "natural", music: "none", ending: "stop", watermark: "none" });
  });

  it("shows in Manual whatever a template set, filters the templates by tag, and says how to change one thing", async () => {
    const { user } = await openStudio(undefined, true, "templates");
    const dark = template(/Dark, one word/);
    expect(dark.getAttribute("title")).toMatch(/dark look/);
    await user.click(dark);
    // The quiet line leads to Manual, which opens on the step it was on with the template's choices selected.
    await user.click(screen.getByRole("button", { name: "Switch to Manual." }));
    expect(within(screen.getByRole("list", { name: "Steps" })).getByRole("button", { name: /^Frame/ }).getAttribute("aria-current")).toBe("step");
    expect(option("One person on screen", "Full screen").getAttribute("aria-pressed")).toBe("true");
    expect(option("Colour look", "Dark").getAttribute("aria-pressed")).toBe("true");
    expect(option("Title", "None").getAttribute("aria-pressed")).toBe("true");
    toTemplates();
    expect(template(/Dark, one word/).getAttribute("aria-pressed")).toBe("true");
    // The filter chips narrow the templates.
    await user.click(within(screen.getByRole("group", { name: "Filter the templates" })).getByRole("button", { name: "Cards" }));
    expect(screen.queryByRole("button", { name: /Dark, one word/ })).toBeNull();
    expect(screen.getByRole("button", { name: /Post card, light/ })).toBeTruthy();
    // A change in Manual is no longer that template.
    await user.click(within(screen.getByRole("group", { name: "Filter the templates" })).getByRole("button", { name: "All" }));
    await user.click(option("Colour look", "Warm"));
    expect(template(/Dark, one word/).getAttribute("aria-pressed")).toBe("false");
  });

  it("asks for the words a card needs right where the templates are", async () => {
    const { bridge, user } = await openStudio(undefined, true, "templates");
    const apply = vi.spyOn(bridge, "applyStyle");
    expect(screen.queryByLabelText(/^Your name/)).toBeNull();
    await user.click(template(/Post card, dark/));
    await user.type(screen.getByLabelText(/^Your name/), "Sam Rivera");
    await user.type(screen.getByLabelText(/^Your handle/), "@samrivera");
    // The person's own words stay when another template is picked.
    await user.click(template(/Post card, light/));
    expect((screen.getByLabelText(/^Your name/) as HTMLInputElement).value).toBe("Sam Rivera");
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    expect(apply.mock.calls[0]![2]).toMatchObject({ template: "xlight", name: "Sam Rivera", handle: "@samrivera" });
  });

  it("goes through the steps one at a time with Next and Back, ticks the ones gone through, and ends on Apply to this clip", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    const steps = () => within(screen.getByRole("list", { name: "Steps" })).getAllByRole("button");
    const titles = STEPS;
    expect(titles).toEqual(["Frame", "Captions", "Title", "Background and colour", "Music", "Start, ending and logo"]);
    expect(steps().map((step) => step.textContent)).toEqual(titles.map((title, index) => `${index + 1}${title}`));
    // It opens on the first step: only its groups are on screen, and there is no way back from it.
    expect(steps()[0]!.getAttribute("aria-current")).toBe("step");
    expect(screen.queryByRole("group", { name: "Captions" })).toBeNull();
    expect((screen.getByRole("button", { name: "Back" }) as HTMLButtonElement).disabled).toBe(true);
    // Next names the step it goes to; the keyboard stays on it, so Return goes on.
    const next = screen.getByRole("button", { name: `Next: ${titles[1]}` });
    next.focus();
    await user.keyboard("{Enter}");
    expect(steps()[1]!.getAttribute("aria-current")).toBe("step");
    expect(steps()[0]!.textContent).toBe(`✓${titles[0]} (done)`);
    expect(screen.getByRole("group", { name: "Captions" })).toBeTruthy();
    expect(screen.queryByRole("group", { name: "One person on screen" })).toBeNull();
    expect(document.activeElement?.textContent).toBe(`Next: ${titles[2]}`);
    await user.click(screen.getByRole("button", { name: "Back" }));
    expect(steps()[0]!.getAttribute("aria-current")).toBe("step");
    // Applying is there at every step; on the last one it is the main button, once.
    expect(screen.getAllByRole("button", { name: "Apply to this clip" })).toHaveLength(1);
    toStep(titles.at(-1)!);
    expect(screen.queryByRole("button", { name: /^Next/ })).toBeNull();
    const last = screen.getAllByRole("button", { name: "Apply to this clip" });
    expect(last).toHaveLength(1);
    expect(last[0]!.className).toContain("primary");
    await afterStep();
    await user.click(last[0]!);
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
  });

  it("does not apply on a second click or a held Return meant for Next, when Next turns into Apply to this clip", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    const titles = STEPS;
    toStep(titles.at(-2)!);
    // The clock is the test's own, so that a slow machine does not stretch the moments between the presses.
    let clock = 1000;
    const time = vi.spyOn(performance, "now").mockImplementation(() => clock);
    // A double click on the last "Next": the second click lands on the button that took its place.
    await user.dblClick(screen.getByRole("button", { name: `Next: ${titles.at(-1)}` }));
    const main = screen.getByRole("button", { name: "Apply to this clip" });
    expect(main.className).toContain("primary");
    // A held key keeps pressing it: none of those applies, however long it is held.
    for (let press = 0; press < 4; press++) {
      clock += 200;
      fireEvent.click(main);
    }
    expect(apply).not.toHaveBeenCalled();
    expect(screen.getByRole("heading", { name: "Style Studio" })).toBeTruthy();
    clock += 600;
    await user.click(main);
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    time.mockRestore();
  });

  it("has None first wherever a thing can be left off, and picking it takes the thing off", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    for (const [group, picked] of [["Captions", "Clean white"], ["Title", "Small plain line"], ["Background", "Blurred video"], ["Edges", "Padding"], ["Colour look", "Warm"], ["Ending", /Follow badge/]] as const) {
      const first = within((option(group, picked), screen.getByRole("group", { name: group }))).getAllByRole("button")[0]!;
      expect(first.textContent, group).toMatch(/^None/);
      await user.click(option(group, picked));
      expect(first.getAttribute("aria-pressed"), group).toBe("false");
      await user.click(first);
      expect(first.getAttribute("aria-pressed"), group).toBe("true");
    }
    expect(within((option("Music", /No music/), screen.getByRole("group", { name: "Music" }))).getAllByRole("button")[0]!.textContent).toMatch(/^No music/);
    await user.click(option("Music", /No music/));
    expect(within((option("Watermark", "None"), screen.getByRole("group", { name: "Watermark" }))).getAllByRole("button")[0]!.textContent).toBe("None");
    await afterStep();
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    expect(apply.mock.calls[0]![2]).toMatchObject({ capLook: "none", headline: "off", bg: "black", pad: "0", look: "natural", music: "none", ending: "stop", watermark: "none" });
  });

  it("gives the title a step of its own: its looks, and where it sits while there is one", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    toStep("Title");
    expect(within(screen.getByRole("group", { name: "Title" })).getAllByRole("button").map((button) => button.textContent)).toEqual(["None", "Title box", "Small plain line", "Small line + emoji", "Small capitals, red word", "Two serif lines", "With a second line"]);
    expect(within(screen.getByRole("group", { name: "Title place" })).getAllByRole("button").map((button) => button.textContent)).toEqual(["Automatic", "Top", "Middle", "Bottom"]);
    expect(option("Title place", "Automatic").getAttribute("aria-pressed")).toBe("true");
    await user.click(option("Title place", "Middle"));
    // With no title there is nowhere for it to sit: the question goes, and comes back with the place it had.
    await user.click(option("Title", "None"));
    expect(screen.queryByRole("group", { name: "Title place" })).toBeNull();
    await user.click(option("Title", "Small plain line"));
    expect(option("Title place", "Middle").getAttribute("aria-pressed")).toBe("true");
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    expect(apply.mock.calls[0]![2]).toMatchObject({ headline: "plain", titlePos: "middle" });
  });

  it("ends on the handle, the logo or a badge, with how the card comes in, and has the watermark apart with a place of its own", async () => {
    // (jsdom has no pictures: the logo "loads" at once.)
    HTMLImageElement.prototype.decode = () => Promise.resolve();
    const { bridge, user } = await openStudio();
    vi.spyOn(bridge, "chooseImage").mockResolvedValue("/Users/me/logo.png");
    toStep("Start, ending and logo");
    expect(within(screen.getByRole("group", { name: "Ending" })).getAllByRole("button").map((button) => button.firstChild?.textContent)).toEqual(["None", "Your handle", "Your logo", "Follow badge"]);
    // How the card comes in is asked only when the clip ends on a card; where the watermark is, only when there is one.
    expect(screen.queryByRole("group", { name: "How the card comes in" })).toBeNull();
    expect(screen.queryByRole("group", { name: "Watermark place" })).toBeNull();
    await user.click(option("Ending", /Your logo/));
    expect(within(screen.getByRole("group", { name: "How the card comes in" })).getAllByRole("button").map((button) => button.firstChild?.textContent)).toEqual(["Cut", "Fade", "Glow"]);
    // Without a logo the engine refuses in plain words; the button that chooses one is right there.
    await afterStep();
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    expect(await screen.findByText("The logo card needs your logo.")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Style Studio" })).toBeTruthy();
    const apply = vi.spyOn(bridge, "applyStyle");
    await user.click(screen.getByRole("button", { name: "Choose logo…" }));
    await screen.findByText("logo.png");
    await user.click(option("How the card comes in", /Fade/));
    await user.click(option("Watermark", /Your handle/));
    expect(within(screen.getByRole("group", { name: "Watermark place" })).getAllByRole("button").map((button) => button.textContent)).toEqual(["Top left", "Top right", "Bottom left", "Bottom right", "Bottom centre"]);
    await user.click(option("Watermark place", "Bottom centre"));
    await user.type(screen.getByLabelText(/^Your handle/), "@me");
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    expect(apply.mock.calls[0]![2]).toMatchObject({ ending: "logocard", cardIn: "fade", watermark: "handle", markPos: "bc", logo: "/Users/me/logo.png", handle: "@me" });
  });

  it("does not ask how a podcast clip starts: the hook is for gaming videos", async () => {
    await openStudio();
    toStep("Start, ending and logo");
    const groups = screen.getAllByRole("group").map((entry) => entry.getAttribute("aria-label"));
    expect(groups).toContain("Ending");
    expect(groups).not.toContain("Start");
  });

  it("asks how the clip starts first in the last step, and says in plain words when this clip has no best moment that can play", async () => {
    const why = "This clip's best moment is already at its start, so it plays from the beginning.";
    const { user } = await openStudio((bridge) => {
      const real = bridge.studioLook.bind(bridge);
      vi.spyOn(bridge, "studioLook").mockImplementation(async (key, clip, keys) => ({ ...(await real(key, clip, keys)), lead: null, no_lead: why }));
    }, true, "manual", { key: "youtube-speed", button: 0 });
    toStep("Start, ending and logo");
    const groups = screen.getAllByRole("group").map((entry) => entry.getAttribute("aria-label"));
    expect(groups.indexOf("Start")).toBeGreaterThanOrEqual(0);
    expect(groups.indexOf("Start")).toBeLessThan(groups.indexOf("Ending"));
    expect(within(screen.getByRole("group", { name: "Start" })).getAllByRole("button").map((button) => button.firstChild?.textContent)).toEqual(["Best moment first", "From the beginning"]);
    // The clip plays from its beginning to start with (it was never switched on): the reason comes with the choice of the best moment, and goes with it.
    expect(screen.queryByText(why)).toBeNull();
    await user.click(option("Start", /Best moment first/));
    expect(await screen.findByText(why)).toBeTruthy();
    await user.click(option("Start", /From the beginning/));
    expect(screen.queryByText(why)).toBeNull();
  });

  it("does not offer the moves, and carries a clip's own through untouched", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    for (const step of STEPS) {
      toStep(step);
      for (const gone of ["Opening", "Emphasis", "Cuts", "Card"]) expect(screen.queryByRole("group", { name: gone }), `${gone} on ${step}`).toBeNull();
    }
    expect(screen.queryByText("At the big moments")).toBeNull();
    expect(screen.queryByText("At a cut")).toBeNull();
    // A template that has moves (a slow push-in, a light leak at the cuts) keeps them when something else is changed in Manual.
    await user.click(template(/Slow push, light leak/));
    await user.click(option("Colour look", "Warm"));
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    const defaults = (served as unknown as StyleCatalog).defaults.podcast;
    expect(apply.mock.calls[0]![2]).toMatchObject({ look: "warm", opening: defaults.opening, emph: "pushin", cuts: "leak" });
  });

  it("leaves another clip its own card and moves when what is seen is taken to it, and takes a template's with it", async () => {
    // The second clip on screen has moves of its own, recorded when it was styled: a zoom at its big moments, a dip at its cuts.
    const moved = async (bridge: ReturnType<typeof createMockBridge>) => {
      const real = bridge.studioLook.bind(bridge);
      const defaults = (served as unknown as StyleCatalog).defaults.podcast;
      let first: string | null = null;
      vi.spyOn(bridge, "studioLook").mockImplementation(async (key, clip, keys) => {
        first ??= clip;
        const look = await real(key, clip, keys);
        return clip === first ? look : { ...look, clip: { ...look.clip, id: clip, studio_choice: { ...defaults, emph: "zoom", cuts: "dip", opening: "fade" } as never } };
      });
    };
    const { bridge, user } = await openStudio((bridge) => void moved(bridge));
    const apply = vi.spyOn(bridge, "applyStyle");
    await user.click(option("Captions", "Clean white"));
    const clip = screen.getByRole("combobox", { name: "Choose a clip" }) as HTMLSelectElement;
    await user.selectOptions(clip, clip.options[3]!.value);
    await waitFor(() => expect(screen.queryByText("Loading the clip…")).toBeNull());
    // What was chosen is still chosen; nothing on screen shows the moves, and they are that clip's own when it is applied.
    expect(option("Captions", "Clean white").getAttribute("aria-pressed")).toBe("true");
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    expect(apply.mock.calls[0]![1]).toBe(clip.options[3]!.value);
    expect(apply.mock.calls[0]![2]).toMatchObject({ capLook: "clean", emph: "zoom", cuts: "dip", opening: "fade" });
  });

  it("applies to all the clips what is seen and lets each keep its own moves, unless a template set them", async () => {
    const { bridge, user } = await openStudio();
    const all = vi.spyOn(bridge, "applyStyleToAll");
    await user.click(option("Captions", "Clean white"));
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    await waitFor(() => expect(all).toHaveBeenCalledTimes(1));
    expect(all.mock.calls[0]![1]).toMatchObject({ capLook: "clean", opening: "keep", emph: "keep", cuts: "keep" });
  });

  it("applies a template's own moves to all the clips, and keeps the song volume the person set", async () => {
    const { bridge, user } = await openStudio();
    const all = vi.spyOn(bridge, "applyStyleToAll");
    toStep("Music");
    fireEvent.change(screen.getByRole("slider", { name: "Song volume" }), { target: { value: "-20" } });
    await user.click(template(/Slow push, light leak/));
    toStep("Music");
    expect((screen.getByRole("slider", { name: "Song volume" }) as HTMLInputElement).value).toBe("-20");
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    await waitFor(() => expect(all).toHaveBeenCalledTimes(1));
    expect(all.mock.calls[0]![1]).toMatchObject({ emph: "pushin", cuts: "leak", opening: "vopen", musicVolume: -20 });
  });

  it("takes the person to the step that has what a refused choice is missing, and puts the keyboard on what a change of mode shows", async () => {
    const { user } = await openStudio();
    await user.click(option("Ending", /Your logo/));
    // Back on the templates, where there is no logo button: the refusal leads to step 6, where it is.
    toTemplates();
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    expect(await screen.findByText("The logo card needs your logo.")).toBeTruthy();
    await waitFor(() => expect(within(screen.getByRole("list", { name: "Steps" })).getByRole("button", { name: /Start, ending and logo/ }).getAttribute("aria-current")).toBe("step"));
    expect(screen.getByRole("button", { name: "Choose logo…" })).toBeTruthy();
    await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-ending"));
    // A change of mode from inside the panel leaves the keyboard on the panel that is shown, not on the page.
    toTemplates();
    await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-templates"));
    const link = screen.getByRole("button", { name: "Switch to Manual." });
    link.focus();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-ending"));
  });

  it("asks where the captions sit and how they arrive only while there are captions", async () => {
    const { user } = await openStudio();
    toStep("Captions");
    expect(screen.getByRole("group", { name: "Position" })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Animation" })).toBeTruthy();
    await user.click(option("Captions", "None"));
    expect(screen.queryByRole("group", { name: "Position" })).toBeNull();
    expect(screen.queryByRole("group", { name: "Animation" })).toBeNull();
    await user.click(option("Captions", "Bold Caps"));
    expect(screen.getByRole("group", { name: "Position" })).toBeTruthy();
  });

  it("makes the music plain: three choices with a line each, one slider with no numbers, and where the song comes from", async () => {
    const { bridge, user } = await openStudio((bridge) => {
      const real = bridge.getSettings.bind(bridge);
      vi.spyOn(bridge, "getSettings").mockImplementation(async () => ({ ...(await real()), music_folder: null }));
      vi.spyOn(bridge, "chooseFolder").mockResolvedValue("/Users/me/Songs");
    });
    const save = vi.spyOn(bridge, "saveSettings");
    toStep("Music");
    const panel = document.getElementById("studio-section-music")!;
    expect(within(screen.getByRole("group", { name: "Music" })).getAllByRole("button").map((button) => button.textContent)).toEqual(["No musicThe voice alone.", "Quiet under the voiceYour song plays softly the whole clip.", "Gets louder at the endSoft, then louder in the last seconds."]);
    expect(within(panel).getAllByRole("slider")).toHaveLength(1);
    expect(within(panel).getByRole("slider", { name: "Song volume" })).toBeTruthy();
    expect(panel.textContent).toContain("Quieter");
    expect(panel.textContent).toContain("Louder");
    expect(panel.textContent).not.toMatch(/dB|seconds it rises|How loud the song is/);
    expect(panel.querySelector("svg")).toBeNull();
    // No folder is set: it says so, and the folder is chosen right there.
    expect(await within(panel).findByText("No song folder is set, so clips have no music.")).toBeTruthy();
    await user.click(within(panel).getByRole("button", { name: "Choose music folder…" }));
    expect(await within(panel).findByText("Uses a song from your song folder.")).toBeTruthy();
    expect(save.mock.calls.at(-1)![0]).toMatchObject({ music_folder: "/Users/me/Songs" });
    // With no music the slider is off, and says why.
    await user.click(option("Music", /Quiet under the voice/));
    expect(within(panel).queryByText(/Nothing to set/)).toBeNull();
    await user.click(option("Music", /No music/));
    expect((within(panel).getByRole("slider", { name: "Song volume" }) as HTMLInputElement).disabled).toBe(true);
    expect(within(panel).getByText("Nothing to set: what is chosen above has no song.")).toBeTruthy();
  });

  it("keeps a song that gets louder at the end ending louder than it sits, whatever the slider is moved to", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    await user.click(option("Music", /Gets louder at the end/));
    const volume = screen.getByRole("slider", { name: "Song volume" }) as HTMLInputElement;
    fireEvent.change(volume, { target: { value: volume.max } });
    await afterStep();
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalledTimes(1));
    const sent = apply.mock.calls[0]![2];
    expect(sent.musicVolume).toBe(Number(volume.max));
    expect(sent.musicPeak).toBeGreaterThan(sent.musicVolume);
  });

  it("leaves the end of a rise as the clip had it when the song stays quiet, however the slider is moved", async () => {
    const { bridge, user } = await openStudio();
    const all = vi.spyOn(bridge, "applyStyleToAll");
    await user.click(option("Music", /Quiet under the voice/));
    const volume = screen.getByRole("slider", { name: "Song volume" }) as HTMLInputElement;
    const peak = (served as unknown as StyleCatalog).sections.flatMap((section) => section.numbers ?? []).find((spec) => spec.id === "peak")!.default;
    fireEvent.change(volume, { target: { value: volume.max } });
    fireEvent.change(volume, { target: { value: volume.min } });
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    await waitFor(() => expect(all).toHaveBeenCalledTimes(1));
    expect(all.mock.calls[0]![1]).toMatchObject({ musicVolume: Number(volume.min), musicPeak: peak });
  });

  it("shows as picture tiles the options a still can tell apart, whatever the list holds, and as words the ones that move or sound", async () => {
    await openStudio();
    const catalog = served as unknown as StyleCatalog;
    // Every option the list has for the frame is a tile: none is named in the screen.
    const frames = catalog.sections[0]!.groups[0]!.options.filter((one) => one.applies.includes("podcast"));
    const tiles = within(screen.getByRole("group", { name: "One person on screen" })).getAllByRole("button");
    expect(tiles.map((tile) => tile.textContent)).toEqual(frames.map((one) => one.label));
    expect(tiles.every((tile) => tile.classList.contains("studio-tile"))).toBe(true);
    expect(screen.getByRole("heading", { name: "One person on screen" })).toBeTruthy();
    expect(option("Captions", "Bold Caps").classList.contains("studio-tile")).toBe(true);
    expect(option("Animation", "One by one").classList.contains("studio-opt")).toBe(true);
    expect(option("Music", /No music/).classList.contains("studio-opt")).toBe(true);
    expect(option("Ending", /Follow badge/).classList.contains("studio-opt")).toBe(true);
    expect(option("Watermark", "None").classList.contains("studio-tile")).toBe(true);
  });

  it("asks for the headline's second line only when that headline is chosen", async () => {
    const { user } = await openStudio();
    expect(screen.queryByLabelText(/Second line under the headline/)).toBeNull();
    await user.click(option("Title", /With a second line/));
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
    await user.click(option("Title", /With a second line/));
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
    await user.click(option("Ending", /Your handle/));
    await afterStep();
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    expect(await screen.findByText("The handle card needs your handle.")).toBeTruthy();
    const apply = vi.spyOn(bridge, "applyStyle");
    await user.type(screen.getByLabelText(/^Your handle/), "@yourname");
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
    await user.click(option("Title", /With a second line/));
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(1));
    await user.type(screen.getByLabelText(/Second line under the headline/), "From the full episode");
    toStep("Music");
    const volume = screen.getByRole("slider", { name: "Song volume" }) as HTMLInputElement;
    const quieter = String(Number(volume.value) - 1);
    fireEvent.change(volume, { target: { value: quieter } });
    expect((screen.getByRole("slider", { name: "Song volume" }) as HTMLInputElement).value).toBe(quieter);
    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(asked).toHaveBeenCalledTimes(1);
    await user.click(option("One person on screen", "Full screen"));
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(2));
  });

  it("applies the music numbers that were set, with the rest of the choice", async () => {
    const { bridge, user } = await openStudio();
    const apply = vi.spyOn(bridge, "applyStyle");
    toStep("Music");
    const volume = screen.getByRole("slider", { name: "Song volume" }) as HTMLInputElement;
    fireEvent.change(volume, { target: { value: "-20" } });
    await user.click(option("One person on screen", "Full screen"));
    await user.click(screen.getByRole("button", { name: "Apply to this clip" }));
    await waitFor(() => expect(apply).toHaveBeenCalled());
    expect(apply.mock.calls[0]![2]).toMatchObject({ frame: "solo", musicVolume: -20 });
  });

  it("answers the keyboard: steps by number from either mode, T for the toggle, Cmd+Return applies to the clip, Cmd+S saves, Esc goes back, ? lists the keys; nothing while typing", async () => {
    const { bridge, user } = await openStudio(undefined, true, "templates");
    const apply = vi.spyOn(bridge, "applyStyle");
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    // 1 to 6 go to the six steps of Manual, from the templates too (the one that has the focus is the step named in the shortcut's list).
    await user.keyboard("3");
    await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-title"));
    expect(scroll).toHaveBeenCalled();
    // T goes to the templates and back to the step Manual was on.
    await user.keyboard("t");
    expect(screen.getByRole("group", { name: "Templates" })).toBeTruthy();
    await user.keyboard("t");
    expect(within(screen.getByRole("list", { name: "Steps" })).getByRole("button", { name: /Title/ }).getAttribute("aria-current")).toBe("step");
    await user.keyboard("5");
    await waitFor(() => expect(document.activeElement?.id).toBe("studio-section-music"));
    // The list of keys opens on "?" and from the Shortcuts link, and closes on Esc without leaving the studio.
    await user.keyboard("?");
    const dialog = await screen.findByRole("dialog", { name: "Keyboard shortcuts" });
    expect(within(dialog).getByText("Apply to this clip")).toBeTruthy();
    expect(within(dialog).getByText("Go to 3. Title")).toBeTruthy();
    expect(within(dialog).getByText("Templates or Manual")).toBeTruthy();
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
