import { describe, expect, it } from "vitest";
import openingsFile from "../../../../crates/engine/src/recipes/openings.json";
import { studioCatalog } from "../bridge/mockStudio";
import { createMockBridge } from "../bridge/mock";
import { mockStudioLook } from "../bridge/mockStudioLook";
import type { StyleCatalog, StyleChoice } from "../bridge/types";
import * as studio from "./studio";
import { ART, backgroundOf, bigMoments, cutoutNotes, previewCutoutNote, choiceOfClip, choiceOfStyle, defaultChoice, frameHeightOf, frameNotes, groupIsFor, groupMoment, notPlanned, planFor, planKeyOf, plansNeeded, roundedPlan, withPlans, inputsFor, inputsOf, isPickable, labelOf, layoutOf, mappingOf, endingStart, leadNotes, leadOfClip, leadSeconds, numbersOf, optionsFor, pickedWith, previewClip, sectionsFor, styleOfChoice, stylesOfKind, summaryOf, toClip, toSource, toVideoSource, unavailableFor, videoSeconds, withStarts, type Mapping, type Opening } from "./studio";
import realClip from "./realClip.fixture.json";

const catalog: StyleCatalog = studioCatalog();
const openings = openingsFile as Record<string, Opening>;
const look = mockStudioLook("clip-1", "Why tiny changes transform how you speak");
const choiceWith = (patch: Partial<StyleChoice>): StyleChoice => ({ ...defaultChoice(catalog), ...patch });
const group = (id: string) => catalog.sections.flatMap((s) => s.groups).find((g) => g.id === id)!;

describe("what can be picked", () => {
  it("offers only options built and for podcasts, and hides the ones for another kind of video", () => {
    // One list for a shot with one person, and one each for the shots with two, three and four people; the frames that are for gaming videos only are not shown.
    expect(optionsFor(group("frame"), "podcast").map((o) => o.label)).toEqual(["Full screen", "Tall window", "Square window", "Wide close-up", "Head window", "Whole shot"]);
    expect(optionsFor(group("frame2"), "podcast").map((o) => o.label)).toEqual(["Speaker only", "Stacked", "Side by side", "Picture in picture", "Whole shot"]);
    expect(optionsFor(group("frame3"), "podcast").map((o) => o.label)).toEqual(["Speaker only", "Three stacked", "Whole shot"]);
    expect(optionsFor(group("frame4"), "podcast").map((o) => o.label)).toEqual(["Speaker only", "Grid of four", "Whole shot"]);
    // No paragraph under the frames: a few words on each option instead.
    for (const id of ["frame", "frame2", "frame3", "frame4"]) {
      expect(group(id).hint).toBeUndefined();
      for (const option of optionsFor(group(id), "podcast")) expect(option.tip, `${id}:${option.id}`).toBeTruthy();
    }
    for (const option of catalog.sections.flatMap((s) => s.groups).flatMap((g) => optionsFor(g, "podcast"))) expect(isPickable(option, "podcast")).toBe(option.status === "ready");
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
    expect(summaryOf(catalog, defaultChoice(catalog), ["frame", "capLook"])).toBe("Whole shot · Bold Caps");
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
    expect(keys({ watermark: "logo" })).toEqual(["logo"]);
    expect(keys({ watermark: "handle" })).toEqual(["handle"]);
    expect(keys({ card: "logo" })).toEqual(["logo"]);
    // How a card comes in asks for nothing: what is on it is the ending's.
    expect(keys({ end_card: { seconds: 2, fade_in: 0.3 } })).toEqual([]);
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
    const cardPlan = { parts: look.clip.parts, zooms: [], layout_settings: { post_card: { placement: { picture: { x: 98, y: 466, width: 884, height: 498 } } } } };
    const planned = { ...look, groups: { frame2: { shots: 2, uncut: 0 } }, plans: { ...look.plans, post_card: cardPlan, "frame:centered+2pip": { ...cardPlan, layout_settings: {} } } } as unknown as typeof look;
    expect(previewClip(planned, catalog, choiceWith({ template: "xlight", frame2: "pip" }), openings).plan).toBe(cardPlan);
  });

  it("fills the frame with the full-screen picture wherever the captions are, and takes a window's own plan for captions over it", () => {
    const plan = (y: number) => ({ parts: look.clip.parts, zooms: [], layout_settings: { speaker_focus: { placement: { picture: { x: 0, y: 0, width: 1080, height: 1920 } }, safe_zones: { title: { x: 0, y, width: 1, height: 1 }, captions: { x: 0, y, width: 1, height: 1 } } } } });
    const planned = { ...look, plans: { ...look.plans, "frame:solo": plan(1), "frame:tall": plan(2) }, shaped: { "9:16|none|whole": { "frame:tall": plan(3) } } } as unknown as typeof look;
    const taken = (patch: Partial<StyleChoice>) => previewClip(planned, catalog, choiceWith(patch), openings);
    const mark = (patch: Partial<StyleChoice>) => taken(patch).plan?.layout_settings.speaker_focus?.safe_zones?.captions.y;
    // Full screen: one plan, the whole frame, with the captions below (on the picture, under the face), over it, or off.
    for (const patch of [{ capPos: "below" }, { capPos: "over" }, { capPos: "middle" }, { capPos: "below", capLook: "none" }]) {
      expect([mark({ frame: "solo", ...patch }), taken({ frame: "solo", ...patch }).whole]).toEqual([1, true]);
      expect(taken({ frame: "solo", ...patch }).plan?.layout_settings.speaker_focus?.placement?.picture?.height).toBe(1920);
    }
    // A window has the captions under it, or over it: each has its plan.
    expect([mark({ frame: "tall", capPos: "below" }), taken({ frame: "tall", capPos: "below" }).whole]).toEqual([2, false]);
    expect([mark({ frame: "tall", capPos: "over" }), taken({ frame: "tall", capPos: "over" }).whole]).toEqual([3, true]);
  });

  it("names the plan by the one-person frame and the choice for each group the clip has shots for, and offers only those groups", () => {
    const choice = choiceWith({ frame: "solo", frame2: "stacked", frame3: "speaker", frame4: "grid" });
    expect(planKeyOf(catalog, choice, { groups: {} })).toBe("frame:solo");
    expect(planKeyOf(catalog, choice, { groups: { frame2: { shots: 3, uncut: 0 } } })).toBe("frame:solo+2stacked");
    expect(planKeyOf(catalog, choice, { groups: { frame4: { shots: 1, uncut: 0 }, frame2: { shots: 3, uncut: 0 } } })).toBe("frame:solo+2stacked+4grid");
    expect(planKeyOf(catalog, choiceWith({ template: "news" }), { groups: { frame2: { shots: 3, uncut: 0 } } })).toBe("news_card");
    const two = { groups: { frame2: { shots: 3, uncut: 0 } } };
    expect(["frame", "frame2", "frame3", "frame4", "size", "capLook"].filter((id) => groupIsFor(two, id))).toEqual(["frame", "frame2", "size", "capLook"]);
    expect(["frame", "frame2", "frame3", "frame4"].filter((id) => groupIsFor(look, id))).toEqual(["frame"]);
    // The mock clip has one person in every shot: every option for several people is switched off for it, with the reason.
    expect(look.blocked?.find((entry) => entry.group === "frame2" && entry.option === "stacked")?.reason).toBe("This clip has no shot with two people on screen.");
  });

  it("asks only for the plans one press away, and puts the ones that come later with the rest", () => {
    const two = { groups: { frame2: { shots: 3, uncut: 0 } } };
    const needed = plansNeeded(catalog, choiceWith({ frame: "solo", frame2: "stacked" }), two);
    // The choice, the five other one-person frames with it, and the four other choices for two people: ten, not every mix.
    expect(needed).toHaveLength(10);
    expect(needed).toEqual(expect.arrayContaining(["frame:solo+2stacked", "frame:tall+2stacked", "frame:centered+2stacked", "frame:solo+2side", "frame:solo+2whole"]));
    expect(needed).not.toContain("frame:tall+2side");
    // A ready-made look is one more.
    expect(plansNeeded(catalog, choiceWith({}), two, [choiceWith({ frame: "tall", frame2: "pip" })])).toContain("frame:tall+2pip");
    const have = { ...look, plans: { a: look.plans["frame:solo"]! }, unplanned: { b: "no" }, shaped: { "1:1|none": { a: look.plans["frame:solo"]! } } } as unknown as typeof look;
    expect(["a", "b", "c"].filter((key) => notPlanned(have, key))).toEqual(["c"]);
    const more = withPlans(have, { plans: { c: look.plans["frame:tall"]! }, unplanned: { d: "cannot" }, shaped: { "1:1|none": { c: look.plans["frame:tall"]! }, "4:5|none": { c: look.plans["frame:tall"]! } } });
    expect([Object.keys(more.plans), Object.keys(more.unplanned), Object.keys(more.shaped!["1:1|none"]!), Object.keys(more.shaped!["4:5|none"]!)]).toEqual([["a", "c"], ["b", "d"], ["a", "c"], ["c"]]);
    expect(more.clip).toBe(have.clip);
  });

  it("says in plain words when shots could not be cut, and nothing when all could", () => {
    expect(frameNotes({ uncut: {} })).toEqual([]);
    expect(frameNotes(null)).toEqual([]);
    expect(frameNotes({ uncut: { frame2: { shots: 9, uncut: 2 } } })).toEqual([{ group: "frame2", note: "In 2 of 9 shots the people are too small to cut out; those show the whole shot." }]);
    expect(frameNotes({ uncut: { frame3: { shots: 4, uncut: 1 } } })[0]!.note).toBe("In 1 of 4 shots the people are too small to cut out; that one shows the whole shot.");
    expect(frameNotes({ uncut: { frame4: { shots: 3, uncut: 3 } } })[0]!.note).toBe("In all 3 of these shots the people are too small to cut out, so they show the whole shot.");
    expect(frameNotes({ uncut: { frame2: { shots: 1, uncut: 1 } } })[0]!.note).toBe("In this shot the people are too small to cut out, so it shows the whole shot.");
  });

  it("bring what they need of the rest of the choice, as the engine says with the list", async () => {
    const { picks } = await createMockBridge("cards", { fast: true, freeze: true }).styleCatalog();
    const card = { frame: "centered", frame2: "whole", frame3: "whole", frame4: "whole", size: "9:16", capPos: "below" };
    expect(pickedWith(picks, "template", "xdark")).toEqual(card);
    expect(pickedWith(picks, "template", "news")).toEqual(card);
    for (const sticker of ["tiktok", "poll", "comment"]) expect(pickedWith(picks, "template", sticker)).toEqual({ frame: "solo", frame2: "speaker", frame3: "speaker", frame4: "speaker" });
    expect(pickedWith(picks, "template", "none")).toEqual({});
    for (const option of ["stacked", "pip"]) expect(pickedWith(picks, "frame2", option)).toEqual({});
    // Side by side has its captions under the two pictures.
    expect(pickedWith(picks, "frame2", "side")).toEqual({ capPos: "below" });
    expect(pickedWith(picks, "frame", "solo")).toEqual({});
    expect(pickedWith(picks, "size", "1:1")).toEqual({});
  });

  it("read the limits of typed words and a poll's usual words from the engine's list, not from a copy", () => {
    const limits = { ...catalog.limits, sub_line: 11, handle: 12, poll: { question: "Q?", a: "Aye", b: "Nay" } };
    const asked = (mapping: Mapping) => inputsOf(mapping, limits);
    expect(asked({ title: { mode: "sub" } })[0]?.max).toBe(11);
    expect(asked({ card: "handle" })[0]?.max).toBe(12);
    expect(asked({ template: { kind: "poll" } }).map((input) => input.initial)).toEqual(["Q?", "Aye", "Nay"]);
    const poll = previewClip(look, { ...catalog, limits }, choiceWith({ template: "poll", frame: "solo" }), openings).clip.recipe?.template;
    expect(poll).toEqual({ kind: "poll", question: "Q?", a: "Aye", b: "Nay" });
  });
});

