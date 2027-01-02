import { describe, expect, it } from "vitest";
import catalogFile from "../../../../crates/engine/src/studio/catalog.json";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import settings from "../../../../crates/engine/src/export/settings.json";
import { studioCatalog } from "../bridge/mockStudio";
import { mockStudioLook } from "../bridge/mockStudioLook";
import { defaultChoice, previewClip, type Opening, type PreviewClip } from "./studio";
import guard from "./studioGuard.json";
import { BLUR_LAYOUT, blurFills, blurSource, cardShows, cutMoveAt, cutMoveOf, cutTimes, fadeOutAt, fadeUp, slideArea, framePlan, LOOKS, lookFilterOf, lookOf, motionAt, partLookFilters, motionTransform, moves, openingBoxes, openingShare, punchAt, STILL, vignetteOf, zoomAt, zoomed } from "./studioFrame";

const catalog = studioCatalog();
const openings = openingsFile as Record<string, Opening>;
const look = mockStudioLook("c", "Title");
const clipFor = (patch: Parameters<typeof defaultChoice>[0] extends never ? never : Record<string, string>): PreviewClip => previewClip(look, catalog, { ...defaultChoice(catalog), ...patch } as never, openings).clip;

describe("where the picture goes on the frame", () => {
  it("draws the pieces of a gaming frame from the engine's data: the game, and the camera as a round window with a ring that a zoom grows toward", () => {
    const base = clipFor({});
    const clip = {
      ...base,
      parts: [{ ...base.parts[0]!, layout: "game_with_window", crop: { game: { x: 480, y: 0, width: 844, height: 1080 }, window: { x: 100, y: 480, width: 270, height: 270 } } }],
      layout_settings: { game_with_window: { placement: { game: { x: 0, y: 330, width: 1080, height: 1380 }, window: { x: 24, y: 1346, width: 340, height: 340 } }, corners: { window: 170 }, rings: { window: 8 } } },
    } as unknown as PreviewClip;
    const plan = framePlan(clip, 12);
    expect(plan.pieces.map((piece) => [piece.key, piece.radius, piece.ring])).toEqual([["game", 0, 0], ["window", 170, 8]]);
    expect(plan.focus).toEqual({ x: 24 + 170, y: 1346 + 170 });
    // The camera above the game is the face the zoom grows toward on the other frames.
    const above = { ...clip, parts: [{ ...clip.parts[0]!, layout: "facecam_above_gameplay", crop: { face: { x: 0, y: 470, width: 390, height: 220 }, game: { x: 390, y: 0, width: 1216, height: 1080 } } }], layout_settings: { facecam_above_gameplay: { placement: { face: { x: 0, y: 0, width: 1080, height: 710 }, game: { x: 0, y: 710, width: 1080, height: 1000 } } } } } as unknown as PreviewClip;
    expect(framePlan(above, 12).focus).toEqual({ x: 540, y: 355 });
    // The game is drawn first whatever the pieces are called: a camera in the corner named "face" (an older gaming clip's frame) lies over it, not under.
    const inset = { ...clip, parts: [{ ...clip.parts[0]!, layout: "game_with_inset", crop: { face: { x: 0, y: 470, width: 390, height: 220 }, game: { x: 480, y: 0, width: 844, height: 1080 } } }], layout_settings: { game_with_inset: { placement: { face: { x: 24, y: 1420, width: 420, height: 236 }, game: { x: 0, y: 330, width: 1080, height: 1380 } } } } } as unknown as PreviewClip;
    expect(framePlan(inset, 12).pieces.map((piece) => piece.key)).toEqual(["game", "face"]);
  });

  it("puts the whole picture in the band the planner placed for the centred frame", () => {
    const plan = framePlan(clipFor({}), 12);
    expect(plan.pieces).toEqual([{ key: "picture", from: { x: 0, y: 0, width: 1920, height: 1080 }, to: { x: 0, y: 576, width: 1080, height: 608 }, radius: 0, ring: 0 }]);
    expect(plan.blurredTo).toBeNull();
  });

  it("blurs a copy of the video over the whole frame behind the picture when the choice says a blurred background, whatever the frame", () => {
    // The whole shot, a window, full screen and the square size: the blur reaches the bottom of the frame, with no black under the picture.
    expect(framePlan(clipFor({ bg: "blur" }), 12).blurredTo).toBe(1920);
    expect(framePlan(clipFor({ bg: "blur", frame: "square" }), 12).blurredTo).toBe(1920);
    expect(framePlan(clipFor({ bg: "blur", frame: "solo" }), 12).blurredTo).toBe(1920);
    expect(framePlan(clipFor({ bg: "blur", size: "1:1" }), 12).blurredTo).toBe(1080);
    expect(blurFills(clipFor({ bg: "blur" }))).toBe(true);
    // Black, or a colour of the person's own: no blurred copy.
    expect(framePlan(clipFor({ frame: "square" }), 12).blurredTo).toBeNull();
    expect(framePlan(clipFor({ bg: "color", bgColour: "#1f3a5f" }), 12).blurredTo).toBeNull();
  });

  it("keeps the black under the picture for a clip on the engine's own blurred layout that no style framed, as the export does", () => {
    const base = clipFor({});
    const part = { ...base.parts[0]!, layout: BLUR_LAYOUT };
    const own = { ...base, recipe: { name: "podcast_punch" }, parts: [part], layout_settings: { [BLUR_LAYOUT]: base.layout_settings.band_on_black } } as unknown as PreviewClip;
    expect(blurFills(own)).toBe(false);
    expect(framePlan(own, 12).blurredTo).toBe(576 + 608);
  });

  it("fills the whole frame with the blur behind a gaming clip on the blurred layout, as the export does", () => {
    const base = clipFor({});
    const part = { ...base.parts[0]!, layout: BLUR_LAYOUT };
    const gaming = { ...base, recipe: { name: "gaming_nocam" }, parts: [part], layout_settings: { [BLUR_LAYOUT]: base.layout_settings.band_on_black } } as unknown as PreviewClip;
    expect(blurFills(gaming)).toBe(true);
    expect(framePlan(gaming, 12).blurredTo).toBe(1920);
  });

  it("follows the part of the clip that holds, and zooms in on the face after a jump cut", () => {
    const clip = clipFor({ frame: "solo" });
    expect(framePlan(clip, 12).pieces[0]!.from).toEqual({ x: 669, y: 0, width: 800, height: 1080 });
    expect(framePlan(clip, 21).pieces[0]!.from.x).not.toBe(400);
    expect(framePlan(clip, 21).pieces[0]!.from.width).toBeCloseTo(800 / 1.12);
    expect(zoomAt(clip.zooms, 19)).toBe(1);
    expect(zoomAt(clip.zooms, 21)).toBe(1.12);
    expect(framePlan(clip, 21).focus).not.toBeNull();
  });

  it("zooms a crop with the face keeping its place and the crop inside the video", () => {
    const crop = { x: 100, y: 0, width: 800, height: 1080 };
    const closer = zoomed(crop, { x: 400, y: 200, width: 200, height: 300 }, 2, { width: 1920, height: 1080 });
    expect(closer.width).toBe(400);
    expect(closer.height).toBe(540);
    expect(closer.x).toBeGreaterThanOrEqual(0);
    expect(closer.y + closer.height).toBeLessThanOrEqual(1080);
    expect(zoomed({ x: 1100, y: 0, width: 800, height: 1080 }, { x: 1850, y: 200, width: 50, height: 50 }, 2, { width: 1920, height: 1080 }).x + 400).toBeLessThanOrEqual(1920);
    // A head near the top keeps its top: the face is 30 from it, and nothing of what the crop showed over it is lost.
    expect(zoomed({ x: 0, y: 0, width: 800, height: 1080 }, { x: 300, y: 30, width: 200, height: 300 }, 1.5, { width: 1920, height: 1080 }).y).toBe(0);
  });

  it("makes the blurred copy from the middle of the picture, small", () => {
    const blurred = blurSource({ width: 1920, height: 1080 });
    expect(blurred.crop).toEqual({ x: 657, y: 0, width: 606, height: 1080 });
    expect(blurred.smallWidth).toBeLessThan(200);
  });
});

