import { describe, expect, it } from "vitest";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import { studioCatalog } from "../bridge/mockStudio";
import { createMockBridge } from "../bridge/mock";
import { mockStudioLook } from "../bridge/mockStudioLook";
import type { StyleCatalog, StyleChoice } from "../bridge/types";
import { backgroundOf, bigMoments, choiceOfClip, choiceOfStyle, defaultChoice, frameHeightOf, inputsFor, inputsOf, isPickable, labelOf, layoutOf, mappingOf, moveStart, numbersOf, optionsFor, pickedWith, previewClip, sectionsFor, styleOfChoice, stylesOfKind, summaryOf, toClip, toSource, unavailableFor, withStarts, type Mapping, type Opening } from "./studio";

const catalog: StyleCatalog = studioCatalog();
const openings = openingsFile as Record<string, Opening>;
const look = mockStudioLook("clip-1", "Why tiny changes transform how you speak");
const choiceWith = (patch: Partial<StyleChoice>): StyleChoice => ({ ...defaultChoice(catalog), ...patch });
const group = (id: string) => catalog.sections.flatMap((s) => s.groups).find((g) => g.id === id)!;

describe("what can be picked", () => {
  it("offers only options built and for podcasts, and hides the ones for another kind of video", () => {
    const frame = group("frame");
    // Split, picture in picture and trio are for podcasts too, where two or three people are on screen together.
    for (const id of ["split", "pip", "trio"]) expect(optionsFor(frame).map((o) => o.id)).toContain(id);
    for (const option of catalog.sections.flatMap((s) => s.groups).flatMap((g) => optionsFor(g))) expect(isPickable(option)).toBe(option.status === "ready");
  });

  it("shows every section for podcasts", () => {
    expect(sectionsFor(catalog).map((s) => s.number)).toEqual(["01", "02", "03", "04", "05", "06"]);
  });

  it("starts from the list's defaults, with the music's numbers at their usual", () => {
    const start = defaultChoice(catalog);
    expect(start).toMatchObject({ frame: "centered", capLook: "bold", capPos: "below", headline: "on", opening: "vopen", handle: null, subLine: null });
    const music = catalog.sections.find((s) => s.id === "music")!;
    for (const spec of music.numbers ?? []) expect(numbersOf(music, start).find((n) => n.spec.id === spec.id)).toBeTruthy();
  });

  it("makes a ready-made style from the defaults and the style's own choices, and says which one a choice is", () => {
    const style = catalog.styles.find((s) => s.id === "dark")!;
    const choice = choiceOfStyle(catalog, style, { handle: "@me", subLine: null });
    expect(choice).toMatchObject({ frame: "solo", look: "dark", headline: "off", handle: "@me" });
    expect(styleOfChoice(catalog, choice, stylesOfKind(catalog).styles)?.id).toBe("dark");
    expect(styleOfChoice(catalog, { ...choice, look: "warm" }, stylesOfKind(catalog).styles)).toBeNull();
  });

  it("describes a choice in a line", () => {
    expect(summaryOf(catalog, defaultChoice(catalog), ["frame", "capLook"])).toBe("Centred · Bold Caps");
  });
});