describe("how a clip starts", () => {
  it("is written into the recipe when the choice is the best moment first, and read back from a clip that has it", () => {
    const gaming = { ...catalog, kind: "gaming" as const };
    const opened = previewClip(look, gaming, choiceWith({ bestFirst: "on" }), openings).clip;
    expect(opened.recipe?.best_first).toBe(true);
    // From the beginning leaves the line out, as the engine does (a clip file without it is one that plays from its beginning).
    const plain = previewClip(look, gaming, choiceWith({ bestFirst: "off" }), openings).clip;
    expect(plain.recipe).not.toHaveProperty("best_first");
    expect(choiceOfClip(gaming, opened, openings).bestFirst).toBe("on");
    expect(choiceOfClip(gaming, plain, openings).bestFirst).toBe("off");
    // The moment is the clip's own, chosen by the engine; it plays only when the style says so.
    expect(opened.best_moment).toEqual({ start: 20, end: 26, by: "rules" });
    expect(leadOfClip(opened)).toEqual({ start: 20, end: 26 });
    expect(leadOfClip(plain)).toBeNull();
    // A clip with no moment of its own is shown with the one the engine says the rules would choose; one with none to choose has none.
    const { best_moment: _own, ...unmarked } = look.clip as Record<string, unknown>;
    const old = { ...look, clip: unmarked as typeof look.clip };
    expect(previewClip(old, gaming, choiceWith({ bestFirst: "on" }), openings).clip.best_moment).toEqual({ start: 20, end: 26, by: "rules" });
    expect(previewClip(old, gaming, choiceWith({ bestFirst: "off" }), openings).clip).not.toHaveProperty("best_moment");
    expect(previewClip({ ...old, lead: null }, gaming, choiceWith({ bestFirst: "on" }), openings).clip).not.toHaveProperty("best_moment");
    // A new gaming video has it on, a new podcast video has it off, and the plain ready-made style has it off.
    expect(defaultChoice(gaming).bestFirst).toBe("on");
    expect(defaultChoice(catalog).bestFirst).toBe("off");
    expect(catalog.styles.find((style) => style.id === "raw")!.set.bestFirst).toBe("off");
  });

  it("is never the best moment first on a podcast video, whatever the choice says", () => {
    const opened = previewClip(look, catalog, choiceWith({ bestFirst: "on" }), openings).clip;
    expect(opened.recipe).not.toHaveProperty("best_first");
    expect(leadOfClip(opened)).toBeNull();
  });
});

