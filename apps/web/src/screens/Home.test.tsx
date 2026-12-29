import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge, type Scenario } from "../bridge/mock";
import type { EngineEvent } from "../bridge/types";
import { BridgeProvider } from "../context";
import { jobView, steps } from "../test-jobs";
import { Home } from "./Home";

function home(scenario: Scenario = "home", bridge = createMockBridge(scenario, { fast: true, freeze: true })) {
  const onOpen = vi.fn();
  render(
    <BridgeProvider bridge={bridge}>
      <Home onOpen={onOpen} />
    </BridgeProvider>,
  );
  return { bridge, onOpen };
}

const pressed = (name: string) => screen.getByRole("button", { name }).getAttribute("aria-pressed");

describe("Home", () => {
  it("starts a job with the link and the choices, and opens it", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    const button = screen.getByRole("button", { name: "Find clips" });
    expect(button.hasAttribute("disabled")).toBe(true);
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "10" }));
    await user.click(button);
    await waitFor(() => expect(onOpen).toHaveBeenCalledOnce());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ input: "https://youtu.be/abc", content_type: "auto", count: "10", length: null, layout: null, style: null, cleanup: "auto" }));
    expect(onOpen.mock.calls[0][0].jobId).toBeGreaterThan(0);
  });

  it("sends the clip length and the edit style, both and mix to begin with, and only asks a podcast for them", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    expect(pressed("Both")).toBe("true");
    expect(pressed("Mix")).toBe("true");
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "Short" }));
    await user.click(screen.getByRole("button", { name: "Punch" }));
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalledOnce());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ lengths: "short", edit_style: "punch" }));
    await user.click(screen.getByRole("button", { name: "Gaming" }));
    expect(screen.queryByRole("group", { name: "Clip length" })).toBeNull();
    expect(screen.queryByRole("group", { name: "Edit style" })).toBeNull();
  });

  it("shows a small AI cost on each past video", async () => {
    home();
    expect((await screen.findAllByText(/\$0\.42 AI \(in your plan\)/)).length).toBeGreaterThan(0);
  });

  it("takes a YouTube or a Twitch link", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    const field = screen.getByLabelText("Video link");
    expect(field.getAttribute("placeholder")).toBe("Paste a YouTube, Twitch or Kick link");
    await user.type(field, "https://www.twitch.tv/videos/2927770277");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalledOnce());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ input: "https://www.twitch.tv/videos/2927770277" }));
  });

  it("starts on Auto, says what the guess is, and sends the kind the person picks instead when they pick one", async () => {
    const user = userEvent.setup();
    const { bridge } = home();
    const find = vi.spyOn(bridge, "findClips");
    const auto = () => within(screen.getByRole("group", { name: "Kind of video" })).getByRole("button", { name: "Auto" }).getAttribute("aria-pressed");
    expect(auto()).toBe("true");
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/elden-ring-boss");
    expect(await screen.findByText("Looks like gaming")).toBeTruthy();
    // The guess is only shown: Auto stays picked, and the job is sent as "auto" for the app to settle.
    expect(auto()).toBe("true");
    await user.click(screen.getByRole("button", { name: "Podcast" }));
    expect(screen.queryByText("Looks like gaming")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(find).toHaveBeenCalledWith(expect.objectContaining({ content_type: "podcast" })));
  });

  it("sends the more options that were changed, and refuses times that are not times", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "More options" }));
    await user.type(screen.getByLabelText("Look from"), "soon");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    expect((await screen.findByRole("alert")).textContent).toContain("needs times like 1:30");
    expect(find).not.toHaveBeenCalled();
    await user.clear(screen.getByLabelText("Look from"));
    await user.type(screen.getByLabelText("Look from"), "1:30");
    await user.type(screen.getByLabelText("Look until"), "10:00");
    await user.type(screen.getByLabelText("What to look for"), "only the funny parts");
    await user.type(screen.getByLabelText("Shortest clip in seconds"), "15");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalled());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ from: 90, to: 600, instruction: "only the funny parts", length: [15, 60] }));
  });

  it("shows swear words as said unless the choice is changed, for this video only", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "More options" }));
    expect((screen.getByLabelText("Swear words") as HTMLSelectElement).value).toBe("show");
    await user.selectOptions(screen.getByLabelText("Swear words"), "star");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalled());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ swears: "star" }));
  });

  it("finds the language from the sound unless Hindi / Hinglish or English is chosen in More options", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "More options" }));
    const language = screen.getByLabelText("Spoken language") as HTMLSelectElement;
    expect(language.value).toBe("");
    expect(Array.from(language.options).map((option) => option.textContent)).toEqual(["Auto", "English", "Hindi / Hinglish"]);
    await user.selectOptions(language, "hi");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalled());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ language: "hi" }));
  });

  it("uses the person's own subtitle file instead of listening when one is chosen in More options, and can take it out again", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "More options" }));
    expect(screen.getByText("None: Clipkit listens to the video.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Choose a subtitle file" }));
    expect(await screen.findByText("My video.srt")).toBeTruthy();
    expect(screen.getByText(/used instead of listening to the video/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Take the subtitle file out" }));
    expect(screen.getByText("None: Clipkit listens to the video.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Choose a subtitle file" }));
    await screen.findByText("My video.srt");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalled());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ subtitles: "/Users/you/Movies/My video.srt" }));
  });

  it("sends no subtitles unless a file is chosen, and nothing happens when the picker is closed", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    vi.spyOn(bridge, "chooseSubtitles").mockResolvedValue(null);
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "More options" }));
    await user.click(screen.getByRole("button", { name: "Choose a subtitle file" }));
    expect(screen.getByText("None: Clipkit listens to the video.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalled());
    expect(find.mock.calls[0]![0]).not.toHaveProperty("subtitles");
  });

  it("sends no language when it is left on Auto", async () => {
    const user = userEvent.setup();
    const { bridge, onOpen } = home();
    const find = vi.spyOn(bridge, "findClips");
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalled());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ language: null }));
  });

  it("starts on the swear words choice saved in Settings", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    await bridge.saveSettings({ ...(await bridge.getSettings()), swears: "star_mute" });
    home("home", bridge);
    await user.click(screen.getByRole("button", { name: "More options" }));
    await waitFor(() => expect((screen.getByLabelText("Swear words") as HTMLSelectElement).value).toBe("star_mute"));
  });

  it("lists the videos made before, with their clips and exports", async () => {
    const user = userEvent.setup();
    const { onOpen } = home();
    const row = await screen.findByRole("button", { name: /IShowSpeed plays GTA 6/ });
    expect(row.textContent).toContain("5 clips · 5 exported");
    await user.click(row);
    expect(onOpen).toHaveBeenCalledWith({ key: "youtube-speed", jobId: null });
  });

  describe("deleting a past video", () => {
    const rowOf = async (name: RegExp) => (await screen.findByRole("button", { name })).closest(".video-item") as HTMLElement;

    it("asks first, in plain words, and deletes nothing until the person says so", async () => {
      const user = userEvent.setup();
      const { bridge } = home();
      const remove = vi.spyOn(bridge, "deleteVideo");
      await user.click(within(await rowOf(/IShowSpeed plays GTA 6/)).getByRole("button", { name: "Delete this video" }));
      const dialog = await screen.findByRole("dialog", { name: "Delete this video?" });
      const words = dialog.textContent ?? "";
      expect(words).toContain("IShowSpeed plays GTA 6");
      expect(words).toContain("removes the downloaded video, its clips and their previews from Clipkit");
      await waitFor(() => expect(dialog.textContent).toMatch(/frees about \d/));
      expect(words).toContain("Clips you already exported are not touched");
      await waitFor(() => expect(dialog.textContent).toContain("They stay in /Users/you/Movies/Clipkit"));
      await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
      expect(screen.queryByRole("dialog")).toBeNull();
      expect(remove).not.toHaveBeenCalled();
      expect(screen.getByRole("button", { name: /IShowSpeed plays GTA 6/ })).toBeTruthy();
    });

    it("deletes the video once confirmed and takes it off the list", async () => {
      const user = userEvent.setup();
      const { bridge } = home();
      const remove = vi.spyOn(bridge, "deleteVideo");
      await user.click(within(await rowOf(/IShowSpeed plays GTA 6/)).getByRole("button", { name: "Delete this video" }));
      await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete video" }));
      await waitFor(() => expect(screen.queryByRole("button", { name: /IShowSpeed plays GTA 6/ })).toBeNull());
      expect(remove).toHaveBeenCalledExactlyOnceWith("youtube-speed");
      expect(screen.queryByRole("dialog")).toBeNull();
      // The others are still there.
      expect(screen.getByRole("button", { name: /Why we sleep/ })).toBeTruthy();
    });

    it("keeps the box open and says why when the engine refuses (the video is being worked on)", async () => {
      const user = userEvent.setup();
      const { bridge } = home();
      vi.spyOn(bridge, "deleteVideo").mockRejectedValue({ code: "busy", message: "This video is being worked on right now.", fix: "Stop it first (Cancel), then delete it.", subject: null, detail: null });
      await user.click(within(await rowOf(/IShowSpeed plays GTA 6/)).getByRole("button", { name: "Delete this video" }));
      await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete video" }));
      expect(await screen.findByText("This video is being worked on right now.")).toBeTruthy();
      expect(screen.getByText("Stop it first (Cancel), then delete it.")).toBeTruthy();
      expect(screen.getByRole("dialog")).toBeTruthy();
      expect(screen.getByRole("button", { name: /IShowSpeed plays GTA 6/ })).toBeTruthy();
    });
  });

  it("lists a video that is being made, with the step it is on, and opens it", async () => {
    const user = userEvent.setup();
    const { onOpen } = home("waiting");
    const row = await screen.findByRole("button", { name: /How to Build a Startup/ });
    expect(row.textContent).toContain("Making · Transcript");
    await user.click(row);
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ key: "youtube-startup", jobId: 1 }));
    // It is in the list above, so it is not repeated under Past videos.
    expect(screen.getAllByRole("button", { name: /How to Build a Startup/ })).toHaveLength(1);
  });

  it("lists a second video as waiting in line, by its link", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    const options = { input: "https://youtu.be/second", content_type: "podcast" as const, count: "auto" as const, length: null, lengths: "both" as const, edit_style: null, from: null, to: null, instruction: null, layout: null, style: null, cleanup: "auto" as const, sounds_on: false, sounds_volume: 1, swears: "show" as const, language: null };
    await bridge.findClips({ ...options, input: "https://youtu.be/first" });
    const queued = await bridge.findClips(options);
    expect(queued.state).toBe("queued");
    expect(queued.waiting).toEqual({ place: 2, behind: "How to Build a Startup in 2026: The Full Interview" });
    const { onOpen } = home("home", bridge);
    const row = await screen.findByRole("button", { name: /youtu\.be\/second/ });
    expect(row.textContent).toContain("Waiting · 2nd in line");
    expect(screen.getByRole("button", { name: /How to Build a Startup/ }).textContent).toContain("Making · Download");
    await user.click(row);
    expect(onOpen).toHaveBeenCalledWith({ key: null, jobId: queued.id });
  });

  it("keeps the list live: waiting, then making, then done; a cancelled job goes", async () => {
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    let send: (event: EngineEvent) => void = () => {};
    bridge.onEvent = async (listener) => {
      send = listener;
      return () => {};
    };
    home("home", bridge);
    const list = () => screen.queryByRole("region", { name: "Videos in progress" });
    const push = (job: Parameters<typeof jobView>[0]) => act(() => send({ type: "job", job: jobView(job) }));
    expect(list()).toBeNull();
    push({ id: 5, state: "queued", title: "https://youtu.be/new", steps: steps(0, true), waiting: null });
    expect((await screen.findByRole("button", { name: /youtu\.be\/new/ })).textContent).toContain("Waiting to start");
    push({ id: 5, state: "running", title: "https://youtu.be/new", steps: steps(2, true), waiting: { place: 2, behind: "Other" } });
    await waitFor(() => expect(screen.getByRole("button", { name: /youtu\.be\/new/ }).textContent).toContain("Waiting · 2nd in line"));
    push({ id: 5, state: "running", title: "Real title", video_key: "k", steps: steps(3), clips_done: 2, clips_total: 8 });
    await waitFor(() => expect(screen.getByRole("button", { name: /Real title/ }).textContent).toContain("Making · Rendering"));
    expect(screen.getByRole("button", { name: /Real title/ }).textContent).toContain("2 of 8 clips");
    push({ id: 5, state: "done", title: "Real title", video_key: "k", steps: steps(4) });
    await waitFor(() => expect(within(list()!).getByRole("button", { name: /Real title/ }).textContent).toContain("Done"));
    push({ id: 6, state: "failed", title: "Bad one" });
    await waitFor(() => expect(screen.getByRole("button", { name: /Bad one/ }).textContent).toContain("Stopped"));
    push({ id: 6, state: "cancelled", title: "Bad one" });
    await waitFor(() => expect(screen.queryByRole("button", { name: /Bad one/ })).toBeNull());
  });
});
