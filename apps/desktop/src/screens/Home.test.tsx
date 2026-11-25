import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge, type Scenario } from "../bridge/mock";
import { BridgeProvider } from "../context";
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
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ input: "https://youtu.be/abc", content_type: "podcast", count: "10", length: null, layout: null, style: null, cleanup: "auto" }));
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
    expect(field.getAttribute("placeholder")).toBe("Paste a YouTube or Twitch link");
    await user.type(field, "https://www.twitch.tv/videos/2927770277");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(onOpen).toHaveBeenCalledOnce());
    expect(find).toHaveBeenCalledWith(expect.objectContaining({ input: "https://www.twitch.tv/videos/2927770277" }));
  });

  it("sets Podcast or Gaming from the app's guess until the person chooses", async () => {
    const user = userEvent.setup();
    home();
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/elden-ring-boss");
    await waitFor(() => expect(pressed("Gaming")).toBe("true"));
    await user.click(screen.getByRole("button", { name: "Podcast" }));
    await user.clear(screen.getByLabelText("Video link"));
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/minecraft-gameplay");
    await new Promise((done) => setTimeout(done, 500));
    expect(pressed("Podcast")).toBe("true");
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

  it("offers a way back to a video that is being made", async () => {
    const { onOpen } = home("waiting");
    const button = await screen.findByRole("button", { name: "See progress" });
    button.click();
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ key: "youtube-startup" }));
  });
});
