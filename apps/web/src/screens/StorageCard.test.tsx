import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { BridgeProvider, DownloadsProvider } from "../context";
import { Settings } from "./Settings";

function open() {
  const bridge = createMockBridge("ready", { fast: true, freeze: true });
  render(
    <BridgeProvider bridge={bridge}>
      <DownloadsProvider>
        <Settings onOpenSetup={vi.fn()} />
      </DownloadsProvider>
    </BridgeProvider>,
  );
  return { bridge };
}

const card = async () => (await screen.findByRole("heading", { name: "Storage" })).closest("section") as HTMLElement;
const rowOf = async (title: string) => (await within(await card()).findByText(title)).closest(".setting") as HTMLElement;

describe("Settings: Storage", () => {
  it("says how much room Clipkit takes and lists the videos, the biggest first, with size and date", async () => {
    open();
    const storage = await card();
    await within(storage).findByText(/Clipkit uses .+ on this server, .+ of it for videos/);
    await waitFor(() => expect(within(storage).getAllByRole("button", { name: /^Delete / }).length).toBeGreaterThan(1));
    const titles = [...storage.querySelectorAll(".setting .label strong")].map((title) => title.textContent);
    expect(titles).toEqual(["Why we sleep: a long conversation", "A talk from last quarter", "IShowSpeed plays GTA 6", "SHOULD You Film 4K Video or is 1080 Enough?"]);
    const sleep = await rowOf("Why we sleep: a long conversation");
    expect(sleep.textContent).toMatch(/\d\.\d GB · .+ · 8 clips/);
  });

  it("frees up one video, keeping it listed, and says how much came back", async () => {
    const user = userEvent.setup();
    const { bridge } = open();
    const free = vi.spyOn(bridge, "freeUpVideo");
    const row = await rowOf("IShowSpeed plays GTA 6");
    await user.click(within(row).getByRole("button", { name: "Free up space" }));
    await waitFor(() => expect(free).toHaveBeenCalledExactlyOnceWith("youtube-speed"));
    expect(await within(await card()).findByText(/IShowSpeed plays GTA 6: Freed \d+ MB\./)).toBeTruthy();
    // It is still there, and has nothing big left to free.
    const after = await rowOf("IShowSpeed plays GTA 6");
    expect(within(after).queryByRole("button", { name: "Free up space" })).toBeNull();
    expect(within(after).getByRole("button", { name: /^Delete / })).toBeTruthy();
  });

  it("deletes one video only after the confirm box, and takes it off the list", async () => {
    const user = userEvent.setup();
    const { bridge } = open();
    const remove = vi.spyOn(bridge, "deleteVideo");
    const row = await rowOf("SHOULD You Film 4K Video or is 1080 Enough?");
    await user.click(within(row).getByRole("button", { name: /^Delete / }));
    const dialog = await screen.findByRole("dialog", { name: "Delete this video?" });
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(remove).not.toHaveBeenCalled();
    await user.click(within(row).getByRole("button", { name: /^Delete / }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete video" }));
    await waitFor(() => expect(remove).toHaveBeenCalledExactlyOnceWith("youtube-4k-tips"));
    await waitFor(() => expect(within(screen.getByRole("heading", { name: "Storage" }).closest("section")!).queryByText("SHOULD You Film 4K Video or is 1080 Enough?")).toBeNull());
    expect(await within(await card()).findByText(/1 video deleted, .+ freed\./)).toBeTruthy();
  });

  it("deletes every video older than 30 days after a confirm box that says how many and what stays", async () => {
    const user = userEvent.setup();
    const { bridge } = open();
    const prune = vi.spyOn(bridge, "deleteOldVideos");
    const storage = await card();
    expect(await within(storage).findByText(/1 video not worked on for 30 days/)).toBeTruthy();
    await user.click(within(storage).getByRole("button", { name: /Delete all videos older than 30 days/ }));
    const dialog = await screen.findByRole("dialog", { name: "Delete videos older than 30 days?" });
    expect(dialog.textContent).toContain("1 video that has not been worked on for more than 30 days");
    expect(dialog.textContent).toContain("A talk from last quarter");
    expect(dialog.textContent).toContain("Clips you already exported are not touched");
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(prune).not.toHaveBeenCalled();
    await user.click(within(storage).getByRole("button", { name: /Delete all videos older than 30 days/ }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Delete 1 video" }));
    await waitFor(() => expect(prune).toHaveBeenCalledExactlyOnceWith(30));
    await waitFor(() => expect(within(storage).queryByText("A talk from last quarter")).toBeNull());
    expect(within(storage).getByText("IShowSpeed plays GTA 6")).toBeTruthy();
    expect(within(storage).getByText(/No video is older than 30 days/)).toBeTruthy();
    expect(within(storage).getByRole("button", { name: /Delete all videos older than 30 days/ }).hasAttribute("disabled")).toBe(true);
  });

  it("says when a video is being worked on and could not be freed or deleted", async () => {
    const user = userEvent.setup();
    const { bridge } = open();
    vi.spyOn(bridge, "freeUpVideo").mockRejectedValue({ code: "busy", message: "This video is being worked on right now.", fix: "Stop it first (Cancel), then delete it.", subject: null, detail: null });
    const row = await rowOf("IShowSpeed plays GTA 6");
    await user.click(within(row).getByRole("button", { name: "Free up space" }));
    expect(await within(await card()).findByText("This video is being worked on right now.")).toBeTruthy();
  });
});
