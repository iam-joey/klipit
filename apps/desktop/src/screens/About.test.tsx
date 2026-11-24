import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge, type Scenario } from "../bridge/mock";
import { BridgeProvider, DownloadsProvider } from "../context";
import { UpdateBanner } from "./About";
import { Settings } from "./Settings";

function open(scenario: Scenario = "ready") {
  const bridge = createMockBridge(scenario, { fast: true, freeze: true });
  render(
    <BridgeProvider bridge={bridge}>
      <DownloadsProvider>
        <UpdateBanner />
        <Settings onOpenSetup={vi.fn()} />
      </DownloadsProvider>
    </BridgeProvider>,
  );
  return bridge;
}

describe("Settings: About", () => {
  it("shows the app's version and looks for updates when asked", async () => {
    const user = userEvent.setup();
    open();
    expect(await screen.findByText("Clipkit 0.1.0")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Check for updates" }));
    expect(await screen.findByText("You have the latest version.")).toBeTruthy();
  });

  it("lists every program inside the app with its licence, and goes back to Settings", async () => {
    const user = userEvent.setup();
    open();
    await user.click(await screen.findByRole("button", { name: "Licences…" }));
    expect(await screen.findByText("Clipkit version 0.1.0")).toBeTruthy();
    for (const name of ["FFmpeg 9.1", "whisper.cpp", "Node.js", "yt-dlp", "Certificate authorities", "Caption drawing program", "Caption fonts", "YuNet", "MediaPipe", "Starter sound effects"]) {
      expect(screen.getByText(new RegExp(`^${name}`))).toBeTruthy();
    }
    expect(screen.getByText(/GNU General Public Licence, version 3/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Back to Settings" }));
    expect(await screen.findByRole("heading", { name: "Settings" })).toBeTruthy();
  });

  it("copies the stats as plain text", async () => {
    const user = userEvent.setup();
    const bridge = open();
    const copy = vi.spyOn(bridge, "copyText");
    await user.click(await screen.findByRole("button", { name: "Copy my stats" }));
    await waitFor(() => expect(copy).toHaveBeenCalledWith(expect.stringContaining("no video names, links or text")));
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
  });
});

describe("Settings: logs", () => {
  it("opens the logs folder", async () => {
    const user = userEvent.setup();
    const bridge = open();
    const opened = vi.spyOn(bridge, "openLogsFolder");
    await user.click(await screen.findByRole("button", { name: "Open logs folder" }));
    expect(opened).toHaveBeenCalledOnce();
  });

  it("copies the recent logs as plain text, apart from the stats", async () => {
    const user = userEvent.setup();
    const bridge = open();
    const copy = vi.spyOn(bridge, "copyText");
    await user.click(await screen.findByRole("button", { name: "Copy recent logs" }));
    await waitFor(() => expect(copy).toHaveBeenCalledWith(expect.stringContaining("the last lines of the log")));
    expect(await screen.findByRole("button", { name: "Copied" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Copy my stats" })).toBeTruthy();
  });
});

describe("The update banner", () => {
  it("is not shown when there is nothing to install", async () => {
    open();
    await screen.findByText("Clipkit 0.1.0");
    expect(screen.queryByText(/is ready\./)).toBeNull();
  });

  it("offers a restart when a new version is downloaded", async () => {
    const user = userEvent.setup();
    const bridge = open("update_ready");
    const install = vi.spyOn(bridge, "installUpdate");
    expect(await screen.findByText("Version 0.1.1 is ready.")).toBeTruthy();
    await user.click(screen.getAllByRole("button", { name: "Restart to update" })[0]);
    expect(install).toHaveBeenCalled();
  });
});