describe("what a choice means", () => {
  it("takes the layout from the frame, and the blurred one when the background is blurred", () => {
    expect(layoutOf(catalog, choiceWith({}))).toBe("band_on_black");
    expect(layoutOf(catalog, choiceWith({ frame: "solo" }))).toBe("speaker_focus");
    expect(layoutOf(catalog, choiceWith({ frame: "wide" }))).toBe("full_frame_on_dark");
    expect(layoutOf(catalog, choiceWith({ frame: "wide", bg: "blur" }))).toBe("full_frame_on_blur");
  });

  it("asks for the second line only for a headline with one, and for the handle only for the handle ending", () => {
    const asked = (patch: Partial<StyleChoice>) => inputsFor(catalog, choiceWith(patch)).flatMap((entry) => entry.inputs.map((input) => input.key));
    expect(asked({})).toEqual([]);
    expect(asked({ headline: "sub" })).toEqual(["subLine"]);
    expect(asked({ ending: "handle" })).toEqual(["handle"]);
  });

  it("reads further inputs from what an option says it does: a logo, card words, background colours and picture", () => {
    const keys = (mapping: Mapping) => inputsOf(mapping, catalog.limits).map((input) => input.key);
    expect(keys({ watermark: true })).toEqual(["logo"]);
    expect(keys({ template: { kind: "post" } })).toEqual(["name", "handle"]);
    expect(keys({ template: { kind: "poll" } })).toEqual(["pollQuestion", "pollA", "pollB"]);
    expect(keys({ template: { kind: "comment" } })).toEqual(["commentText"]);
    expect(keys({ template: { kind: "news" } })).toEqual([]);
    expect(keys({ background: "colour" })).toEqual(["bgColour"]);
    expect(keys({ background: "gradient" })).toEqual(["bgFrom", "bgTo"]);
    expect(keys({ background: "image" })).toEqual(["bgImage"]);
  });

  it("gives a colour its start when it is asked for", () => {
    const wanted = withStarts({ ...catalog, sections: catalog.sections } as StyleCatalog, choiceWith({}));
    expect(wanted).toEqual(choiceWith({}));
    expect(backgroundOf(catalog, choiceWith({}))).toBeNull();
  });

  it("reads the size's ratio as the height of the frame", () => {
    expect(frameHeightOf(choiceWith({ size: "9:16" }))).toBe(1920);
    expect(frameHeightOf(choiceWith({ size: "1:1" }))).toBe(1080);
    expect(frameHeightOf(choiceWith({ size: "4:5" }))).toBe(1350);
  });
});

describe("cards and stickers", () => {
  it("take their own layout over the frame's, as the engine does, and the preview plans the clip with it", () => {
    expect(layoutOf(catalog, choiceWith({ template: "xlight" }))).toBe("post_card");
    expect(layoutOf(catalog, choiceWith({ template: "news" }))).toBe("news_card");
    expect(layoutOf(catalog, choiceWith({ template: "poll", frame: "solo" }))).toBe("speaker_focus");
    expect(layoutOf(catalog, choiceWith({ template: "none", frame: "wide" }))).toBe("full_frame_on_dark");
    const cardPlan = { parts: look.clip.parts, zooms: [], layout_settings: { post_card: { placement: { picture: { x: 98, y: 466, width: 884, height: 498 } } } } };
    const planned = { ...look, plans: { ...look.plans, post_card: cardPlan, "frame:pip": { ...cardPlan, layout_settings: {} } } } as unknown as typeof look;
    expect(previewClip(planned, catalog, choiceWith({ template: "xlight", frame: "pip" }), openings).plan).toBe(cardPlan);
  });

  it("uses the solo frame's whole-frame plan when the captions are off or over the picture, and the usual plan when they are below", () => {
    const plan = (label: string) => ({ parts: look.clip.parts, zooms: [], layout_settings: { speaker_focus: { placement: { picture: { x: 0, y: 0, width: 1080, height: label === "whole" ? 1920 : 1456 } } } } });
    const planned = { ...look, plans: { ...look.plans, speaker_focus: plan("usual") }, shaped: { "9:16|none|whole": { speaker_focus: plan("whole") } } } as unknown as typeof look;
    const height = (patch: Partial<StyleChoice>) => previewClip(planned, catalog, choiceWith({ frame: "solo", ...patch }), openings).plan?.layout_settings.speaker_focus?.placement?.picture?.height;
    expect(height({ capPos: "below" })).toBe(1456);
    expect(height({ capPos: "over" })).toBe(1920);
    expect(height({ capPos: "middle" })).toBe(1920);
    expect(height({ capPos: "below", capLook: "none" })).toBe(1920);
    // Another frame keeps its own plan whatever the captions do.
    expect(previewClip(planned, catalog, choiceWith({ frame: "centered", capPos: "over" }), openings).plan?.layout_settings.speaker_focus).toBeUndefined();
  });

  it("bring what they need of the rest of the choice, as the engine says with the list", async () => {
    const { picks } = await createMockBridge("cards", { fast: true, freeze: true }).styleCatalog();
    expect(pickedWith(picks, "template", "xdark")).toEqual({ frame: "centered", size: "9:16", capPos: "below" });
    expect(pickedWith(picks, "template", "news")).toEqual({ frame: "centered", size: "9:16", capPos: "below" });
    for (const sticker of ["tiktok", "poll", "comment"]) expect(pickedWith(picks, "template", sticker)).toEqual({ frame: "solo" });
    expect(pickedWith(picks, "template", "none")).toEqual({});
    for (const frame of ["split", "pip", "trio"]) expect(pickedWith(picks, "frame", frame)).toEqual({ capPos: "below" });
    expect(pickedWith(picks, "frame", "solo")).toEqual({});
    expect(pickedWith(picks, "size", "1:1")).toEqual({});
  });

  it("read the limits of typed words and a poll's usual words from the engine's list, not from a copy", () => {
    const limits = { ...catalog.limits, sub_line: 11, handle: 12, poll: { question: "Q?", a: "Aye", b: "Nay" } };
    const asked = (mapping: Mapping) => inputsOf(mapping, limits);
    expect(asked({ title: { mode: "sub" } })[0]?.max).toBe(11);
    expect(asked({ end_card: { seconds: 2, fade_in: 0.3 } })[0]?.max).toBe(12);
    expect(asked({ template: { kind: "poll" } }).map((input) => input.initial)).toEqual(["Q?", "Aye", "Nay"]);
    const poll = previewClip(look, { ...catalog, limits }, choiceWith({ template: "poll", frame: "solo" }), openings).clip.recipe?.template;
    expect(poll).toEqual({ kind: "poll", question: "Q?", a: "Aye", b: "Nay" });
  });
});

