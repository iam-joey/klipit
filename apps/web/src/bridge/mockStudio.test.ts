import { describe, expect, it } from "vitest";
import { createMockBridge } from "./mock";
import type { StyleChoice, StyleGroupId } from "./types";

const bridge = () => createMockBridge("cards", { fast: true, freeze: true });

/** The podcast defaults of the list as a style choice. */
async function defaults(b = bridge()): Promise<StyleChoice> {
  const catalog = await b.styleCatalog();
  const numbers = Object.fromEntries(catalog.sections.flatMap((s) => s.numbers ?? []).map((n) => [n.id, n.default]));
  return { ...catalog.defaults.podcast, musicVolume: numbers.volume, musicPeak: numbers.peak, musicRise: numbers.rise, handle: null, subLine: null, name: null, pollQuestion: null, pollA: null, pollB: null, commentText: null } as StyleChoice;
}

describe("the Style Studio list", () => {
  it("has the six sections, a choice in every group for each kind of video and both kinds open", async () => {
    const catalog = await bridge().styleCatalog();
    expect(catalog.sections.filter((s) => s.offered).map((s) => s.title)).toEqual(["Frame", "Captions", "Title", "Background and colour", "Music", "Start, ending and logo"]);
    expect(catalog.sections.filter((s) => !s.offered).map((s) => s.title)).toEqual(["Templates", "Moves"]);
    const groups = catalog.sections.flatMap((s) => s.groups);
    for (const kind of ["podcast", "gaming"] as const) {
      for (const group of groups) {
        const option = group.options.find((o) => o.id === catalog.defaults[kind][group.id as StyleGroupId]);
        expect(option?.applies, `${kind} ${group.id}`).toContain(kind);
      }
    }
    expect(catalog.kinds.filter((k) => k.enabled).map((k) => k.id)).toEqual(["podcast", "gaming"]);
    expect(groups.every((g) => g.options.every((o) => (o.status === "ready") === (o.maps_to !== undefined)))).toBe(true);
    expect(catalog.styles.find((s) => s.id === "punch")?.status).toBe("ready");
    expect(catalog.styles.find((s) => s.id === "dark")?.status).toBe("ready");
    expect(catalog.styles.find((s) => s.id === "news")?.status).toBe("ready");
    // A style is ready when every option in it is: the wide one on a blurred background with padding is, since padding was built.
    expect(catalog.styles.find((s) => s.id === "blur")?.status).toBe("ready");
  });
});

describe("applying a style choice", () => {
  it("makes one clip, or all of them, again as a restyle job", async () => {
    const b = bridge();
    const choice = await defaults(b);
    const one = await b.applyStyle("youtube-startup", "clip-1", choice);
    const all = await b.applyStyleToAll("youtube-startup", choice);
    expect(one.kind).toBe("restyle");
    expect(all.kind).toBe("restyle");
  });

  it("is refused in plain words before anything is made when an option is not built yet", async () => {
    const b = bridge();
    // Whichever option of the list is still to be built (the list moves as options are switched on).
    const waiting = (await b.styleCatalog()).sections.flatMap((s) => s.groups).flatMap((g) => g.options.filter((o) => o.status === "to_build" && o.applies.includes("podcast")).map((o) => ({ g, o })))[0];
    // With every option built there is nothing to wait for: a choice that is not in the list is refused the same way.
    const choice = waiting ? { ...(await defaults(b)), [waiting.g.id]: waiting.o.id } : { ...(await defaults(b)), bg: "comic" };
    await expect(b.applyStyle("youtube-startup", "clip-1", choice)).rejects.toMatchObject({ code: "bad_input", message: waiting ? expect.stringContaining(`Not ready yet: ${waiting.g.label} “${waiting.o.label}”`) : expect.stringContaining("is not one of the choices") });
    await expect(b.applyStyleToAll("youtube-startup", choice)).rejects.toMatchObject({ code: "bad_input" });
    await expect(b.saveMyStyle(choice)).rejects.toMatchObject({ code: "bad_input" });
    await expect(b.applyStyleToAll("youtube-startup", { ...(await defaults(b)), ending: "handle" })).rejects.toMatchObject({ message: expect.stringContaining("needs your handle") });
    await expect(b.applyStyleToAll("youtube-startup", { ...(await defaults(b)), headline: "sub" })).rejects.toMatchObject({ message: expect.stringContaining("needs the second line") });
  });
});

describe("what the mock says of a choice, as the engine does", () => {
  it("switches a card off while padding or a background is chosen, and brings along what a card needs", async () => {
    const b = bridge();
    const padded = { ...(await defaults(b)), pad: "p" };
    const blocked = await b.styleBlocked(padded);
    expect(blocked.filter((entry) => entry.group === "template").map((entry) => entry.option).sort()).toEqual(["news", "xdark", "xlight"]);
    expect(blocked.find((entry) => entry.option === "news")?.reason).toContain("page of its own");
    expect((await b.styleBlocked({ ...(await defaults(b)), bg: "blur" })).some((entry) => entry.option === "news")).toBe(true);
    expect((await b.styleCatalog()).picks.find((pick) => pick.group === "template" && pick.option === "news")?.set).toEqual({ frame: "centered", frame2: "whole", frame3: "whole", frame4: "whole", size: "9:16", capPos: "below" });
    // Nothing is blocked on the usual choice but what the frame and the size make impossible.
    expect(await b.styleBlocked(await defaults(b))).toEqual([]);
  });
});

describe("the looks that cut the speaker out", () => {
  it("switches off what does not go with them, in the engine's words", async () => {
    const b = bridge();
    const usual = await defaults(b);
    // The drawn head is for its own frame: with it chosen, every other frame is switched off; and a card shows the picture as filmed.
    const head = { ...usual, frame: "head", bg: "head" };
    expect((await b.styleBlocked(head)).find((entry) => entry.group === "frame" && entry.option === "solo")?.reason).toBe("The line-drawn head is made for the Head window frame.");
    const lined = { ...usual, cutout: "outline" };
    expect((await b.styleBlocked(lined)).find((entry) => entry.group === "template" && entry.option === "xlight")?.reason).toBe("A post card or news card shows the picture as filmed.");
    expect((await b.styleBlocked(lined)).find((entry) => entry.group === "pad" && entry.option === "r")?.reason).toBe("A line round the speaker needs a picture with square corners.");
    // Words behind the speaker need one picture: the frames that cut a shot into several are switched off.
    const behind = { ...usual, capLook: "giantcaps", capPos: "behind" };
    expect((await b.styleBlocked(behind)).filter((entry) => entry.reason === "Words behind the speaker need one picture.").map((entry) => `${entry.group}:${entry.option}`).sort()).toEqual(["frame2:pip", "frame2:stacked", "frame3:stacked", "frame4:grid"]);
    // (A card brings the captions under its picture along, so it is not switched off: picking it moves the words.)
    // Nothing of the usual choice is switched off by them.
    expect((await b.styleBlocked(usual)).filter((entry) => ["cutout", "bg"].includes(entry.group) && entry.option !== "head")).toEqual([]);
  });
});

describe("my style", () => {
  it("is saved, read back and forgotten", async () => {
    const b = bridge();
    expect(await b.myStyle()).toBeNull();
    const mine = { ...(await defaults(b)), look: "warm" };
    expect(await b.saveMyStyle(mine)).toEqual(mine);
    expect(await b.myStyle()).toEqual(mine);
    await b.clearMyStyle();
    expect(await b.myStyle()).toBeNull();
  });
});