describe("how the opening reveals the picture", () => {
  const novxy = openings.novxy!;
  const area = { x: 0, y: 576, width: 1080, height: 608 };

  it("is black in the lead, a thin band, then the whole height", () => {
    expect(openingShare(novxy, 0)).toEqual({ height: 0, width: 0 });
    expect(openingShare(novxy, 0.034).height).toBeCloseTo(0.033, 2);
    expect(openingShare(novxy, 0.033 + novxy.seconds / 2).height).toBeCloseTo(0.5165, 2);
    expect(openingShare(novxy, 5).height).toBe(1);
  });

  it("covers the whole frame above and below the band (the export slides whole black frames off it), and nothing once it is open", () => {
    const boxes = openingBoxes(novxy, area, 0.5);
    expect(boxes).toHaveLength(2);
    expect(boxes[0]).toMatchObject({ x: 0, y: 0, width: 1080 });
    expect(boxes[0]!.height + boxes[1]!.height + 608 * openingShare(novxy, 0.5).height).toBeCloseTo(1920);
    expect(openingBoxes(novxy, area, 0.5, 1350)[1]!.y + openingBoxes(novxy, area, 0.5, 1350)[1]!.height).toBe(1350);
    expect(openingBoxes(novxy, area, 3)).toEqual([]);
  });

  it("has four boxes for a band narrower than the picture, and none for the other openings", () => {
    expect(openingBoxes(openings.glazemind!, area, 0.5)).toHaveLength(4);
    expect(openingBoxes(openings.fade_up!, area, 0.1)).toEqual([]);
  });

  it("fades up from black over its seconds", () => {
    expect(fadeUp(openings.fade_up, 0)).toBe(0);
    expect(fadeUp(openings.fade_up, 0.4)).toBeCloseTo(0.5);
    expect(fadeUp(openings.fade_up, 2)).toBe(1);
    expect(fadeUp(undefined, 0)).toBe(1);
    expect(fadeUp(novxy, 0)).toBe(1);
  });
});

