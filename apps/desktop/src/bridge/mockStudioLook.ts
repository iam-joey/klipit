// A clip as the mock engine hands it to the Style Studio screen: invented words and an invented picture (none, so the preview draws its own
// frame), with the rectangles the real planner gave for a 16:9 podcast with one person on screen, for the full-screen frame, the whole shot and the windows.

import type { StudioLook, StudioPlan } from "./types";

const TEXT =
  "Most people think that confidence comes first. It doesn't. You record one video every single day for a month. By the end of it you are a different speaker. Just improve that one thing, and the rest follows.";

const band = { picture: { x: 0, y: 576, width: 1080, height: 608 } };
const zones = { captions: { x: 60, y: 1207, width: 960, height: 301 }, title: { x: 60, y: 332, width: 960, height: 221 } };
/** The window frames: how tall each window is here (`Framing::window` for a window as wide as the frame; the head window is narrower, and so less tall). */
const WINDOWS: Record<string, number> = { tall: 1350, square: 1080, close: 608, head: 480 };
/** The head window is kept from the sides of the frame (`Framing::inset`). */
const INSETS: Record<string, number> = { head: 114 };
/** The full-screen frame's picture fills the frame; a window is the same crop in the middle of it, the captions under it. */
const placed = (frame: string) => {
  const height = WINDOWS[frame];
  if (!height) return { placement: { picture: { x: 0, y: 0, width: 1080, height: 1920 } }, safe_zones: { captions: { x: 60, y: 1480, width: 960, height: 300 }, title: { x: 60, y: 960, width: 960, height: 221 } } };
  const y = Math.round((1920 - height) / 2);
  const inset = INSETS[frame] ?? 0;
  return { placement: { picture: { x: inset, y, width: 1080 - 2 * inset, height } }, safe_zones: { captions: { x: 60, y: y + height + 24, width: 960, height: 300 }, title: { x: 60, y: Math.max(60, y - 244), width: 960, height: 220 } } };
};
const planOf = (frame: string): StudioPlan => {
  const layout = frame === "centered" ? "band_on_black" : "speaker_focus";
  return layout === "speaker_focus"
    ? {
        parts: [
          { start: 10, layout, crop: { picture: { x: 669, y: 0, width: 800, height: 1080 }, focus: { x: 949, y: 237, width: 241, height: 317 } } },
          { start: 20, layout, crop: { picture: { x: 400, y: 0, width: 800, height: 1080 }, focus: { x: 680, y: 260, width: 250, height: 330 } } },
        ],
        zooms: [{ at: 20, zoom: 1.12 }],
        layout_settings: { [layout]: placed(frame) },
      }
    : { parts: [{ start: 10, layout, crop: { picture: { x: 0, y: 0, width: 1920, height: 1080 } } }], zooms: [], layout_settings: { [layout]: { placement: band, safe_zones: zones } } };
};

/** `title` becomes the headline. Ready for any clip id; the words are the same. */
export function mockStudioLook(clip: string, title: string): StudioLook {
  const words = TEXT.split(" ").map((text, index) => ({ text, start: 10 + index * 0.42, end: 10 + index * 0.42 + 0.36, confidence: 0.99 }));
  const frames = ["solo", "tall", "square", "close", "head", "centered"];
  return {
    clip: {
      id: clip,
      video: { width: 1920, height: 1080 },
      kept: [{ start: 10, end: Math.max(10 + words.length * 0.42, 31) }],
      // Its best six seconds: from "you are a different speaker." (ten seconds in, so that the style can play it first; the clip is 21 seconds, as the style needs 20).
      best_moment: { start: 20, end: 26, by: "rules" },
      words,
      hook: { lines: [title], highlight: [] },
      parts: planOf("centered").parts,
      layout_settings: planOf("centered").layout_settings,
      zooms: [],
      captions: { style: "bold", keywords: ["confidence", "video", "speaker"] },
      effects: [],
      recipe: { name: "studio", captions: { anim: "onebyone", place: "below" }, title: { mode: "bar" } },
    } as StudioLook["clip"],
    picture: null,
    lead: { start: 20, end: 26 },
    no_lead: null,
    picture_missing: "This is a mock-up: there is no picture here, so the frame is drawn plain.",
    plans: { ...Object.fromEntries(frames.map((frame) => [`frame:${frame}`, planOf(frame)])), post_card: planOf("centered"), news_card: planOf("centered") },
    unplanned: {},
    // One person in every shot: the frames for two, three and four people are not for this clip.
    groups: {},
    blocked: [
      ["frame2", "two"],
      ["frame3", "three"],
      ["frame4", "four"],
    ].flatMap(([group, people]) => ["speaker", "stacked", "side", "pip", "grid", "whole"].map((option) => ({ group: group!, option, reason: `This clip has no shot with ${people} people on screen.`, fix: "" }))),
  };
}