describe("the choice a clip has", () => {
  it("is the one recorded on the clip file when the studio styled it, whatever else the file shows", () => {
    const chosen = choiceWith({ frame: "solo", capLook: "serif", look: "warm", handle: "@me", musicVolume: -9 });
    // The file shows the usual podcast look, but it says what was chosen: nothing is guessed.
    const styled = { ...look.clip, studio_choice: chosen } as typeof look.clip;
    expect(choiceOfClip(catalog, styled, openings)).toEqual(chosen);
    // A record from before a group existed is filled in with the list's usual for it.
    const { capAnim: _left, ...older } = chosen;
    expect(choiceOfClip(catalog, { ...look.clip, studio_choice: older } as unknown as typeof look.clip, openings).capAnim).toBe(defaultChoice(catalog).capAnim);
    // A clip never styled in the studio is guessed from the file, as before.
    expect(choiceOfClip(catalog, look.clip, openings).frame).not.toBe("solo");
  });

  it("keeps the guessed music volume inside the range the list gives the volume", () => {
    const volume = catalog.sections.flatMap((s) => s.numbers ?? []).find((n) => n.id === "volume")!;
    const loud = { ...look.clip, music: { track: "t", level: volume.max + 20 } } as typeof look.clip;
    const quiet = { ...look.clip, music: { track: "t", level: volume.min - 20 } } as typeof look.clip;
    expect([choiceOfClip(catalog, loud, openings).musicVolume, choiceOfClip(catalog, quiet, openings).musicVolume]).toEqual([volume.max, volume.min]);
  });
});

