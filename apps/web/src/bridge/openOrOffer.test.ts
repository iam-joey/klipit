import { afterEach, describe, expect, it, vi } from "vitest";
import { openOrOffer } from "./http";

describe("openOrOffer", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    document.body.innerHTML = "";
  });

  it("opens the link in a new tab when the browser allows it", () => {
    const open = vi.spyOn(window, "open").mockReturnValue({} as Window);
    openOrOffer("https://www.facebook.com/dialog/oauth");
    expect(open).toHaveBeenCalledWith("https://www.facebook.com/dialog/oauth", "_blank", "noopener,noreferrer");
    expect(document.getElementById("clipkit-open-link")).toBeNull();
  });

  it("offers a link to click when the pop-up is blocked, and only one at a time", () => {
    vi.spyOn(window, "open").mockReturnValue(null);
    openOrOffer("https://www.facebook.com/a");
    openOrOffer("https://www.facebook.com/b");
    const boxes = document.querySelectorAll("#clipkit-open-link");
    expect(boxes).toHaveLength(1);
    expect(boxes[0].querySelector("a")?.getAttribute("href")).toBe("https://www.facebook.com/b");
  });
});
