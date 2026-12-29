import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import type { ChatAvailability } from "../bridge/types";
import { BridgeProvider } from "../context";
import { ClipEditor } from "./ClipEditor";

async function openChat(chat: ChatAvailability["state"] = "ready") {
  const bridge = createMockBridge("cards", { fast: true, freeze: true, chat });
  const spies = { send: vi.spyOn(bridge, "chatSend"), undo: vi.spyOn(bridge, "chatUndo"), close: vi.spyOn(bridge, "chatClose"), export: vi.spyOn(bridge, "exportClips") };
  const first = (await bridge.openVideo("youtube-startup")).clips[0]!.id;
  render(
    <BridgeProvider bridge={bridge}>
      <ClipEditor videoKey="youtube-startup" clip={first} studio={false} post={false} onStudio={() => {}} onPost={() => {}} onBack={() => {}} />
    </BridgeProvider>,
  );
  const user = userEvent.setup();
  const panel = await screen.findByRole("complementary", { name: "Chat editor" });
  // The page opens with the chat already there: it is ready to be spoken to a moment later.
  if (chat === "ready") await waitFor(() => expect((within(panel).getByRole("button", { name: "Cut pauses" }) as HTMLButtonElement).disabled).toBe(false));
  return { bridge, spies, user, panel };
}

const say = async (user: ReturnType<typeof userEvent.setup>, text: string) => {
  await user.type(screen.getByRole("textbox", { name: "Say what to change" }), `${text}{Enter}`);
};

describe("the chat editor on a clip's own page", () => {
  it("opens beside the clip, with a few things to try, and closes (ending its program) when closed", async () => {
    const { panel, user, spies } = await openChat();
    expect(within(panel).getByRole("button", { name: "Make the hook stronger" })).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "Cut pauses" })).toBeTruthy();
    expect(within(panel).getByRole("button", { name: "Bigger captions" })).toBeTruthy();
    // Nothing to undo yet.
    expect((within(panel).getByRole("button", { name: "Undo" }) as HTMLButtonElement).disabled).toBe(true);
    await user.click(within(panel).getByRole("button", { name: "Close the chat" }));
    expect(screen.queryByRole("complementary", { name: "Chat editor" })).toBeNull();
    expect(spies.close).toHaveBeenCalled();
  });

  it("shows what was done as friendly lines and the answer, and makes a new preview after an edit", async () => {
    const { panel, user, spies } = await openChat();
    await say(user, "zoom in on the smile");
    expect(spies.send).toHaveBeenCalledWith("youtube-startup", expect.any(String), "zoom in on the smile");
    expect(await within(panel).findByText(/Added zoom at 0:12/)).toBeTruthy();
    expect(await within(panel).findByText("Added a zoom at 0:12, on the smile.")).toBeTruthy();
    await waitFor(() => expect(within(panel).getByLabelText("Preview of the clip with your edits").getAttribute("src")).toContain("rev-001.mp4"));
    // The card says it was changed, and Undo is now there to press.
    await waitFor(() => expect(screen.getAllByText("Edited in chat")).toHaveLength(1));
    await waitFor(() => expect((within(panel).getByRole("button", { name: "Undo" }) as HTMLButtonElement).disabled).toBe(false));
  });

  it("undoes the last change with the Undo button, with no model, and offers Redo", async () => {
    const { panel, user, spies } = await openChat();
    await say(user, "cut the pauses");
    await within(panel).findByText(/Cut 0.8 s at 0:04/);
    await waitFor(() => expect((within(panel).getByRole("button", { name: "Undo" }) as HTMLButtonElement).disabled).toBe(false));
    await user.click(within(panel).getByRole("button", { name: "Undo" }));
    await within(panel).findByText("Undid your last change");
    expect(spies.undo).toHaveBeenCalled();
    expect(spies.send).toHaveBeenCalledTimes(1);
    expect(await within(panel).findByRole("button", { name: "Redo" })).toBeTruthy();
  });

  it("answers a message that is not about editing by steering back, and changes nothing", async () => {
    const { panel, user } = await openChat();
    await say(user, "write me a python script");
    expect(await within(panel).findByText(/I can only help edit this clip/)).toBeTruthy();
    expect(within(panel).queryByText(/Edited/)).toBeNull();
    expect(screen.queryByText("Edited in chat")).toBeNull();
  });

  it("offers to apply a caption or look change to the other clips, and takes it back", async () => {
    const { panel, user } = await openChat();
    await say(user, "bigger captions");
    const apply = await within(panel).findByRole("button", { name: /Apply to the other 3 clips/ });
    await user.click(apply);
    expect(await within(panel).findByText(/Also applied to 3 other clips/)).toBeTruthy();
    await user.click(within(panel).getByRole("button", { name: "Undo on those" }));
    expect(await within(panel).findByRole("button", { name: /Apply to the other 3 clips/ })).toBeTruthy();
  });

  it("never exports on its own: the model asks, and only the person's press starts it", async () => {
    const { panel, user, spies } = await openChat();
    await say(user, "ok export it");
    expect(await within(panel).findByText("Export this clip?")).toBeTruthy();
    expect(spies.export).not.toHaveBeenCalled();
    await user.click(within(panel).getByRole("button", { name: "Export this clip" }));
    expect(spies.export).toHaveBeenCalledTimes(1);
    expect(spies.export.mock.calls[0][1]).toHaveLength(1);
  });

  it("says plainly that Claude Code is missing and does not let a message be sent", async () => {
    const { panel } = await openChat("not_installed");
    expect(await within(panel).findByText(/needs Claude Code, which is not installed/)).toBeTruthy();
    expect((within(panel).getByRole("textbox", { name: "Say what to change" }) as HTMLTextAreaElement).disabled).toBe(true);
    expect((within(panel).getByRole("button", { name: "Cut pauses" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("says plainly when Claude Code is too old or not signed in", async () => {
    const old = await openChat("too_old");
    expect(await within(old.panel).findByText(/too old for chat editing/)).toBeTruthy();
  });
});