describe("the clip the preview draws", () => {
  it("puts the plan of the layout, the caption style, the way words arrive and the headline on the clip", () => {
    const { clip, layout, plan } = previewClip(look, catalog, choiceWith({ frame: "solo", capLook: "serif", capAnim: "fullline", capPos: "over" }), openings);
    expect(layout).toBe("speaker_focus");
    expect(plan?.parts).toHaveLength(2);
    expect(clip.parts).toEqual(look.plans.speaker_focus!.parts);
    expect(clip.layout_settings.speaker_focus?.placement?.picture?.height).toBe(1456);
    expect(clip.captions.style).toBe("serif");
    expect(clip.recipe).toMatchObject({ name: "studio", captions: { anim: "fullline", place: "over" }, title: { mode: "bar" } });
  });

  it("writes the second line, the handle card, the opening and the colour look the way the engine does", () => {
    const { clip } = previewClip(look, catalog, choiceWith({ headline: "sub", subLine: " From the full episode ", ending: "handle", handle: "@me", look: "dark", opening: "fade" }), openings);
    expect(clip.recipe?.title).toEqual({ mode: "sub", text: "From the full episode" });
    expect(clip.recipe?.ending?.card).toMatchObject({ seconds: 1.85, text: "@me" });
    expect(clip.recipe?.opening).toEqual(openings.fade_up);
    expect(clip.effects?.find((e) => e.kind === "look")?.params).toEqual({ name: "dark" });
  });

  it("keeps a person's own effects and drops the ones the rules put there when a look is chosen", () => {
    const own = { kind: "emphasis", start: 12, end: 12.5 };
    const old = { kind: "look", start: 10, end: 20, params: { name: "warm" }, source: "auto" };
    const made = previewClip({ ...look, clip: { ...look.clip, effects: [own, old] } } as typeof look, catalog, choiceWith({ look: "bw" }), openings);
    expect(made.clip.effects?.map((e) => e.kind)).toEqual(["emphasis", "look"]);
    expect((made.clip.effects?.[1]?.params as { name: string }).name).toBe("bw");
  });

  it("puts a zoom or a shake on the clip's big moments, the follow badge and the logo on the ending, and the rise's numbers on the music", () => {
    const kept = [{ start: 10, end: 14 }, { start: 20, end: 25 }];
    const withCard = { ...look, clip: { ...look.clip, kept, scorecard: { punchlines: [{ start: 11 }, { start: 12 }, { start: 16 }, { start: 22 }, { start: 24.5 }], peak_at: 0.2 } } } as typeof look;
    // The punchline in the cut part and the ones within 3 seconds of the one before are left out; the engine does the same.
    expect(bigMoments(withCard.clip as never)).toEqual([11, 22]);
    expect(bigMoments({ kept, scorecard: { punchlines: [] , peak_at: 0.5 } })).toEqual([toSource(kept, 4.5)]);
    for (const emph of ["zoom", "shake"]) {
      const { clip } = previewClip(withCard, catalog, choiceWith({ emph }), openings);
      expect(clip.recipe?.emph).toBe(emph);
      const made = clip.effects!.filter((effect) => effect.kind === emph);
      expect(made.map((effect) => effect.start)).toEqual([11, 22]);
      expect(made.every((effect) => effect.source === "auto")).toBe(true);
      expect(made[0]!.end - made[0]!.start).toBeCloseTo(emph === "zoom" ? 1 : 0.4);
    }
    expect(previewClip(withCard, catalog, choiceWith({ emph: "none" }), openings).clip.effects?.some((effect) => effect.kind === "zoom" || effect.kind === "shake")).toBe(false);
    // Follow badge and logo: on the recipe's ending, the logo only once there is one.
    expect(previewClip(look, catalog, choiceWith({ ending: "follow" }), openings).clip.recipe?.ending).toEqual({ follow: {} });
    expect(previewClip(look, catalog, choiceWith({ ending: "logo" }), openings).clip.recipe?.ending).toBeUndefined();
    expect(previewClip(look, catalog, choiceWith({ ending: "logo", logo: " /me/logo.png " }), openings).clip.recipe?.ending).toEqual({ logo: { image: "/me/logo.png" } });
    expect(previewClip(look, catalog, choiceWith({}), openings).clip.recipe).not.toHaveProperty("emph");
    // The ending's move starts early enough to see the badge slide up.
    expect(moveStart("ending", { kept: [{ start: 0, end: 30 }], effects: [], recipe: { name: "x", ending: { follow: {} } } })).toBe(27.5);
    // A clip's bed that rises gives the choice its numbers, and tells a rise from a steady bed.
    const rising = { ...look.clip, music: { track: "t", level: -14, rise: { peak: -2, seconds: 6 } } } as typeof look.clip;
    const got = choiceOfClip(catalog, rising, openings);
    expect([got.music, got.musicVolume, got.musicPeak, got.musicRise]).toEqual(["rise", -14, -2, 6]);
    expect(choiceOfClip(catalog, { ...look.clip, music: { track: "t", level: -9 } } as typeof look.clip, openings).music).toBe("steady");
  });

  it("falls back to the clip's own layout when the list has none planned for the choice", () => {
    const bare = { ...look, plans: {} };
    const { clip, plan } = previewClip(bare, catalog, choiceWith({}), openings);
    expect(plan).toBeNull();
    expect(clip.parts).toEqual(look.clip.parts);
  });

  it("writes a card's own words, the poll's usual ones when none are typed", () => {
    const fake = structuredClone(catalog);
    fake.sections.find((s) => s.id === "templates")!.groups[0]!.options.find((o) => o.id === "poll")!.maps_to = { template: { kind: "poll", question: "", a: "", b: "" } };
    fake.sections.find((s) => s.id === "templates")!.groups[0]!.options.find((o) => o.id === "poll")!.status = "ready";
    const asked = previewClip(look, fake, choiceWith({ template: "poll", pollA: "Sure" }), openings);
    expect(asked.clip.recipe?.template).toEqual({ kind: "poll", question: "Do you agree with this?", a: "Sure", b: "No way" });
  });

  it("goes between the clip's seconds and the video's over the parts that were kept", () => {
    const kept = [{ start: 10, end: 14 }, { start: 20, end: 25 }];
    expect(toSource(kept, 3)).toBe(13);
    expect(toSource(kept, 5)).toBe(21);
    expect(toClip(kept, 21)).toBe(5);
    expect(toClip(kept, 16)).toBe(4);
  });

  it("starts a move where it is the first thing seen", () => {
    const clip = { kept: [{ start: 10, end: 40 }], effects: [{ kind: "zoom", start: 20, end: 21, source: "auto" }], recipe: undefined };
    expect(moveStart("opening", clip)).toBe(0);
    expect(moveStart("ending", clip)).toBe(28.5);
    expect(moveStart("emph", clip)).toBeCloseTo(9.6);
  });
});

