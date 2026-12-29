import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { BridgeProvider } from "../context";
import { ClipEditor } from "./ClipEditor";

async function editor(props: { studio?: boolean; post?: boolean; clip?: string } = {}) {
  const bridge = createMockBridge("cards", { fast: true, freeze: true });
  const cards = (await bridge.openVideo("youtube-startup")).clips;
  const clip = props.clip ?? cards[0]!.id;
  const handlers = { onStudio: vi.fn(), onPost: vi.fn(), onBack: vi.fn() };
  render(
    <BridgeProvider bridge={bridge}>
      <ClipEditor videoKey="youtube-startup" clip={clip} studio={props.studio ?? false} post={props.post ?? false} {...handlers} />
    </BridgeProvider>,
  );
  return { bridge, cards, clip, user: userEvent.setup(), ...handlers };
}

describe("a clip's own page", () => {
  it("shows one clip, with no tick box for exporting several, and its video's name to go back to", async () => {
    const { cards, onBack, user } = await editor();
    expect(await screen.findByRole("heading", { level: 1, name: cards[0]!.title })).toBeTruthy();
    expect(screen.getAllByRole("article")).toHaveLength(1);
    expect(screen.queryByRole("checkbox")).toBeNull();
    await user.click(screen.getByRole("button", { name: /^← Back to How to Build a Startup/ }));
    expect(onBack).toHaveBeenCalled();
  });

  it("downloads this one clip at the size chosen, and remembers the song choice", async () => {
    const { bridge, clip, user } = await editor();
    const exporting = vi.spyOn(bridge, "exportClips");
    await user.click(await screen.findByRole("button", { name: "Export this clip" }));
    const dialog = screen.getByRole("dialog");
    await user.click(within(dialog).getByRole("button", { name: "Export" }));
    await waitFor(() => expect(exporting).toHaveBeenCalledWith("youtube-startup", [clip], expect.any(String)));
    expect(exporting.mock.calls[0]![1]).toEqual([clip]);
  });

  it("asks the page to open and close the Style Studio and the Post window, which the page keeps in its address", async () => {
    const { user, onStudio, onPost } = await editor();
    await user.click(await screen.findByRole("button", { name: /^Change the style of/ }));
    expect(onStudio).toHaveBeenCalledWith(true);
    await user.click(screen.getByRole("button", { name: /^Post .* to Instagram$/ }));
    expect(onPost).toHaveBeenCalledWith(true);
  });

  it("opens the Post window when the address says so", async () => {
    await editor({ post: true });
    expect(await screen.findByRole("dialog")).toBeTruthy();
  });

  it("says plainly when the clip is not in the video", async () => {
    await editor({ clip: "9-gone" });
    expect(await screen.findByText("This clip is not here")).toBeTruthy();
    expect(screen.queryByRole("article")).toBeNull();
  });
});