describe("the video as the player plays it", () => {
  const kept = [{ start: 10, end: 14 }, { start: 20, end: 36 }];
  const clip = { kept, recipe: { name: "studio", best_first: true }, best_moment: { start: 25, end: 31 } };

  it("is the lead and then the clip, and the lead is a moment of the clip's own", () => {
    const lead = leadOfClip(clip);
    expect(lead).toEqual({ start: 25, end: 31 });
    expect(videoSeconds(clip)).toBe(20 + 6);
    expect(leadSeconds(lead)).toBe(6);
    // A time under the lead's length is a moment of the best moment; after it, the clip's own time counted from the lead's end.
    expect(toVideoSource(kept, lead, 0)).toBe(25);
    expect(toVideoSource(kept, lead, 1.5)).toBe(26.5);
    expect(toVideoSource(kept, lead, 6)).toBe(10);
    expect(toVideoSource(kept, lead, 6 + 3)).toBe(13);
    expect(toVideoSource(kept, lead, 6 + 5)).toBe(21);
    // With no lead the video is the clip, as it always was.
    expect(toVideoSource(kept, null, 5)).toBe(21);
    expect(videoSeconds({ ...clip, recipe: { name: "studio" } })).toBe(20);
  });

  it("leaves a moment that begins in the clip's first seconds, or is too short, where it is: the clip plays from its beginning", () => {
    expect(leadOfClip({ ...clip, best_moment: { start: 11, end: 17 } })).toBeNull();
    expect(leadOfClip({ ...clip, best_moment: { start: 25, end: 26 } })).toBeNull();
    expect(leadOfClip({ ...clip, best_moment: { start: 13, end: 21 } })).toBeNull();
    expect(leadOfClip({ ...clip, kept: [{ start: 10, end: 20 }], best_moment: { start: 16, end: 22 } })).toBeNull();
  });

  it("plays a lead of five seconds at least, and one that begins at least as far into the clip as it is long", () => {
    // Under five seconds: no lead. Five: a lead.
    expect(leadOfClip({ ...clip, best_moment: { start: 25, end: 29.9 } })).toBeNull();
    expect(leadOfClip({ ...clip, best_moment: { start: 25, end: 30 } })).toEqual({ start: 25, end: 30 });
    // The second part begins 4 s into the clip: a moment of 6 s must begin 6 s in, so at 22 s of the source at the soonest.
    expect(leadOfClip({ ...clip, best_moment: { start: 21.9, end: 27.9 } })).toBeNull();
    expect(leadOfClip({ ...clip, best_moment: { start: 22, end: 28 } })).toEqual({ start: 22, end: 28 });
    // A kept part under five seconds has no room for one; a clip under twenty seconds has none.
    expect(leadOfClip({ ...clip, kept: [{ start: 10, end: 14 }, { start: 20, end: 36 }, { start: 40, end: 44 }], best_moment: { start: 40, end: 44 } })).toBeNull();
    expect(leadOfClip({ ...clip, kept: [{ start: 10, end: 14 }, { start: 20, end: 35.9 }] })).toBeNull();
  });

  it("starts an ending's move from the end of the video, the lead counted", () => {
    expect(endingStart(clip)).toBe(26 - 1.5);
  });

  it("says why the best moment is not first only when the choice is the best moment first", () => {
    const why = "This clip's best moment is already at its start, so it plays from the beginning.";
    expect(leadNotes(choiceWith({ bestFirst: "on" }), { no_lead: why })).toEqual([{ group: "bestFirst", note: why }]);
    expect(leadNotes(choiceWith({ bestFirst: "off" }), { no_lead: why })).toEqual([]);
    expect(leadNotes(choiceWith({ bestFirst: "on" }), { no_lead: null })).toEqual([]);
    expect(leadNotes(choiceWith({ bestFirst: "on" }), undefined)).toEqual([]);
  });
});