describe("the shape, padding and frame of a choice", () => {
  /** A plan that has `y` for the picture, so that which plan was taken can be told. */
  const planAt = (y: number, extra: Record<string, unknown> = {}) => ({ parts: look.clip.parts, zooms: [], layout_settings: { band_on_black: { placement: { picture: { x: 0, y, width: 1080, height: 600 } }, ...extra } } });
  const shaped = { ...look, plans: { ...look.plans, band_on_black: planAt(1), "frame:pip": planAt(9) }, shaped: { "1:1|rounded": { band_on_black: planAt(2, { corners: { picture: 48 } }) }, "4:5|none": { band_on_black: planAt(3) } } } as unknown as typeof look;
  const placed = (clip: { layout_settings: Record<string, unknown> }) => (clip.layout_settings.band_on_black as { placement: { picture: { y: number } } }).placement.picture.y;

  it("takes the plan made for the shape and the padding, and says them in the clip's recipe so that the captions are drawn on that frame", () => {
    const { clip } = previewClip(shaped, catalog, choiceWith({ size: "1:1", pad: "r" }), openings);
    expect(placed(clip)).toBe(2);
    expect(clip.recipe).toMatchObject({ size: "1:1", pad: "rounded" });
    expect(placed(previewClip(shaped, catalog, choiceWith({ size: "4:5" }), openings).clip)).toBe(3);
    // The usual shape and padding are the usual plan, and the recipe says nothing about them.
    const usual = previewClip(shaped, catalog, choiceWith({}), openings).clip;
    expect(placed(usual)).toBe(1);
    expect(usual.recipe).not.toHaveProperty("size");
    // A shape the engine did not plan (an older engine) falls back to the usual plan rather than to nothing.
    expect(placed(previewClip(shaped, catalog, choiceWith({ size: "1:1", pad: "p" }), openings).clip)).toBe(1);
  });

  it("takes the plan of a frame with several people, which is the usual frame where the shot has not the people", () => {
    const { clip, layout } = previewClip(shaped, catalog, choiceWith({ frame: "pip" }), openings);
    expect(layout).toBe("band_on_black");
    expect(placed(clip)).toBe(9);
    expect(clip.recipe).toMatchObject({ frame: "pip" });
  });

  it("reads the shape, the padding, the frame and the background a clip has from its recipe", () => {
    const own = { ...look, clip: { ...look.clip, recipe: { name: "studio", size: "4:5", pad: "rounded", frame: "trio", bg: { kind: "gradient", from: "#2b1055", to: "#7597de" } } } } as unknown as typeof look;
    const found = choiceOfClip(catalog, own.clip, openings);
    expect([found.size, found.pad, found.frame, found.bg]).toEqual(["4:5", "r", "trio", "gradient"]);
    expect([found.bgFrom, found.bgTo]).toEqual(["#2b1055", "#7597de"]);
  });
});

