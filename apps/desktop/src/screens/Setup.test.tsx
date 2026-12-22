import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge, type Scenario } from "../bridge/mock";
import { BridgeProvider, DownloadsProvider } from "../context";
import { setWeb } from "../lib/platform";
import { Setup } from "./Setup";

function setup(scenario: Scenario, onContinue = vi.fn()) {
  const bridge = createMockBridge(scenario, { fast: true, freeze: true });
  render(
    <BridgeProvider bridge={bridge}>
      <DownloadsProvider>
        <Setup onContinue={onContinue} />
      </DownloadsProvider>
    </BridgeProvider>,
  );
  return { bridge, onContinue };
}

const continueButton = () => screen.getByRole("button", { name: "Continue" });

describe("Setup", () => {
  it("offers the Deepgram key first and Whisper second, and downloads nothing by itself", async () => {
    const { bridge } = setup("fresh");
    const spy = vi.spyOn(bridge, "downloadModel");
    await screen.findByText("Claude Code: ready");
    const headings = screen.getAllByRole("heading", { level: 3 }).map((heading) => heading.textContent);
    expect(headings).toEqual(["Add your Deepgram key", "Or download Whisper"]);
    expect(screen.getByText(/About 0.6 GB\. Free and private/)).toBeTruthy();
    expect(spy).not.toHaveBeenCalled();
    // The thinking line has its tick, the speech line does not, so Continue waits.
    expect(continueButton().hasAttribute("disabled")).toBe(true);
  });

  it("names the model the thinking line will use: Sonnet unless the person chose another", async () => {
    const { bridge } = setup("fresh");
    await screen.findByText("Claude Code: ready");
    expect(screen.getByText("Sonnet 5.5")).toBeTruthy();
    expect(screen.getByText("Opus uses your plan fastest.")).toBeTruthy();
    await bridge.saveSettings({ ...(await bridge.getSettings()), thinking_models: { claude: "claude-haiku-5-5" } });
    await userEvent.setup().click(screen.getByRole("button", { name: "Check again" }));
    await screen.findByText("Haiku 5.5");
    expect(screen.queryByText("Sonnet 5.5")).toBeNull();
  });

  it("ticks the speech line when the key is accepted, and Continue opens the next screen", async () => {
    const user = userEvent.setup();
    const { onContinue } = setup("fresh");
    await screen.findByText("Claude Code: ready");
    await user.type(screen.getByLabelText("Deepgram key"), "good-key-123");
    await user.click(screen.getByRole("button", { name: "Save and check" }));
    await screen.findByText("Key saved");
    await waitFor(() => expect(continueButton().hasAttribute("disabled")).toBe(false));
    expect(screen.getByRole("status").textContent).toBe("Ready");
    await user.click(continueButton());
    expect(onContinue).toHaveBeenCalledOnce();
  });

  it("shows a refused key as a plain message, what to do, and Details for the technical text", async () => {
    const user = userEvent.setup();
    setup("fresh");
    await screen.findByText("Claude Code: ready");
    await user.type(screen.getByLabelText("Deepgram key"), "bad-key");
    await user.click(screen.getByRole("button", { name: "Save and check" }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("Deepgram did not accept the key.")).toBeTruthy();
    expect(within(alert).getByText("Check the key, or save a new one.")).toBeTruthy();
    expect(within(alert).queryByText(/HTTP 401/)).toBeNull();
    await user.click(within(alert).getByRole("button", { name: "Details" }));
    expect(within(alert).getByText(/HTTP 401/)).toBeTruthy();
    expect(continueButton().hasAttribute("disabled")).toBe(true);
  });

  it("explains a signed-out Claude Code, opens the sign-in, and Check again clears it", async () => {
    const user = userEvent.setup();
    const { bridge } = setup("signed_out");
    await screen.findByText("Claude Code is installed but not signed in.");
    const open = vi.spyOn(bridge, "openSignIn");
    await user.click(screen.getByRole("button", { name: "Open sign-in" }));
    expect(open).toHaveBeenCalledWith("claude");
    await user.click(screen.getByRole("button", { name: "Check again" }));
    await screen.findByText("Claude Code: ready");
    expect(screen.queryByText("Claude Code is installed but not signed in.")).toBeNull();
  });

  it("says when the plan is at its limit and offers Codex, an API key, or later", async () => {
    setup("at_limit");
    await screen.findByText("Your Claude plan is at its limit.");
    expect(screen.getByText(/Try Codex or an API key, or come back later/)).toBeTruthy();
    expect(screen.getByRole("button", { name: /ChatGPT/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /API key/ })).toBeTruthy();
  });

  it("asks for a thinking model when none is installed, with three steps for each", async () => {
    const user = userEvent.setup();
    setup("none");
    await screen.findByText("Clipkit needs a thinking model. Pick the one you already pay for.");
    for (const name of [/Claude/, /ChatGPT/, /API key/]) {
      await user.click(screen.getByRole("button", { name }));
      expect(screen.getAllByRole("listitem")).toHaveLength(3);
    }
    fireEvent.click(screen.getByRole("button", { name: /Claude/ }));
    expect(screen.getByText("Install Claude Code.")).toBeTruthy();
  });

  it("in the web app offers only a pasted key (a server has no Claude Code to sign in to), with the key form showing at once", async () => {
    setWeb(true);
    try {
      setup("none");
      await screen.findByText("Clipkit needs a thinking model. Pick the one you already pay for.");
      expect(screen.queryByRole("button", { name: /ChatGPT/ })).toBeNull();
      expect(screen.queryByRole("button", { name: /Install Claude Code/ })).toBeNull();
      expect(await screen.findByLabelText("API key")).toBeTruthy();
    } finally {
      setWeb(false);
    }
  });

  it("shows a download that stopped as Resume, with what is saved", async () => {
    setup("paused");
    await screen.findByText("Claude Code: ready");
    await screen.findByRole("button", { name: "Resume" });
    expect(screen.getByText(/of 574 MB saved/)).toBeTruthy();
  });

  it("also checks the app's programs, the disk, the music folder and this Mac, and ticks Continue when the rest is fine", async () => {
    const user = userEvent.setup();
    const { bridge } = setup("all_good");
    await screen.findByText("All of them start.");
    expect(screen.getByText("215 GB free.")).toBeTruthy();
    expect(screen.getByText("MacBook Air · 24 GB · 8 cores")).toBeTruthy();
    // No music folder is not a stop: the clips just have no music.
    expect(screen.getByText(/No folder chosen, so clips have no music/)).toBeTruthy();
    await waitFor(() => expect(continueButton().hasAttribute("disabled")).toBe(false));
    // Choosing one is one button, and says what was found.
    const save = vi.spyOn(bridge, "saveSettings");
    await user.click(screen.getByRole("button", { name: "Choose folder" }));
    await screen.findByText(/16 songs found: hype 10, inspiring 10/);
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ music_folder: "/Users/you/Desktop/Clips" }));
  });

  it("warns about little disk room but does not stop Continue", async () => {
    setup("low_disk");
    await screen.findByText(/Only 6.2 GB is free/);
    await waitFor(() => expect(continueButton().hasAttribute("disabled")).toBe(false));
  });

  it("stops Continue when a program of the app will not start, and says part of the app is missing", async () => {
    setup("tools_broken");
    await screen.findByText(/ffmpeg will not start/);
    expect(screen.getByText(/download the app again and replace this copy/)).toBeTruthy();
    expect(continueButton().hasAttribute("disabled")).toBe(true);
  });

  it("says a music folder that is gone is not there, as a warning only", async () => {
    setup("music_missing");
    await screen.findByText(/This folder is not there. Plug the drive back in/);
    await waitFor(() => expect(continueButton().hasAttribute("disabled")).toBe(false));
  });

  it("opens with its own words when something has gone missing, and from Settings", async () => {
    const bridge = createMockBridge("all_good", { fast: true, freeze: true });
    const { rerender } = render(
      <BridgeProvider bridge={bridge}>
        <DownloadsProvider>
          <Setup onContinue={() => {}} intro="missing" />
        </DownloadsProvider>
      </BridgeProvider>,
    );
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("One thing needs fixing");
    rerender(
      <BridgeProvider bridge={bridge}>
        <DownloadsProvider>
          <Setup onContinue={() => {}} intro="check" />
        </DownloadsProvider>
      </BridgeProvider>,
    );
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Checklist");
  });
});