describe("what the effects do", () => {
  const clip = { ...look.clip, effects: [{ kind: "flash", start: 10, end: 10.3, strength: 0.5 }, { kind: "zoom", start: 12, end: 13, strength: 1 }, { kind: "shake", start: 14, end: 14.4, strength: 1 }, { kind: "look", start: 10, end: 30, params: { name: "warm" } }] } as unknown as PreviewClip;

  it("is still where nothing is on", () => {
    expect(moves(motionAt(clip, 11, null))).toBe(false);
    expect(motionAt(clip, 11, null).flash).toBe(0);
  });

  it("pulls toward white at the start of a flash and dies away", () => {
    expect(motionAt(clip, 10, null).flash).toBeCloseTo(0.97 > 0.95 ? 0.95 : 0.97);
    expect(motionAt(clip, 10.2, null).flash).toBeLessThan(motionAt(clip, 10.05, null).flash);
  });

  it("grows the picture about the face in a zoom and shakes it in a shake", () => {
    const zoom = motionAt(clip, 12.3, { x: 500, y: 600 });
    expect(zoom.scale).toBeGreaterThan(1.2);
    expect(zoom.about).toEqual({ x: 500, y: 600 });
    expect(motionTransform(zoom)).toContain("scale(");
    expect(moves(motionAt(clip, 14.05, null))).toBe(true);
    expect(moves(STILL)).toBe(false);
  });

  it("says which colour look is on", () => {
    expect(lookOf(clip)).toBe("warm");
    expect(lookOf({ ...clip, effects: [] } as PreviewClip)).toBeNull();
  });
});