describe("the choice a clip has now", () => {
  const choices: Partial<StyleChoice>[] = [
    {},
    { frame: "solo", look: "dark", capPos: "over", headline: "off", opening: "fade" },
    { frame: "centered", bg: "blur", capLook: "box", capAnim: "highlight" },
    { capLook: "serif", capAnim: "popline", headline: "sub", subLine: "From the full episode", ending: "handle", handle: "@yourname", look: "warm" },
  ];
  for (const patch of choices) {
    it(`finds again what it was made with: ${JSON.stringify(patch)}`, () => {
      const made = choiceWith(patch);
      const { clip } = previewClip(look, catalog, made, openings);
      const found = choiceOfClip(catalog, clip, openings);
      for (const key of Object.keys(made) as (keyof StyleChoice)[]) if (!["musicVolume", "musicPeak", "musicRise", "music"].includes(key)) expect(found[key], key).toEqual(made[key]);
    });
  }

  it("finds the usual openings in a clip file as the engine writes it, which leaves out a whole width, a whole height and a linear ease", () => {
    for (const [name, written] of [["vopen", { kind: "vertical_open", seconds: 1.766, start_height: 0.033, lead: 0.033 }], ["fade", { kind: "fade_up", seconds: 0.8, lead: 0 }]] as const) {
      const { clip } = previewClip(look, catalog, choiceWith({ opening: name }), openings);
      const file = { ...clip, recipe: { ...clip.recipe!, opening: written } } as unknown as typeof look.clip;
      expect(choiceOfClip(catalog, file, openings).opening, name).toBe(name);
    }
  });

  it("reads no captions from the recipe's flag, whatever caption style the clip file kept", () => {
    const { clip } = previewClip(look, catalog, choiceWith({ capLook: "none" }), openings);
    const file = { ...clip, captions: { ...clip.captions, style: "serif" }, recipe: { ...clip.recipe!, captions: { ...clip.recipe!.captions, off: true } } } as unknown as typeof look.clip;
    expect(choiceOfClip(catalog, file, openings).capLook).toBe("none");
    const on = { ...clip, captions: { ...clip.captions, style: "serif" }, recipe: { ...clip.recipe!, captions: { ...clip.recipe!.captions, off: false } } } as unknown as typeof look.clip;
    expect(choiceOfClip(catalog, on, openings).capLook).toBe("serif");
  });

  it("cannot tell a wide frame on a blurred background from a centred one (the clip file has one layout for both), and says centred", () => {
    const { clip } = previewClip(look, catalog, choiceWith({ frame: "wide", bg: "blur" }), openings);
    expect(choiceOfClip(catalog, clip, openings)).toMatchObject({ frame: "centered", bg: "blur" });
  });

  it("uses the list's defaults for what a clip made long ago cannot tell", () => {
    const old = { ...look, clip: { ...look.clip, recipe: undefined, captions: { style: "minimal", keywords: [] }, effects: [] } } as typeof look;
    const found = choiceOfClip(catalog, old.clip, openings);
    expect(found.capLook).toBe("bold");
    expect(found.headline).toBe("on");
    expect(mappingOf(group("opening").options.find((o) => o.id === found.opening))).toBeDefined();
  });
});

