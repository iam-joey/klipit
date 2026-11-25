import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge, type Scenario } from "../bridge/mock";
import { BridgeProvider, OpenSetupProvider } from "../context";
import { rememberFind } from "../lib/find";
import { Results } from "./Results";
import { SendReport } from "./SendReport";

const options = { input: "https://youtu.be/x", content_type: "podcast" as const, count: "auto" as const, length: null, lengths: "both" as const, edit_style: "mix" as const, from: null, to: null, instruction: null, layout: null, style: null, cleanup: "auto" as const, sounds_on: false, sounds_volume: 1, swears: "show" as const };

/** A find that fails the way the scenario says, on the Results screen, with a Setup screen to go to. */
async function failed(scenario: Scenario) {
  const bridge = createMockBridge(scenario, { fast: true, freeze: true });
  const openSetup = vi.fn();
  rememberFind(options);
  const job = await bridge.findClips(options);
  render(
    <BridgeProvider bridge={bridge}>
      <OpenSetupProvider value={openSetup}>
        <Results target={{ key: null, jobId: job.id }} onBack={() => {}} onRestart={() => {}} />
      </OpenSetupProvider>
    </BridgeProvider>,
  );
  const alert = await screen.findByRole("alert");
  const buttons = () => screen.getAllByRole("button").map((button) => button.textContent);
  return { bridge, openSetup, alert, buttons };
}

describe("a failed find says what happened and what to do", () => {
  const cases: [Scenario, string, string[]][] = [
    ["fail_limit", "Your Claude Code plan has hit its usage limit.", ["Try again", "Send report"]],
    ["fail_overloaded", "Claude Code is overloaded right now.", ["Try again", "Send report"]],
    ["fail_signed_out", "Claude Code is not signed in.", ["Sign in", "Try again", "Send report"]],
    ["fail_no_key", "No Deepgram key is saved yet.", ["Add key", "Send report"]],
    ["fail_key", "Deepgram did not accept the key.", ["Check key", "Send report"]],
    ["fail_credit", "The Deepgram account has no credit left.", ["Open setup", "Try again", "Send report"]],
    ["fail_offline", "No internet connection.", ["Try again", "Send report"]],
    ["fail_rate", "YouTube is limiting downloads from this Mac for now.", ["Try again", "Send report"]],
    ["fail_disk", "This Mac's disk is full.", ["Try again", "Send report"]],
    ["fail_render", "The video could not be made.", ["Try again", "Send report"]],
    ["fail_tool", "ffmpeg is not installed.", ["Send report"]],
    ["fail_geo", "This video is not available in your country.", ["Send report"]],
  ];
  for (const [scenario, message, wanted] of cases) {
    it(`${scenario}: ${message}`, async () => {
      const { alert, buttons } = await failed(scenario);
      expect(within(alert).getByText(message)).toBeTruthy();
      // The engine's second sentence is there too: what to do.
      expect(alert.querySelectorAll("div").length).toBeGreaterThan(1);
      const found = buttons().filter((name) => wanted.includes(name ?? ""));
      expect(found).toEqual(wanted);
    });
  }

  it("offers the video file, not Try again, for a video that cannot be downloaded", async () => {
    const { buttons } = await failed("fail_geo");
    expect(screen.getByText("Use the video file instead")).toBeTruthy();
    expect(buttons()).not.toContain("Try again");
  });

  it("Add key opens Setup", async () => {
    const user = userEvent.setup();
    const { openSetup } = await failed("fail_no_key");
    await user.click(screen.getByRole("button", { name: "Add key" }));
    expect(openSetup).toHaveBeenCalledOnce();
  });

  it("Sign in opens Claude Code's own sign-in and says to come back and try again", async () => {
    const user = userEvent.setup();
    const { bridge } = await failed("fail_signed_out");
    const open = vi.spyOn(bridge, "openSignIn");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(open).toHaveBeenCalledWith("claude");
    await screen.findByText(/Finish signing in/);
  });

  it("Try again starts the same find again", async () => {
    const user = userEvent.setup();
    const { bridge } = await failed("fail_offline");
    const again = vi.spyOn(bridge, "findClips");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(again).toHaveBeenCalledWith(expect.objectContaining({ input: "https://youtu.be/x" }));
  });
});

describe("Send report", () => {
  function open(scenario: Scenario = "all_good") {
    const bridge = createMockBridge(scenario, { fast: true, freeze: true });
    render(
      <BridgeProvider bridge={bridge}>
        <SendReport variant="secondary" />
      </BridgeProvider>,
    );
    return bridge;
  }

  it("says what is left out, makes the report with the note, and says to send the file to the team", async () => {
    const user = userEvent.setup();
    const bridge = open();
    const send = vi.spyOn(bridge, "sendReport");
    await user.click(screen.getByRole("button", { name: "Send report" }));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText(/leaves out your keys, what is said in your videos/)).toBeTruthy();
    await user.type(within(dialog).getByLabelText("What went wrong"), "It stopped at writing down");
    await user.click(within(dialog).getByRole("button", { name: "Make report" }));
    await screen.findByText("Clipkit report 2026-11-26.zip");
    expect(send).toHaveBeenCalledWith("It stopped at writing down");
    expect(screen.getByText("Send this file to the Clipkit team.")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows why when the report could not be made, and lets the person try again", async () => {
    const user = userEvent.setup();
    open("report_fails");
    await user.click(screen.getByRole("button", { name: "Send report" }));
    await user.click(screen.getByRole("button", { name: "Make report" }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("This Mac's disk is full.")).toBeTruthy();
    await waitFor(() => expect(screen.getByRole("button", { name: "Make report" }).hasAttribute("disabled")).toBe(false));
  });
});
