import { act, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { studioCatalog } from "../../bridge/mockStudio";
import { mockStudioLook } from "../../bridge/mockStudioLook";
import { defaultChoice, previewClip, type Opening } from "../../lib/studio";
import { StudioPreview, type PreviewHandle } from "./Preview";
import { createRef } from "react";

// What the player does with the video it plays, with the video element faked: it is told where it is and what it is asked to go to, and nothing is drawn.
// The hook is for gaming videos, so the lead is tried on a gaming list.
const catalog = { ...studioCatalog(), kind: "gaming" as const };
const look = { ...mockStudioLook("clip-1", "Why tiny changes transform how you speak"), picture: { file: "/v.mp4", source_start: 0, playable: true } };
const choice = defaultChoice(catalog);

let now = 0;
let seen = 0;
let waiting: FrameRequestCallback[] = [];

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  // The video element: a time that is set and read, and always ready.
  Object.defineProperty(HTMLMediaElement.prototype, "currentTime", { configurable: true, get: () => seen, set: (value: number) => void (seen = value) });
  Object.defineProperty(HTMLMediaElement.prototype, "readyState", { configurable: true, get: () => 4 });
  vi.spyOn(HTMLMediaElement.prototype, "play").mockResolvedValue();
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => {});
  // The window's animation frames are taken one at a time by the test.
  waiting = [];
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => waiting.push(callback));
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.spyOn(performance, "now").mockImplementation(() => now);
  seen = 0;
});

afterEach(() => vi.unstubAllGlobals());

/** The video puts up a frame (the window then draws), and the window's next animation frame comes. */
const frame = () => {
  const element = document.querySelector("video");
  if (element) fireEvent.seeked(element);
  act(() => void waiting.splice(0).forEach((callback) => callback(now)));
};

function open(best_first: boolean) {
  const { clip } = previewClip(look, catalog, { ...choice, bestFirst: best_first ? "on" : "off" }, {} as Record<string, Opening>);
  const handle = createRef<PreviewHandle>();
  const shown = render(<StudioPreview ref={handle} look={look} clip={clip} videoUrl="/v.mp4" frameHeight={1920} behind={null} />);
  frame();
  return { handle, shown };
}

describe("the preview's player", () => {
  it("plays the best moment first from the video, and then the clip from its own first frame", () => {
    open(true);
    // The moment is seconds 20 to 26 of the video; the clip begins at 10.
    expect(seen).toBe(20);
    seen = 21;
    frame();
    expect(seen).toBe(21);
    // The moment's end is the join: a plain cut to the clip's beginning.
    seen = 26.01;
    frame();
    expect(seen).toBe(10);
    // From there the clip plays as it always did.
    seen = 12;
    frame();
    expect(seen).toBe(12);
  });

  it("puts a time under the lead's length inside the best moment and a later one inside the clip, counted from the lead's end", () => {
    const { handle } = open(true);
    act(() => handle.current!.playFrom(1));
    expect(seen).toBe(21);
    act(() => handle.current!.playFrom(6 + 3));
    expect(seen).toBe(13);
    // Back to the start is the best moment again.
    act(() => handle.current!.playFrom(0));
    expect(seen).toBe(20);
  });

  it("plays a clip from its beginning when it does not open with its best moment", () => {
    const { handle } = open(false);
    expect(seen).toBe(10);
    act(() => handle.current!.playFrom(3));
    expect(seen).toBe(13);
  });
});