describe("the options taken from the study of reels", () => {
  const made = (patch: Partial<StyleChoice>) => previewClip(look, catalog, choiceWith(patch), openings);

  it("puts the light leak on the recipe, the slow push-in over the whole clip, and the captions near the top over the picture", () => {
    expect(made({}).clip.recipe).not.toHaveProperty("cuts");
    expect(made({ cuts: "leak" }).clip.recipe?.cuts).toBe("leak");
    const kept = look.clip.kept;
    const pushes = (made({ emph: "pushin" }).clip.effects ?? []).filter((effect) => effect.kind === "push_in");
    expect(pushes).toHaveLength(1);
    expect([pushes[0]!.start, pushes[0]!.end, pushes[0]!.source]).toEqual([kept[0]!.start, kept[kept.length - 1]!.end, "auto"]);
    const top = made({ frame: "solo", capPos: "top" });
    expect([top.clip.recipe?.captions?.place, top.whole]).toEqual(["top", true]);
    expect(made({ frame: "solo", capPos: "below" }).whole).toBe(false);
    // What is not chosen is as it was: no push-in, no flare, the captions where the layout planned them.
    expect((made({}).clip.effects ?? []).some((effect) => effect.kind === "push_in")).toBe(false);
  });

  it("knows the options a clip made with them has, and starts the cuts move before the first flare", () => {
    const picks = { capLook: "story", capPos: "top", look: "film", emph: "pushin", cuts: "leak", headline: "off", frame: "solo" } as const;
    const clip = made(picks).clip;
    const found = choiceOfClip(catalog, clip as unknown as typeof look.clip, openings);
    expect(Object.fromEntries(Object.keys(picks).map((key) => [key, found[key as keyof typeof picks]]))).toEqual(picks);
    expect(moveStart("cuts", clip)).toBeGreaterThanOrEqual(0);
    expect(moveStart("cuts", { kept: [{ start: 0, end: 30 }], effects: [], recipe: undefined })).toBe(0);
  });

  it("lists them in the groups they belong in, and nothing else of the list changed order", () => {
    expect(optionsFor(group("capPos")).map((option) => option.id)).toEqual(["below", "over", "middle", "top"]);
    expect(optionsFor(group("capLook")).map((option) => option.id)).toEqual(["bold", "clean", "box", "serif", "story", "neon", "glowphrase", "none"]);
    expect(optionsFor(group("look")).map((option) => option.id)).toEqual(["natural", "dark", "bw", "warm", "film", "teal"]);
    expect(optionsFor(group("emph")).map((option) => option.id)).toEqual(["none", "zoom", "shake", "pushin"]);
    expect(optionsFor(group("cuts")).map((option) => option.id)).toEqual(["hard", "leak"]);
    expect(sectionsFor(catalog).find((section) => section.id === "moves")!.groups.map((one) => one.id)).toEqual(["opening", "emph", "cuts", "ending"]);
  });
});

