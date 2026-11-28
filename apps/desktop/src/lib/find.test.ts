import { describe, expect, it } from "vitest";
import { buildOptions, emptyForm, findAgainWith, languageChoices, rememberFind } from "./find";

describe("the Find clips form", () => {
  it("needs a link or file", () => {
    expect(buildOptions(emptyForm())).toMatchObject({ problem: { message: "There is no video link yet." } });
  });

  it("sends plain defaults for an untouched form", () => {
    const built = buildOptions({ ...emptyForm(true, 0.5), input: "  https://youtu.be/a " });
    expect(built).toEqual({ options: { input: "https://youtu.be/a", content_type: "podcast", count: "auto", length: null, lengths: "both", edit_style: "mix", from: null, to: null, instruction: null, layout: null, style: null, cleanup: "auto", sounds_on: true, sounds_volume: 0.5, swears: "show", language: null } });
    expect(buildOptions({ ...emptyForm(), swears: "star_bleep", input: "x" })).toMatchObject({ options: { swears: "star_bleep" } });
  });

  it("leaves the language to be found from the sound unless one is chosen", () => {
    expect(emptyForm().language).toBe("");
    expect(buildOptions({ ...emptyForm(), input: "x" })).toMatchObject({ options: { language: null } });
    expect(buildOptions({ ...emptyForm(), input: "x", language: "hi" })).toMatchObject({ options: { language: "hi" } });
    expect(buildOptions({ ...emptyForm(), input: "x", language: "en" })).toMatchObject({ options: { language: "en" } });
    expect(languageChoices.map((choice) => choice.label)).toEqual(["Auto", "English", "Hindi / Hinglish"]);
  });

  it("sends the person's own subtitle file only when one is chosen, and refuses a file that is not .srt or .vtt", () => {
    expect(emptyForm().subtitles).toBe("");
    expect(buildOptions({ ...emptyForm(), input: "x" })).not.toHaveProperty("options.subtitles");
    expect(buildOptions({ ...emptyForm(), input: "x", subtitles: " /Users/me/talk.SRT " })).toMatchObject({ options: { subtitles: "/Users/me/talk.SRT" } });
    expect(buildOptions({ ...emptyForm(), input: "x", subtitles: "/Users/me/talk.vtt" })).toMatchObject({ options: { subtitles: "/Users/me/talk.vtt" } });
    expect(buildOptions({ ...emptyForm(), input: "x", subtitles: "/Users/me/talk.txt" })).toMatchObject({ problem: { message: "That file is not a subtitle file." } });
  });

  it("refuses a part of the video that ends before it starts, and a longest clip shorter than the shortest", () => {
    expect(buildOptions({ ...emptyForm(), input: "x", from: "5:00", to: "1:00" })).toHaveProperty("problem");
    expect(buildOptions({ ...emptyForm(), input: "x", minLength: "40", maxLength: "30" })).toHaveProperty("problem");
  });

  it("starts again with the same choices and another video", () => {
    const built = buildOptions({ ...emptyForm(), input: "https://youtu.be/a", contentType: "gaming", count: "5" });
    if ("options" in built) rememberFind(built.options);
    expect(findAgainWith("/Users/you/a.mp4")).toMatchObject({ input: "/Users/you/a.mp4", content_type: "gaming", count: "5" });
  });
});