describe("the choice a clip has", () => {
  it("is the one recorded on the clip file when the studio styled it, whatever else the file shows", () => {
    const chosen = choiceWith({ frame: "solo", capLook: "serif", look: "warm", handle: "@me", musicVolume: -9 });
    // The file shows the usual podcast look, but it says what was chosen: nothing is guessed.
    const styled = { ...look.clip, studio_choice: chosen } as typeof look.clip;
    // (Except how it starts, which is what the clip's own recipe says: a clip that plays from its beginning is "from the beginning" whatever was recorded.)
    expect(choiceOfClip(catalog, styled, openings)).toEqual({ ...chosen, bestFirst: "off" });
    const opened = { ...styled, recipe: { ...(styled as { recipe?: object }).recipe, name: "studio", best_first: true } } as typeof look.clip;
    expect(choiceOfClip(catalog, opened, openings)).toEqual({ ...chosen, bestFirst: "on" });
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
    expect(clip.parts).toEqual(look.plans["frame:solo"]!.parts);
    expect(clip.layout_settings.speaker_focus?.placement?.picture?.height).toBe(1920);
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
    expect(previewClip(look, catalog, choiceWith({ watermark: "logo" }), openings).clip.recipe?.ending).toBeUndefined();
    expect(previewClip(look, catalog, choiceWith({ watermark: "logo", logo: " /me/logo.png " }), openings).clip.recipe?.ending).toEqual({ logo: { image: "/me/logo.png" } });
    // A place of its own is written; the top right corner, where it always was, is not. A handle is a line of text in place of the picture.
    expect(previewClip(look, catalog, choiceWith({ watermark: "logo", markPos: "bl", logo: "/me/logo.png" }), openings).clip.recipe?.ending).toEqual({ logo: { image: "/me/logo.png", place: "bottom_left" } });
    expect(previewClip(look, catalog, choiceWith({ watermark: "handle", markPos: "bc", handle: " @sam " }), openings).clip.recipe?.ending).toEqual({ logo: { text: "@sam", place: "bottom_centre" } });
    expect(previewClip(look, catalog, choiceWith({ watermark: "none", markPos: "bc", handle: "@sam" }), openings).clip.recipe?.ending).toBeUndefined();
    // The watermark is apart from the ending: a logo on the card the picture fades to, and the handle on the picture.
    expect(previewClip(look, catalog, choiceWith({ ending: "logocard", cardIn: "fade", watermark: "handle", handle: "@sam", logo: "/me/logo.png" }), openings).clip.recipe?.ending).toEqual({ fade_out: 0.2, card: { seconds: 2.5, fade_in: 0.27, fade_out: 0.2, image: "/me/logo.png" }, logo: { text: "@sam" } });
    // How the card comes in means nothing with no card.
    expect(previewClip(look, catalog, choiceWith({ ending: "stop", cardIn: "glow", handle: "@sam" }), openings).clip.recipe?.ending).toBeUndefined();
    expect(previewClip(look, catalog, choiceWith({}), openings).clip.recipe).not.toHaveProperty("emph");
    // The ending's move starts early enough to see the badge slide up.
    expect(endingStart({ kept: [{ start: 0, end: 30 }], recipe: { name: "x", ending: { follow: {} } } })).toBe(27.5);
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
    expect(endingStart(clip)).toBe(28.5);
  });

  it("tells the cards with a handle or a logo apart by how they come in, and reads a watermark and a title's place back from a clip", () => {
    for (const ending of ["handle", "logocard"]) {
      for (const cardIn of ["cut", "fade", "glow"]) {
        const made = previewClip(look, catalog, choiceWith({ ending, cardIn, handle: "@samrivera", logo: "/me/logo.png" }), openings).clip;
        const found = choiceOfClip(catalog, made, openings);
        expect([found.ending, found.cardIn], `${ending} ${cardIn}`).toEqual([ending, cardIn]);
      }
    }
    // A watermark and its place are read back from a clip too, and a title's place.
    for (const [watermark, markPos] of [["logo", "tr"], ["logo", "bl"], ["handle", "bc"], ["none", "tr"]]) {
      const found = choiceOfClip(catalog, previewClip(look, catalog, choiceWith({ watermark, markPos, handle: "@samrivera", logo: "/me/logo.png" }), openings).clip, openings);
      expect([found.watermark, found.markPos]).toEqual([watermark, markPos]);
    }
    for (const titlePos of ["auto", "top", "middle", "bottom"]) expect(choiceOfClip(catalog, previewClip(look, catalog, choiceWith({ titlePos }), openings).clip, openings).titlePos).toBe(titlePos);
    // A clip the studio styled before the ending and the watermark were apart has the old names recorded: they are read as what they are now.
    const before = (ending: string) => {
      const { cardIn: _cardIn, watermark: _watermark, markPos: _markPos, titlePos: _titlePos, ...written } = { ...choiceWith({}), ending };
      return choiceOfClip(catalog, { ...look.clip, studio_choice: written as never }, openings);
    };
    expect([before("logo").ending, before("logo").watermark, before("logo").markPos]).toEqual(["stop", "logo", "tr"]);
    expect([before("glow").ending, before("glow").cardIn, before("glow").watermark]).toEqual(["handle", "glow", "none"]);
    expect([before("fadecard").ending, before("fadecard").cardIn]).toEqual(["handle", "fade"]);
    expect([before("follow").ending, before("follow").cardIn, before("follow").titlePos]).toEqual(["follow", "cut", "auto"]);
    const glow = previewClip(look, catalog, choiceWith({ ending: "handle", cardIn: "glow", handle: "@samrivera" }), openings).clip.recipe!.ending!;
    expect(glow).toEqual({ fade_out: 0.166, card: { seconds: 2.55, fade_in: 0.47, fade_out: 0.5, look: "mark", text: "@samrivera" } });
    for (const cuts of ["dissolve", "slide", "dip"]) expect(choiceOfClip(catalog, previewClip(look, catalog, choiceWith({ cuts }), openings).clip, openings).cuts).toBe(cuts);
    // A card is known by its kind, not its numbers: the short black card of the "dark, one word" preset (0.4 s, nothing on it) is still the handle card, as it
    // always read, and a glow card whose lengths were tuned since the clip was made is still the glow card, not the fade to the card.
    const withCard = (ending: unknown) => ({ ...look.clip, recipe: { name: "dark_one_word", ending } }) as typeof look.clip;
    expect(choiceOfClip(catalog, withCard({ card: { seconds: 0.4, fade_in: 0 } }), openings).ending).toBe("handle");
    expect(choiceOfClip(catalog, withCard({ fade_out: 0.3, card: { seconds: 2.6, fade_in: 0.5, fade_out: 0.6, look: "mark", text: "@me" } }), openings).cardIn).toBe("glow");
    expect(choiceOfClip(catalog, withCard({ fade_out: 0.3, card: { seconds: 2.45, fade_in: 0.2, fade_out: 0.1, look: "mark", text: "@me" } }), openings).cardIn).toBe("fade");
    expect(choiceOfClip(catalog, withCard({}), openings).ending).toBe("stop");
  });
});

describe("the shape, padding and frame of a choice", () => {
  /** A plan that has `y` for the picture, so that which plan was taken can be told. */
  const planAt = (y: number, extra: Record<string, unknown> = {}) => ({ parts: look.clip.parts, zooms: [], layout_settings: { band_on_black: { placement: { picture: { x: 0, y, width: 1080, height: 600 } }, ...extra } } });
  const shaped = { ...look, corner_radius: 40, groups: { frame2: { shots: 2, uncut: 0 } }, plans: { ...look.plans, "frame:centered+2whole": planAt(1), "frame:centered+2pip": planAt(9) }, shaped: { "1:1|padded": { "frame:centered+2whole": planAt(2) }, "4:5|none": { "frame:centered+2whole": planAt(3) } } } as unknown as typeof look;
  const placed = (clip: { layout_settings: Record<string, unknown> }) => (clip.layout_settings.band_on_black as { placement: { picture: { y: number } } }).placement.picture.y;

  it("takes the plan made for the shape and the padding, and says them in the clip's recipe so that the captions are drawn on that frame", () => {
    const { clip } = previewClip(shaped, catalog, choiceWith({ size: "1:1", pad: "r" }), openings);
    expect(placed(clip)).toBe(2);
    expect(clip.recipe).toMatchObject({ size: "1:1", pad: "rounded" });
    // Rounded corners are the padded plan with the corners put on by the window, at the roundness the engine says; the same object each time.
    expect((clip.layout_settings.band_on_black as { corners?: unknown }).corners).toEqual({ picture: 40 });
    expect(planFor(shaped, "frame:centered+2whole", "1:1", "rounded")).toBe(planFor(shaped, "frame:centered+2whole", "1:1", "rounded"));
    expect((planFor(shaped, "frame:centered+2whole", "9:16", "corners")!.layout_settings.band_on_black as { corners?: unknown }).corners).toEqual({ picture: 40 });
    expect((planFor(shaped, "frame:centered+2whole", "9:16", "none")!.layout_settings.band_on_black as { corners?: unknown }).corners).toBeUndefined();
    // A card's window keeps its own roundness, and a piece that has one (a round window) keeps it.
    const own = roundedPlan({ parts: [], zooms: [], layout_settings: { post_card: { placement: { picture: { x: 0, y: 0, width: 1, height: 1 } } }, picture_in_picture: { placement: { picture: { x: 0, y: 0, width: 1, height: 1 }, window: { x: 0, y: 0, width: 1, height: 1 } }, corners: { window: 170 } } } } as never, 40);
    expect([(own.layout_settings.post_card as { corners?: unknown }).corners, (own.layout_settings.picture_in_picture as { corners?: unknown }).corners]).toEqual([undefined, { picture: 40, window: 170 }]);
    expect(placed(previewClip(shaped, catalog, choiceWith({ size: "4:5" }), openings).clip)).toBe(3);
    // The usual shape and padding are the usual plan, and the recipe says nothing about them.
    const usual = previewClip(shaped, catalog, choiceWith({}), openings).clip;
    expect(placed(usual)).toBe(1);
    expect(usual.recipe).not.toHaveProperty("size");
    // A shape the engine did not plan falls back to the usual plan rather than to nothing.
    expect(placed(previewClip(shaped, catalog, choiceWith({ size: "4:5", pad: "p" }), openings).clip)).toBe(1);
  });

  it("takes the plan of the choice for the shots with several people, and says the choice in the clip's recipe", () => {
    const { clip, key } = previewClip(shaped, catalog, choiceWith({ frame2: "pip" }), openings);
    expect(key).toBe("frame:centered+2pip");
    expect(placed(clip)).toBe(9);
    expect(clip.recipe).toMatchObject({ frame: "centered", several: { two: "pip", three: "speaker", four: "speaker" } });
  });

  it("reads the shape, the padding, the frame and the background a clip has from its recipe", () => {
    const own = { ...look, clip: { ...look.clip, recipe: { name: "studio", size: "4:5", pad: "rounded", frame: "centered", several: { two: "side", three: "stacked", four: "grid" }, bg: { kind: "gradient", from: "#2b1055", to: "#7597de" } } } } as unknown as typeof look;
    const found = choiceOfClip(catalog, own.clip, openings);
    expect([found.size, found.pad, found.frame, found.bg]).toEqual(["4:5", "r", "centered", "gradient"]);
    expect([found.frame2, found.frame3, found.frame4]).toEqual(["side", "stacked", "grid"]);
    expect([found.bgFrom, found.bgTo]).toEqual(["#2b1055", "#7597de"]);
  });
});