describe("a gaming video", () => {
  const gaming: StyleCatalog = { ...catalog, kind: "gaming" };
  const ggroup = (id: string) => gaming.sections.flatMap((s) => s.groups).find((g) => g.id === id)!;
  const gchoice = (patch: Partial<StyleChoice>): StyleChoice => ({ ...defaultChoice(gaming), ...patch });

  it("is offered the frames, looks and positions that apply to it, with the names it has for them", () => {
    expect(optionsFor(ggroup("frame"), "gaming").map((option) => labelOf(option, "gaming"))).toEqual(["Game only", "Face on top, game below", "Game on top, face below", "Game full, face in corner", "Game centred", "Wide clip"]);
    expect(optionsFor(ggroup("capPos"), "gaming").map((option) => option.id)).toEqual(["below", "over", "middle"]);
    expect(optionsFor(ggroup("capLook"), "gaming").map((option) => option.id)).toEqual(["bold", "clean", "box", "none"]);
    expect(labelOf(ggroup("headline").options.find((option) => option.id === "on")!, "gaming")).toBe("Title box");
    expect(sectionsFor(gaming).map((section) => section.id)).toEqual(["frame", "captions", "templates", "background", "music", "moves"]);
    // The podcast list is as it was.
    expect(optionsFor(group("frame")).map((option) => option.id)).toEqual(["solo", "split", "pip", "trio", "centered", "wide"]);
    expect(isPickable(ggroup("frame").options.find((option) => option.id === "trio")!, "gaming")).toBe(false);
  });

  it("starts from face on top with no captions and a title box, and each frame is the layout the engine plans it with", () => {
    const start = defaultChoice(gaming);
    expect([start.frame, start.capLook, start.headline, start.music, start.opening]).toEqual(["split", "none", "on", "none", "hard"]);
    const layout = (frame: string) => layoutOf(gaming, gchoice({ frame }));
    expect(["solo", "split", "flip", "pip", "centered", "wide"].map(layout)).toEqual(["game_only", "facecam_above_gameplay", "gameplay_above_facecam", "game_with_window", "band_on_black", "full_frame_on_dark"]);
    // The same frames on a podcast video are what they were.
    expect(layoutOf(catalog, choiceWith({ frame: "solo" }))).toBe("speaker_focus");
    expect(layoutOf(catalog, choiceWith({ frame: "pip" }))).toBe("band_on_black");
    expect(stylesOfKind(gaming).styles.map((style) => style.id)).toEqual(["game", "gcap", "gpip", "gx", "graw"]);
  });

  it("keeps the gaming title box in the preview, with the words and emoji the engine made of the hook, and the captions' look is the gaming one", () => {
    const withTitle = { ...look, gaming_title: { text: "Speed screams at the ending", emoji: "crying" } };
    const { clip } = previewClip(withTitle, gaming, gchoice({ capLook: "clean" }), openings);
    expect(clip.recipe?.title).toEqual({ mode: "bar", text: "Speed screams at the ending", emoji: "crying" });
    expect(clip.captions.style).toBe("gaming_plain");
    expect(previewClip(withTitle, gaming, gchoice({ headline: "off" }), openings).clip.recipe?.title).toEqual({ mode: "off" });
    expect(previewClip(withTitle, gaming, gchoice({}), openings).clip.captions.style).toBe("gaming");
  });

  it("switches off the frames with the face in them for a clip the engine could not plan them for, and does so for gaming only", () => {
    const noCamera = { unplanned: { facecam_above_gameplay: "There is no streamer camera in this clip.", game_with_window: "There is no streamer camera in this clip." } };
    expect(unavailableFor(gaming, noCamera).map((entry) => [entry.group, entry.option])).toEqual([["frame", "split"], ["frame", "pip"]]);
    expect(unavailableFor(gaming, noCamera)[0]!.reason).toMatch(/no streamer camera/);
    expect(unavailableFor(catalog, noCamera)).toEqual([]);
  });

  it("knows the choice of a gaming clip made before the studio: face on top, no captions, a title box", () => {
    const clip = { ...look.clip, recipe: { name: "gaming_seam", captions: { off: true }, title: { mode: "bar" } }, captions: { style: "gaming", keywords: [] }, effects: [], parts: look.clip.parts.map((part) => ({ ...part, layout: "facecam_above_gameplay" })) } as unknown as typeof look.clip;
    expect(choiceOfClip(gaming, clip, openings)).toMatchObject({ frame: "split", capLook: "none", headline: "on" });
  });
});
