import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge, type Scenario } from "../bridge/mock";
import { BridgeProvider, DownloadsProvider } from "../context";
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

  it("shows a download that stopped as Resume, with what is saved", async () => {
    setup("paused");
    await screen.findByText("Claude Code: ready");
    await screen.findByRole("button", { name: "Resume" });
    expect(screen.getByText(/of 574 MB saved/)).toBeTruthy();
  });
});