/** Every colour look the catalog can put on a clip (`"look": "warm"` in a mapping), without the "natural" one, which puts none. A title's `look` is the title's own, not a colour. */
function catalogLooks(node: unknown, found = new Set<string>()): Set<string> {
  if (Array.isArray(node)) node.forEach((one) => catalogLooks(one, found));
  else if (node && typeof node === "object") {
    for (const [key, value] of Object.entries(node)) {
      if (key === "look" && typeof value === "string" && value !== "natural") found.add(value);
      else if (key !== "title") catalogLooks(value, found);
    }
  }
  return found;
}

describe("the colour looks of the preview", () => {
  it("has one for every look the export makes and every look the catalog offers", () => {
    const exported = Object.keys(settings.effects.looks);
    const offered = [...catalogLooks(catalogFile)];
    expect(offered.length).toBeGreaterThan(0);
    for (const name of [...exported, ...offered]) expect(LOOKS[name], `no entry for the look "${name}" in LOOKS (lib/studioFrame.ts)`).toBeDefined();
  });

  it("keeps Teal and orange as the export has it: the colour balance, the colour and the contrast", () => {
    const chain = settings.effects.looks.teal;
    expect(chain).toContain("colorbalance=rs=-0.14:bs=0.14:rm=-0.04:bm=0.04:rh=0.16:gh=0.03:bh=-0.14");
    expect(chain).toContain("eq=saturation=1.18:contrast=1.05");
    const teal = LOOKS.teal!;
    expect([teal.saturate, teal.contrast]).toEqual([1.18, 1.05]);
    const [red, green, blue] = teal.balance!;
    // Shadows go blue and the highlights orange, with nothing done to the middle grey of green.
    expect([red![0]! < 0, blue![0]! > 0, red![32]! > 0, blue![32]! < 0]).toEqual([true, true, true, true]);
    expect(green![0]).toBeCloseTo(0);
    expect(red![0]).toBeCloseTo(-0.14 * 0.7);
    expect(red![32]).toBeCloseTo(0.16 * 0.7);
  });

  it("darkens the corners of the film look as the export's vignette does, and no other look", () => {
    // The angle is the export's own, read from its settings, so that changing it there fails here until the preview's look says the same.
    const angle = Number(/vignette=angle=([0-9.]+)/.exec(settings.effects.looks.film)?.[1]);
    expect(angle).toBeGreaterThan(0);
    expect(LOOKS.film!.vignette).toBe(angle);
    for (const [name, chain] of Object.entries(settings.effects.looks)) expect(chain.includes("vignette"), name).toBe(LOOKS[name]!.vignette !== undefined);
    // Clear in the middle, and at the corner what the fourth power of the cosine leaves out (about 28 in a hundred at 0.4).
    const css = vignetteOf(angle);
    expect(css).toMatch(/^radial-gradient\(circle at 50% 50%, rgba\(0,0,0,0\.0000\) 0\.0%/);
    expect(css).toContain(`rgba(0,0,0,${(1 - Math.cos(angle) ** 4).toFixed(4)}) 100.0%`);
    expect(1 - Math.cos(angle) ** 4).toBeGreaterThan(0);
  });

  it("names a look on a clip only when the table has it", () => {
    const clip = (name: string) => ({ ...look.clip, effects: [{ kind: "look", start: 0, end: 5, params: { name } }] }) as unknown as PreviewClip;
    expect(lookOf(clip("teal"))).toBe("teal");
    expect(lookOf(clip("sepia"))).toBeNull();
  });
});

describe("the moves at a cut and the cards the picture fades into", () => {
  const parts = (list: [number, string, number][]) => list.map(([start, layout, x]) => ({ start, layout, crop: { picture: { x, y: 0, width: 600, height: 1080 } } }));

  it("finds the cuts where the engine finds them: a stretch cut out, another layout, a crop that moved far, and no zoom punch", () => {
    // What `export::cuts::frames_of` says for a few clips (written by the engine into the guard file): the window's list is within a frame of it.
    const engine = (guard as unknown as { cuts: { name: string; kept: PreviewClip["kept"]; parts: PreviewClip["parts"]; seconds: number[] }[] }).cuts;
    expect(engine.length).toBeGreaterThanOrEqual(4);
    expect(engine.some((one) => one.seconds.length >= 2)).toBe(true);
    for (const one of engine) {
      const found = cutTimes(one);
      expect(found.length, one.name).toBe(one.seconds.length);
      found.forEach((at, index) => expect(Math.abs(at - one.seconds[index]!), one.name).toBeLessThanOrEqual(1 / 25));
    }
    // A zoom toward the face at a part's start is no cut either.
    expect(cutTimes({ kept: [{ start: 0, end: 30 }], parts: parts([[0, "speaker_focus", 100], [12, "speaker_focus", 110]]) })).toEqual([]);
  });

  it("slides inside the picture's window when every part has the same one, and over the whole frame when they differ", () => {
    const window = { x: 0, y: 576, width: 1080, height: 608 };
    const settings = { band_on_black: { placement: { picture: window } }, speaker_focus: { placement: { picture: { x: 0, y: 0, width: 1080, height: 1920 } } } };
    const clip = (layouts: string[]) => ({ parts: layouts.map((layout, index) => ({ start: index * 5, layout })), layout_settings: settings });
    expect(slideArea(clip(["band_on_black", "band_on_black"]))).toEqual(window);
    expect(slideArea(clip(["band_on_black", "speaker_focus"]))).toEqual({ x: 0, y: 0, width: 1080, height: 1920 });
    expect(slideArea(clip(["band_on_black", "nowhere"]), 1350)).toEqual({ x: 0, y: 0, width: 1080, height: 1350 });
  });

  it("draws the dissolve as three blended frames, the slide as two moving ones that slow, and the dip as one black frame, as the export does", () => {
    const at = (kind: Parameters<typeof cutMoveAt>[0], frame: number) => cutMoveAt(kind, [8], 8 + frame / 30);
    expect([0, 1, 2].map((frame) => at("dissolve", frame)?.old)).toEqual([0.75, 0.5, 0.25]);
    expect(at("dissolve", 3)).toBeNull();
    expect(at("dissolve", -1)).toBeNull();
    // `cuts::slide_left`: (1 - (frame + 1) / 3) cubed.
    expect(at("slide", 0)?.left).toBeCloseTo(0.2963, 4);
    expect(at("slide", 1)?.left).toBeCloseTo(0.037, 4);
    expect(at("slide", 2)).toBeNull();
    expect([at("dip", 0)?.black, at("dip", 1)]).toEqual([true, null]);
    // At 25 frames a second the dissolve is two blended frames, and at 60 the dip is two black ones: whole frames of the video, as the export draws them.
    expect([0, 1, 2].map((frame) => cutMoveAt("dissolve", [8], 8 + frame / 25, 25)?.old)).toEqual([1 - 1 / 3, 1 - 2 / 3, undefined]);
    expect([0, 1, 2].map((frame) => cutMoveAt("dip", [8], 8 + frame / 60, 60)?.black)).toEqual([true, true, undefined]);
    // The second cut is drawn too, and a moment between two cuts is not.
    expect(cutMoveAt("dissolve", [8, 12], 12.03)?.cut).toBe(12);
    expect(cutMoveAt("dissolve", [8, 12], 10)).toBeNull();
  });

  it("names the move of a style only when it is one drawn on the picture", () => {
    const clip = (cuts?: string) => ({ ...look.clip, recipe: { name: "studio", cuts } }) as unknown as PreviewClip;
    expect([cutMoveOf(clip("dissolve")), cutMoveOf(clip("slide")), cutMoveOf(clip("dip")), cutMoveOf(clip("leak")), cutMoveOf(clip())]).toEqual(["dissolve", "slide", "dip", null, null]);
  });

  it("fades the picture to black before a card that says so, and lets the handle breathe in and out", () => {
    const clip = (fade_out?: number) => ({ ...look.clip, recipe: { name: "studio", ending: { fade_out } } }) as unknown as PreviewClip;
    expect([fadeOutAt(clip(0.2), 9.7, 10), fadeOutAt(clip(0.2), 9.9, 10), fadeOutAt(clip(0.2), 10, 10)].map((value) => Math.round(value * 100) / 100)).toEqual([0, 0.5, 1]);
    expect(fadeOutAt(clip(), 10, 10)).toBe(0);
    // The glow card: 0.47 s in, 0.5 s out, gone on the last frame of 2.55 s.
    const glow = { fade_in: 0.47, fade_out: 0.5 };
    expect(cardShows(glow, 0.235, 2.55)).toBeCloseTo(0.5, 2);
    expect(cardShows(glow, 1.2, 2.55)).toBe(1);
    expect(cardShows(glow, 2.55 - 1 / 30 - 0.25, 2.55)).toBeCloseTo(0.5, 2);
    expect(cardShows(glow, 2.55 - 1 / 30, 2.55)).toBe(0);
    // The handle card stays to the end.
    expect(cardShows({ fade_in: 0.333 }, 1.84, 1.85)).toBe(1);
  });
});

describe("a lookup table look in the preview", () => {
  const clip = (strength?: number) => ({ effects: [{ kind: "look", start: 0, end: 1, strength, params: { name: "cinema" } }] }) as unknown as PreviewClip;

  it("is drawn at its strength, and an older look as it is", () => {
    expect(lookFilterOf(clip())).toEqual({ id: "cinema" });
    const part = lookFilterOf(clip(0.5))!;
    expect(part.id).toBe("cinema-50");
    expect(part.table!.balance![0][20]).toBeCloseTo(LOOKS.cinema!.balance![0][20]! / 2);
    expect(part.table!.saturate).toBeCloseTo(1 + (LOOKS.cinema!.saturate - 1) / 2);
    expect(lookFilterOf({ effects: [{ kind: "look", start: 0, end: 1, strength: 0.5, params: { name: "warm" } }] } as unknown as PreviewClip)).toEqual({ id: "warm" });
  });
});

describe("a look on a stretch of the clip", () => {
  const clip = { effects: [{ kind: "look", start: 2, end: 5, strength: 1, params: { name: "mono" } }, { kind: "look", start: 8, end: 10, strength: 0.4, params: { name: "cinema" } }] } as unknown as PreviewClip;

  it("is on the picture only where it is, each with its own strength", () => {
    expect([0, 3, 6, 9, 11].map((source) => lookOf(clip, source))).toEqual([null, "mono", null, "cinema", null]);
    expect(lookFilterOf(clip, 9)!.id).toBe("cinema-40");
    expect(partLookFilters(clip).map(([id]) => id)).toEqual(["cinema-40"]);
  });
});

describe("a punch-in of the clean look", () => {
  const clip = { kept: [{ start: 0, end: 10 }, { start: 12, end: 20 }], zooms: [{ at: 4, zoom: 1.12 }, { at: 12, zoom: 1 }], recipe: { name: "edit" }, motion_style: { look: "clean" } } as unknown as Parameters<typeof punchAt>[0];

  it("eases in inside a part, is held, and lets go at once on a cut", () => {
    expect(punchAt(clip, 4)).toBe(1);
    expect(punchAt(clip, 4.135)).toBeCloseTo(1.06);
    expect(punchAt(clip, 4.5)).toBe(1.12);
    expect(punchAt(clip, 12)).toBe(1);
    expect(punchAt({ ...clip, motion_style: undefined } as typeof clip, 4)).toBe(1.12);
  });
});