describe("the choice a clip has now", () => {
  const choices: Partial<StyleChoice>[] = [
    {},
    { frame: "solo", frame2: "speaker", frame3: "speaker", frame4: "speaker", look: "dark", capPos: "over", headline: "off", opening: "fade" },
    { frame: "solo", frame2: "stacked", frame3: "whole", frame4: "grid", capPos: "below" },
    { frame: "square", frame2: "side", frame3: "speaker", frame4: "whole", bg: "blur" },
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

  it("reads a clip all on the engine's own blurred layout, with no style that says its frame, as the whole shot on a blurred background", () => {
    const part = { ...look.clip.parts[0]!, layout: "full_frame_on_blur" };
    const old = { ...look.clip, recipe: { name: "podcast_punch" }, parts: [part] } as unknown as typeof look.clip;
    expect(choiceOfClip(catalog, old, openings)).toMatchObject({ frame: "centered", bg: "blur", frame2: "whole" });
  });

  it("reads a clip on the whole shot, made before a style said how a group is shown, as following the talker in a group of three or four", () => {
    const old = { ...look.clip, recipe: { name: "podcast_punch" } } as unknown as typeof look.clip;
    expect(choiceOfClip(catalog, old, openings)).toMatchObject({ frame: "centered", frame2: "whole", frame3: "speaker", frame4: "speaker" });
  });

  it("takes the stills of a group for several people at a moment with that many in the shot", () => {
    const at = { ...look, moments: { frame2: look.clip.kept[0]!.start + 7 } };
    expect(groupMoment(at, "frame2")).toBeCloseTo(7);
    expect(groupMoment(at, "frame3")).toBeUndefined();
    expect(groupMoment(look, "capLook")).toBeUndefined();
  });

  it("reads a clip made before a style said its frame from its layout: a close crop on the speaker is full screen, following the speaker", () => {
    const part = { ...look.clip.parts[0]!, layout: "speaker_focus" };
    const old = { ...look.clip, recipe: { name: "podcast_punch" }, parts: [part] } as unknown as typeof look.clip;
    expect(choiceOfClip(catalog, old, openings)).toMatchObject({ frame: "solo", frame2: "speaker", frame3: "speaker", frame4: "speaker" });
  });

  it("uses the list's defaults for what a clip made long ago cannot tell", () => {
    const old = { ...look, clip: { ...look.clip, recipe: undefined, captions: { style: "minimal", keywords: [] }, effects: [] } } as typeof look;
    const found = choiceOfClip(catalog, old.clip, openings);
    expect(found.capLook).toBe("bold");
    expect(found.headline).toBe("on");
    expect(mappingOf(group("opening").options.find((o) => o.id === found.opening), "podcast")).toBeDefined();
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
    // Full screen fills the frame with the captions below too; the whole shot keeps its band.
    expect(made({ frame: "solo", capPos: "below" }).whole).toBe(true);
    expect(made({ frame: "centered", capPos: "below" }).whole).toBe(false);
    // What is not chosen is as it was: no push-in, no flare, the captions where the layout planned them.
    expect((made({}).clip.effects ?? []).some((effect) => effect.kind === "push_in")).toBe(false);
  });

  it("knows the options a clip made with them has, and starts the cuts move before the first flare", () => {
    const picks = { capLook: "story", capPos: "top", look: "film", emph: "pushin", cuts: "leak", headline: "off", frame: "solo" } as const;
    const clip = made(picks).clip;
    const found = choiceOfClip(catalog, clip as unknown as typeof look.clip, openings);
    expect(Object.fromEntries(Object.keys(picks).map((key) => [key, found[key as keyof typeof picks]]))).toEqual(picks);
  });

  it("lists them in the groups they belong in, and nothing else of the list changed order", () => {
    expect(optionsFor(group("capPos"), "podcast").map((option) => option.id)).toEqual(["below", "over", "middle", "top", "low", "chest", "beside", "banner", "behind"]);
    expect(optionsFor(group("capLook"), "podcast").map((option) => option.id)).toEqual(["none", "bold", "clean", "box", "serif", "story", "neon", "glowphrase", "glowslant", "glowone", "glowcaps", "smallcaps", "soft", "softyellow", "serifglow", "scriptaccent", "redwall", "bigword", "giantcaps", "thinside", "scatter", "floating", "stackglow", "creamside", "tinyword"]);
    expect(optionsFor(group("look"), "podcast").map((option) => option.id)).toEqual(["natural", "dark", "bw", "warm", "film", "teal"]);
    expect(optionsFor(group("emph"), "podcast").map((option) => option.id)).toEqual(["none", "zoom", "shake", "pushin", "laugh", "skull", "line", "lineskull"]);
    expect(optionsFor(group("cuts"), "podcast").map((option) => option.id)).toEqual(["hard", "leak", "dissolve", "slide", "dip"]);
    expect(optionsFor(group("ending"), "podcast").map((option) => option.id)).toEqual(["stop", "handle", "logocard", "follow"]);
    // The moves are kept in the list and are not a step; the steps are the six sections the list offers.
    expect(catalog.sections.find((section) => section.id === "moves")!.groups.map((one) => one.id)).toEqual(["opening", "emph", "cuts"]);
    expect(sectionsFor(catalog).map((section) => section.id)).toEqual(["frame", "captions", "title", "background", "music", "ending"]);
    // "None" comes first wherever a thing can be left off.
    for (const [id, none] of [["capLook", "none"], ["headline", "off"], ["bg", "black"], ["pad", "0"], ["look", "natural"], ["music", "none"], ["ending", "stop"], ["watermark", "none"]]) {
      const first = optionsFor(group(id!), "podcast")[0]!;
      expect([id, first.id, id === "music" ? "None" : first.label]).toEqual([id, none, "None"]);
    }
    // A group that depends on another matters only then.
    expect(studio.groupMatters(group("cardIn"), choiceWith({ ending: "stop" }))).toBe(false);
    expect(studio.groupMatters(group("cardIn"), choiceWith({ ending: "logocard" }))).toBe(true);
    expect(studio.groupMatters(group("markPos"), choiceWith({ watermark: "handle" }))).toBe(true);
    expect(studio.groupMatters(group("titlePos"), choiceWith({ headline: "off" }))).toBe(false);
    expect(studio.groupMatters(group("frame"), choiceWith({}))).toBe(true);
    expect(studio.summaryOf(catalog, choiceWith({ capLook: "none", headline: "off", music: "none" }), ["frame", "capLook", "headline", "music"])).toBe("Whole shot · No captions · No title · No music");
  });
});

describe("the small stills", () => {
  it("draws as pictures the groups a still can tell apart, and leaves as words the ones that move or sound", () => {
    const pictured = catalog.sections.flatMap((s) => s.groups).filter((g) => studio.showsInStill(g, "podcast")).map((g) => g.id);
    expect(pictured).toEqual(["frame", "frame2", "frame3", "frame4", "size", "capLook", "capPos", "headline", "titlePos", "bg", "cutout", "pad", "look", "watermark", "markPos", "template"]);
    // A group the list adds later is decided by what its options say they do, with nothing named here.
    const added = { ...group("frame"), id: "people", options: [{ ...group("frame").options[0]!, id: "grid", maps_to: { layout: "speaker_focus", frame: "grid" } }] };
    expect(studio.showsInStill(added as never, "podcast")).toBe(true);
    expect(studio.showsInStill({ ...added, options: [{ ...added.options[0]!, maps_to: { caption_anim: "popin" } }] } as never, "podcast")).toBe(false);
  });

  it("makes the choice a press on an option would make: the option, what it brings along, and the starting colours", () => {
    const base = choiceWith({ frame: "solo", size: "1:1" });
    expect(studio.choiceWith(catalog, base, "template", "xlight")).toMatchObject({ template: "xlight", frame: "centered", size: "9:16", capPos: "below" });
    expect(studio.choiceWith(catalog, base, "bg", "color").bgColour).toBeTruthy();
    expect(studio.choiceWith(catalog, base, "look", "film")).toMatchObject({ look: "film", frame: "solo", size: "1:1" });
  });

  it("takes the still at a spoken word once the opening is over, and at the middle of a clip with no words", () => {
    const kept = [{ start: 10, end: 14 }, { start: 20, end: 30 }];
    const words = [0, 1, 2, 3, 10, 11].map((at) => ({ start: 10 + at, end: 10.4 + at }));
    // The word at 12 s of the video is 2 s in: too early. The one at 13 s is 3.2 s in.
    expect(studio.stillMoment({ kept, words })).toBeCloseTo(3.2);
    // A word that was cut out is not on screen.
    expect(studio.stillMoment({ kept, words: [{ start: 16, end: 16.4 }, { start: 21, end: 21.4 }] })).toBeCloseTo(5.2);
    expect(studio.stillMoment({ kept })).toBe(7);
    // A clip shorter than the wait takes a word of its second half.
    expect(studio.stillMoment({ kept: [{ start: 0, end: 3 }], words: [{ start: 0.2, end: 0.6 }, { start: 1.8, end: 2.2 }] })).toBeCloseTo(2);
  });
});

describe("what the screen does not offer", () => {
  // A real clip that was never styled in the studio (made with the Punch edit style), cut down to what the screen reads of it.
  const real = realClip as unknown as typeof look.clip;
  const realLook = { ...look, clip: real } as typeof look;
  type Had = { recipe: NonNullable<studio.PreviewClip["recipe"]>; effects: { kind: string; start: number; end: number; source?: string }[] };
  const withMoves = (change: (clip: Had) => void) => {
    const copy = structuredClone(real) as unknown as Had;
    change(copy);
    return copy as unknown as typeof look.clip;
  };

  it("reads a real never-styled clip's own moves as the options they are", () => {
    const found = choiceOfClip(catalog, real, openings);
    expect([found.opening, found.emph, found.cuts, found.template]).toEqual(["vopen", "none", "hard", "none"]);
  });

  it("plays a real clip's best moment first when the style says so, and keeps the clip's own opening in its recipe (the player alone leaves the vertical open out)", () => {
    const gaming = { ...catalog, kind: "gaming" as const };
    const opened = previewClip(realLook, gaming, { ...choiceOfClip(catalog, real, openings), bestFirst: "on" }, openings).clip;
    expect(leadOfClip(opened)).toEqual({ start: 712, end: 718 });
    expect(videoSeconds(opened)).toBeCloseTo(23.29 + 6);
    expect(opened.recipe?.opening?.kind).toBe("vertical_open");
    expect(leadOfClip(previewClip(realLook, gaming, { ...choiceOfClip(catalog, real, openings), bestFirst: "off" }, openings).clip)).toBeNull();
  });

  it("keeps a move the clip has that no option of the list is, instead of reading it as none and taking it away", () => {
    // An opening the list does not offer (openings.json has five, the list two of them), zooms the rules put on the big moments with nothing in the
    // recipe to name them, and nothing the list knows at the cuts.
    for (const name of ["glazemind", "scale_up", "ventormen"]) {
      const clip = withMoves((copy) => (copy.recipe.opening = openings[name]!));
      const found = choiceOfClip(catalog, clip, openings);
      expect(found.opening, name).toBe(studio.KEEP);
      // The preview's clip, and so what is drawn, has the clip's own opening still, after something else is changed.
      const made = previewClip({ ...realLook, clip }, catalog, { ...found, headline: "plain" }, openings).clip;
      expect(made.recipe?.opening).toEqual(openings[name]);
    }
    const zoomed = withMoves((copy) => copy.effects.push({ kind: "zoom", start: copy.effects[0]?.start ?? 0, end: (copy.effects[0]?.start ?? 0) + 1, source: "auto" }, { kind: "flash", start: 0, end: 0.3, source: "auto" }));
    const found = choiceOfClip(catalog, zoomed, openings);
    expect(found.emph).toBe(studio.KEEP);
    const made = previewClip({ ...realLook, clip: zoomed }, catalog, { ...found, capLook: "clean" }, openings).clip;
    expect(made.effects!.filter((effect) => effect.kind === "zoom")).toHaveLength(1);
    // What is chosen for a group replaces the clip's own, as it always did.
    const replaced = previewClip({ ...realLook, clip: zoomed }, catalog, { ...found, emph: "none" }, openings).clip;
    expect(replaced.effects!.some((effect) => effect.kind === "zoom")).toBe(false);
    // A clip with no moves at all has nothing to keep.
    const bare = withMoves((copy) => { delete copy.recipe.opening; copy.effects = []; });
    expect([choiceOfClip(catalog, bare, openings).opening, choiceOfClip(catalog, bare, openings).emph, choiceOfClip(catalog, bare, openings).cuts]).toEqual(["hard", "none", "hard"]);
  });

  it("takes what is seen to another clip and leaves that clip its own card and moves; to all the clips, each keeps its own moves", () => {
    const shown = choiceWith({ capLook: "clean", frame: "solo", opening: "fade", emph: "zoom", cuts: "leak", template: "none" });
    const own = choiceWith({ opening: studio.KEEP, emph: "none", cuts: "dip", template: "none" });
    const carried = studio.carriedTo(catalog, shown, own);
    expect([carried.capLook, carried.frame, carried.opening, carried.emph, carried.cuts]).toEqual(["clean", "solo", studio.KEEP, "none", "dip"]);
    // A card of the clip's own comes with the frame it needs; a card the last clip had does not travel.
    const carded = studio.carriedTo(catalog, shown, choiceWith({ template: "xlight" }));
    expect([carded.template, carded.frame, carded.capPos, carded.capLook]).toEqual(["xlight", "centered", "below", "clean"]);
    expect(studio.carriedTo(catalog, choiceWith({ template: "news" }), own).template).toBe("none");
    expect(studio.unofferedGroups(catalog)).toEqual(["template", "opening", "emph", "cuts"]);
    const all = studio.keepingMoves(shown);
    expect([all.opening, all.emph, all.cuts, all.capLook, all.template]).toEqual([studio.KEEP, studio.KEEP, studio.KEEP, "clean", "none"]);
  });

  it("says which step a refused choice is missing something on", () => {
    expect(studio.stepMissing(catalog, choiceWith({}))).toBeNull();
    expect(studio.stepMissing(catalog, choiceWith({ ending: "logocard" }))).toBe("ending");
    expect(studio.stepMissing(catalog, choiceWith({ ending: "logocard", logo: "/me/logo.png" }))).toBeNull();
    expect(studio.stepMissing(catalog, choiceWith({ watermark: "handle" }))).toBe("ending");
    expect(studio.stepMissing(catalog, choiceWith({ headline: "sub" }))).toBe("title");
    expect(studio.stepMissing(catalog, choiceWith({ template: "xlight" }))).toBe("templates");
    // A poll has its usual words, and how a card comes in asks for nothing when there is no card.
    expect(studio.stepMissing(catalog, choiceWith({ template: "poll", cardIn: "glow" }))).toBeNull();
  });

  it("knows a template by the groups that matter, and an old choice by its ending alone", () => {
    const styles = studio.stylesOfKind(catalog).styles;
    const none = styles.find((style) => style.id === "raw")!;
    const picked = choiceOfStyle(catalog, none, {});
    expect(studio.styleOfChoice(catalog, picked, styles)?.id).toBe("raw");
    // Where the title would sit, how the captions would arrive and where a watermark would be say nothing of a clip that has none of them.
    expect(studio.styleOfChoice(catalog, { ...picked, titlePos: "middle", capAnim: "popin", capPos: "top", markPos: "bl", cardIn: "glow" }, styles)?.id).toBe("raw");
    expect(studio.styleOfChoice(catalog, { ...picked, look: "warm" }, styles)).toBeNull();
    // Captions "None" hides where they sit and how they arrive.
    expect(studio.groupMatters(group("capPos"), choiceWith({ capLook: "none" }))).toBe(false);
    expect(studio.groupMatters(group("capAnim"), choiceWith({ capLook: "bold" }))).toBe(true);
    expect(studio.fromBeforeMarks({ ending: "logocard", cardIn: "glow" })).toEqual({ ending: "logocard", cardIn: "glow" });
    expect(studio.fromBeforeMarks({ ending: "handle", cardIn: "fade", markPos: "bl" })).toEqual({ ending: "handle", cardIn: "fade", markPos: "bl" });
    expect(studio.fromBeforeMarks({ ending: "logo", headline: "off" })).toEqual({ ending: "stop", watermark: "logo", markPos: "tr", headline: "off" });
  });
});

describe("a gaming video", () => {
  const gaming: StyleCatalog = studioCatalog("gaming");
  const ggroup = (id: string) => gaming.sections.flatMap((s) => s.groups).find((g) => g.id === id)!;
  const gchoice = (patch: Partial<StyleChoice>): StyleChoice => ({ ...defaultChoice(gaming), ...patch });

  it("is offered the frames, looks and positions that apply to it, with the names it has for them", () => {
    expect(optionsFor(ggroup("frame"), "gaming").map((option) => labelOf(option, "gaming"))).toEqual(["Game only", "Game centred", "Face on top, game below", "Game on top, face below", "Game full, face in corner", "Game box, camera in the corner", "Camera alone", "Wide clip"]);
    expect(optionsFor(ggroup("headline"), "gaming").map((option) => option.id)).toEqual(["off", "on", "yellow", "white", "outline", "capsbox"]);
    expect(optionsFor(ggroup("capPos"), "gaming").map((option) => option.id)).toEqual(["below", "over", "middle"]);
    expect(optionsFor(ggroup("capLook"), "gaming").map((option) => option.id)).toEqual(["none", "bold", "clean", "box"]);
    expect(labelOf(ggroup("headline").options.find((option) => option.id === "on")!, "gaming")).toBe("Title box");
    expect(sectionsFor(gaming).map((section) => section.id)).toEqual(["frame", "captions", "title", "background", "music", "ending"]);
    // A podcast frame is not for it, and it has one frame for every shot: the groups for several people are not offered to it.
    expect(isPickable(ggroup("frame").options.find((option) => option.id === "tall")!, "gaming")).toBe(false);
    expect(optionsFor(ggroup("frame2"), "gaming").map((option) => option.id)).toEqual(["whole"]);
  });

  it("starts from face on top with no captions and a title box, and each frame is the layout the engine plans it with", () => {
    const start = defaultChoice(gaming);
    expect([start.frame, start.capLook, start.headline, start.music, start.opening]).toEqual(["split", "none", "on", "none", "hard"]);
    const layout = (frame: string) => layoutOf(gaming, gchoice({ frame }));
    expect(["solo", "split", "flip", "pip", "centered", "wide", "boxcam", "faceband"].map(layout)).toEqual(["game_only", "facecam_above_gameplay", "gameplay_above_facecam", "game_with_window", "band_on_black", "full_frame_on_dark", "game_box_with_camera", "camera_band"]);
    // The same frames on a podcast video are what they were.
    expect(layoutOf(catalog, choiceWith({ frame: "solo" }))).toBe("speaker_focus");
    // The templates: a plain "None" first, then one for each reel.
    expect(stylesOfKind(gaming).styles.map((style) => [style.id, style.label])).toEqual([["graw", "None"], ["game", "Face on top"], ["gcap", "Face on top + captions"], ["gyellow", "Yellow title, camera in the corner"], ["gplain", "Plain title on black"], ["goutline", "Big capitals on the seam"], ["gboxes", "Boxes on black"]]);
    // A blurred background on a frame with a layout of its own for it is a plan of its own; a podcast's blur changes no plan.
    expect(planKeyOf(gaming, gchoice({ frame: "wide", bg: "blur" }), {})).toBe("frame:wide~blur");
    expect(planKeyOf(gaming, gchoice({ frame: "split", bg: "blur" }), {})).toBe("frame:split");
    expect(planKeyOf(catalog, choiceWith({ frame: "centered", bg: "blur" }), {})).toBe("frame:centered");
    // The background step's tiles are drawn from the plan of the other background: asked for with the first ones.
    expect(plansNeeded(gaming, gchoice({ frame: "wide", bg: "black" }), {})).toEqual(expect.arrayContaining(["frame:wide", "frame:wide~blur"]));
    expect(plansNeeded(gaming, gchoice({ frame: "centered", bg: "blur" }), {})).toEqual(expect.arrayContaining(["frame:centered~blur", "frame:centered"]));
  });

  it("keeps the gaming title box in the preview, with the words and emoji the engine made of the hook, and the captions' look is the gaming one", () => {
    const withTitle = { ...look, gaming_title: { text: "Speed screams at the ending", emoji: "crying" } };
    const { clip } = previewClip(withTitle, gaming, gchoice({ capLook: "clean" }), openings);
    expect(clip.recipe?.title).toEqual({ mode: "bar", text: "Speed screams at the ending", emoji: "crying" });
    expect(clip.captions.style).toBe("gaming_plain");
    expect(previewClip(withTitle, gaming, gchoice({ headline: "off" }), openings).clip.recipe?.title).toEqual({ mode: "off" });
    expect(previewClip(withTitle, gaming, gchoice({}), openings).clip.captions.style).toBe("gaming");
    // A title look of a reel keeps the same words and emoji.
    expect(previewClip(withTitle, gaming, gchoice({ headline: "yellow" }), openings).clip.recipe?.title).toEqual({ mode: "bar", look: "yellow_box", text: "Speed screams at the ending", emoji: "crying" });
    // A clip whose title the box cannot draw (the engine says so) has no title bar, whichever look is chosen.
    const untitled = { ...look, gaming_title: { text: null, emoji: null, off: true } };
    expect(previewClip(untitled, gaming, gchoice({}), openings).clip.recipe?.title).toEqual({ mode: "off" });
    expect(previewClip(untitled, gaming, gchoice({ headline: "yellow" }), openings).clip.recipe?.title).toEqual({ mode: "off" });
  });

  it("switches off the frames with the face in them for a clip the engine could not plan them for, and does so for gaming only", () => {
    const noCamera = { unplanned: { "frame:split": "There is no streamer camera in this clip.", "frame:pip": "There is no streamer camera in this clip." } };
    expect(unavailableFor(gaming, noCamera).map((entry) => [entry.group, entry.option])).toEqual([["frame", "split"], ["frame", "pip"]]);
    expect(unavailableFor(gaming, noCamera)[0]!.reason).toMatch(/no streamer camera/);
    expect(unavailableFor(catalog, noCamera)).toEqual([]);
  });

  it("knows the choice of a gaming clip made before the studio: face on top, no captions, a title box", () => {
    const clip = { ...look.clip, recipe: { name: "gaming_seam", captions: { off: true }, title: { mode: "bar" } }, captions: { style: "gaming", keywords: [] }, effects: [], parts: look.clip.parts.map((part) => ({ ...part, layout: "facecam_above_gameplay" })) } as unknown as typeof look.clip;
    expect(choiceOfClip(gaming, clip, openings)).toMatchObject({ frame: "split", capLook: "none", headline: "on" });
  });

  it("reads a gaming clip all on the blur layout as the whole picture on a blurred background, and one all on the dark layout as the wide clip, never as the camera frame", () => {
    const on = (layout: string) => ({ ...look.clip, recipe: { name: "gaming_nocam", captions: { off: true }, title: { mode: "bar" } }, captions: { style: "gaming", keywords: [] }, effects: [], parts: look.clip.parts.map((part) => ({ ...part, layout })) }) as unknown as typeof look.clip;
    expect(choiceOfClip(gaming, on("full_frame_on_blur"), openings)).toMatchObject({ frame: "centered", bg: "blur" });
    expect(choiceOfClip(gaming, on("full_frame_on_dark"), openings)).toMatchObject({ frame: "wide", bg: "black" });
  });
});

describe("the looks that cut the speaker out", () => {
  it("makes a clip whose words go behind the speaker, with a line round them, in the head window on the drawn head", () => {
    const behind = previewClip(look, catalog, choiceWith({ frame: "close", capLook: "giantcaps", capPos: "behind", cutout: "outlinedim" }), openings).clip;
    expect(behind.recipe?.captions?.place).toBe("behind");
    expect(behind.recipe?.cutout).toEqual({ outline: "#ffffff", dim: 0.45 });
    expect(previewClip(look, catalog, choiceWith({}), openings).clip.recipe?.cutout).toBeUndefined();
    // The head window is its own plan, narrower than the frame; its background is a picture of the app's own, named until the screen has its file.
    const head = choiceWith({ frame: "head", bg: "head", capLook: "tinyword", capPos: "below" });
    const made = previewClip(look, catalog, head, openings);
    expect(made.key).toBe("frame:head");
    expect(made.clip.layout_settings.speaker_focus?.placement?.picture).toMatchObject({ x: 114, width: 852 });
    expect(backgroundOf(catalog, head)).toEqual({ kind: "image", file: `${ART}head` });
    // Picking either brings the other along, as the engine says.
    expect(pickedWith(catalog.picks, "bg", "head")).toMatchObject({ frame: "head", size: "9:16" });
    expect(pickedWith(catalog.picks, "frame", "head")).toMatchObject({ bg: "head" });
  });

  it("says in plain words what the moving preview cannot show, and when the speaker could not be cut out", () => {
    expect(cutoutNotes(catalog, choiceWith({}), undefined)).toEqual([]);
    const both = choiceWith({ capLook: "giantcaps", capPos: "behind", cutout: "outline" });
    expect(cutoutNotes(catalog, both, undefined).map((entry) => entry.group)).toEqual(["capPos", "cutout"]);
    expect(cutoutNotes(catalog, both, 0.1)[0]!.note).toContain("moving preview");
    expect(cutoutNotes(catalog, both, 0.8).map((entry) => entry.note)).toEqual([
      "In most of this clip nobody could be cut out cleanly, so there the words sit clear of the face instead of behind the speaker.",
      "In most of this clip nobody could be cut out cleanly, so there the picture stays as filmed.",
    ]);
    // With the captions off there are no words to put behind anyone.
    expect(cutoutNotes(catalog, choiceWith({ capLook: "none", capPos: "behind" }), undefined)).toEqual([]);
  });

  it("tells under the moving preview that it cannot cut the speaker out, for a look that does, and says nothing for any other", () => {
    expect(previewCutoutNote(catalog, choiceWith({}))).toBeNull();
    expect(previewCutoutNote(catalog, choiceWith({ capLook: "none", capPos: "behind" }))).toBeNull();
    expect(previewCutoutNote(catalog, choiceWith({ capLook: "giantcaps", capPos: "behind" }))).toContain("moving preview cannot");
    expect(previewCutoutNote(catalog, choiceWith({ cutout: "outline" }))).toContain("cuts the speaker out");
  });
});

describe("the part on at a moment of the clip", () => {
  // Parts in the video's order, not the source's.
  const kept = [{ start: 20, end: 25 }, { start: 5, end: 8 }];
  it("is the one that starts there, at a join", () => {
    expect(studio.spanAt(kept, 0)).toEqual({ index: 0, source: 20 });
    expect(studio.spanAt(kept, 4)).toEqual({ index: 0, source: 24 });
    expect(studio.spanAt(kept, 5)).toEqual({ index: 1, source: 5 });
    expect(studio.spanAt(kept, 5 - 1e-9)).toEqual({ index: 1, source: 5 });
    expect(studio.spanAt(kept, 99)).toEqual({ index: 1, source: 8 });
  });
});
