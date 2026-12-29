import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { Card } from "../../bridge/types";
import { RestyleBar } from "./RestyleBar";

const range = { start: 10, end: 12, kind: "nudity", reason: "A character is shown unclothed." };
const card = (extra: Partial<Card> = {}): Card => ({ id: "a", title: "A", sounds_on: false, music_on: false, hook_on: true, swears: "show", ...extra }) as unknown as Card;

function show(cards: Card[], onApply = vi.fn()) {
  render(<RestyleBar cards={cards} choices={null} gaming hasMusicFolder onChooseMusicFolder={() => {}} onApply={onApply} />);
  return onApply;
}

describe("the Blur 18+ parts switch of the restyle bar", () => {
  it("is not there when no clip of the video has an 18+ part, or when the clips were made before they were recorded", () => {
    show([card(), card({ mature: [], blur_mature: false })]);
    expect(screen.queryByRole("switch", { name: "Blur 18+ parts" })).toBeNull();
    expect(screen.getByRole("switch", { name: "Hook at the start" })).toBeTruthy();
  });

  it("is there when some clip has one, on when any clip with 18+ parts blurs them, and sends the change alone", async () => {
    const user = userEvent.setup();
    const onApply = show([card(), card({ mature: [range], blur_mature: true })]);
    const blur = screen.getByRole("switch", { name: "Blur 18+ parts" });
    expect(blur.getAttribute("aria-checked")).toBe("true");
    await user.click(blur);
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    expect(onApply).toHaveBeenCalledWith({ blur_mature: false });
  });

  it("reads off when the clips that have 18+ parts do not blur them, and turning it on sends that alone", async () => {
    const user = userEvent.setup();
    const onApply = show([card({ mature: [range], blur_mature: false })]);
    const blur = screen.getByRole("switch", { name: "Blur 18+ parts" });
    expect(blur.getAttribute("aria-checked")).toBe("false");
    await user.click(blur);
    await user.click(screen.getByRole("button", { name: "Apply to all clips" }));
    expect(onApply).toHaveBeenCalledWith({ blur_mature: true });
  });
});
