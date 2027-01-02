import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { CloudError } from "../bridge/cloudApi";
import { createMockCloud } from "../bridge/cloudMock";
import { renderCloud } from "./testing";

const storage = () => {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) };
};
const open = (more: Parameters<typeof renderCloud>[1] = {}) => renderCloud("/", { signedIn: true, queueMs: 100, stepMs: 60, partSize: 1000, editor: { storage: storage() }, ...more });
/** A mock whose jobs move only when the test moves its clock, so that a busy machine cannot miss a state. */
function stopped() {
  let at = Date.now();
  return { mock: createMockCloud({ queueMs: 1000, stepMs: 1000, partSize: 1000, now: () => at }), pass: (ms: number) => void (at += ms) };
}
const video = (name: string) => new File([new Uint8Array(3000)], name, { type: "video/mp4", lastModified: 1 });
/** Home is up, with the upload box offering to edit. */
const ready = async () => screen.findByText(/You get one finished video/);

describe("Edit my video on the Cloud website", () => {
  it("uploads a file, takes the two choices, shows the progress and gives the video to edit or download", async () => {
    const { mock, pass } = stopped();
    const { services } = await open({ mock });
    const made = vi.spyOn(services.api, "createJob");
    await ready();
    await screen.findByText("Your 100 credits are enough for about 8 minutes of “Edit my video”.");
    screen.getByText("Drop your video here");
    // The link box is there too, and nothing of a clips job is asked of an upload.
    screen.getByLabelText("YouTube link");
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByText("Uploaded");
    expect(screen.queryByRole("group", { name: "Clips, at most" })).toBeNull();
    expect(screen.getByRole("button", { name: "Edit my video" }).getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(screen.getByRole("button", { name: "Strong" }));
    await userEvent.click(screen.getByRole("button", { name: "Wide (16:9)" }));
    screen.getByText(/wide is for YouTube/);
    const submit = screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0]).toMatchObject({ kind: "edit_full", autoEdit: { strength: "strong", format: "16:9" }, source: { type: "upload" }, options: { maxClips: 1 } });

    // Out of the line, and working.
    await screen.findByRole("heading", { name: /in line/ });
    pass(1500);
    await screen.findByRole("heading", { name: "Editing your video" });
    screen.getByText("Cut filler words and pauses");
    screen.getByText("Make the video");
    pass(60_000);
    await screen.findByRole("heading", { name: "Your video", level: 2 });
    // A wide video is given a wide box, once it says it is one.
    const player = await screen.findByLabelText(/^Preview of /) as HTMLVideoElement;
    expect(player.closest(".clip-card")!.classList.contains("wide")).toBe(false);
    Object.defineProperty(player, "videoWidth", { value: 1920 });
    Object.defineProperty(player, "videoHeight", { value: 1080 });
    fireEvent.loadedMetadata(player);
    expect(player.closest(".clip-card")!.classList.contains("wide")).toBe(true);
    expect(screen.getByRole("link", { name: "Download" })).toBeTruthy();
    // What was taken out is said above the video, with the way to check it.
    await screen.findByText("Removed 1 long pause. Saved 0:01.");
    expect(screen.getByRole("link", { name: "Check the cuts" }).getAttribute("href")).toMatch(/\/edit\/.+\/1\?view=cuts$/);
    await userEvent.click(screen.getByRole("link", { name: "Open in editor" }));
    await screen.findByRole("heading", { name: "Edit clip 1" });
  });

  it("offers motion graphics, off until they are turned on", async () => {
    const { services } = await open();
    const made = vi.spyOn(services.api, "createJob");
    await ready();
    const group = within(await screen.findByRole("group", { name: "Motion graphics" }));
    expect(group.getByRole("button", { name: "Off" }).getAttribute("aria-pressed")).toBe("true");
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByText("Uploaded");
    const submit = screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    screen.getByText(/long pauses\. You get/);
    await userEvent.click(group.getByRole("button", { name: "On" }));
    screen.getByText(/long pauses and add motion graphics\./);
    await waitFor(() => expect(submit.disabled).toBe(false));
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0].autoEdit).toEqual({ strength: "normal", format: "9:16", motion: true });
  });

  it("does not offer motion graphics while they are off", async () => {
    const { services } = await open({ mock: createMockCloud({ motion: false }) });
    const made = vi.spyOn(services.api, "createJob");
    await ready();
    expect(screen.queryByRole("group", { name: "Motion graphics" })).toBeNull();
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByText("Uploaded");
    const submit = screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0].autoEdit).toEqual({ strength: "normal", format: "9:16" });
  });

  it("offers b-roll where it is on, off until it is turned on, and counts it in the price", async () => {
    const { services } = await open({ mock: createMockCloud({ broll: true }) });
    const made = vi.spyOn(services.api, "createJob");
    const priced = vi.spyOn(services.api, "estimate");
    await ready();
    const group = within(await screen.findByRole("group", { name: "B-roll" }));
    expect(group.getByRole("button", { name: "Off" }).getAttribute("aria-pressed")).toBe("true");
    const submit = await uploaded();
    const price = () => document.querySelector(".price")?.textContent ?? "";
    await waitFor(() => expect(price()).toMatch(/credits/));
    const without = Number(/^(\d+) credits/.exec(price())![1]);
    await userEvent.click(group.getByRole("button", { name: "On" }));
    // Only what is switched on is named: motion graphics are offered, and off.
    screen.getByText(/long pauses and add b-roll\./);
    await waitFor(() => expect(price()).toMatch(new RegExp(`^${without + 12} credits`)));
    expect(priced.mock.lastCall![0].autoEdit).toMatchObject({ broll: true });
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0].autoEdit).toEqual({ strength: "normal", format: "9:16", motion: false, broll: true });
    await screen.findByText("Add b-roll");
  });

  it("does not offer b-roll while it is off", async () => {
    const { services } = await open();
    const made = vi.spyOn(services.api, "createJob");
    await ready();
    const submit = await uploaded();
    expect(screen.queryByRole("group", { name: "B-roll" })).toBeNull();
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0].autoEdit).not.toHaveProperty("broll");
  });

  /** The upload box with a file in it, ready to start. */
  const uploaded = async () => {
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByText("Uploaded");
    const submit = screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    return submit;
  };

  it("offers two styles where the clean look is on, the simple one to begin with", async () => {
    const { services } = await open({ mock: createMockCloud({ clean: true }) });
    const made = vi.spyOn(services.api, "createJob");
    await ready();
    const simple = screen.getByRole("radio", { name: "Simple (captions + zooms)" }) as HTMLInputElement;
    expect(simple.checked).toBe(true);
    // The simple look has no motion graphics to choose.
    expect(screen.queryByRole("group", { name: "Motion graphics" })).toBeNull();
    await userEvent.click(await uploaded());
    expect(made.mock.calls[0]![0].autoEdit).toEqual({ strength: "normal", format: "9:16", motion: false, style: "clean" });
  });

  it("sends no style for the plain one", async () => {
    const { services } = await open({ mock: createMockCloud({ clean: true }) });
    const made = vi.spyOn(services.api, "createJob");
    await ready();
    const submit = await uploaded();
    await userEvent.click(screen.getByRole("radio", { name: "Plain (captions only)" }));
    screen.getByRole("group", { name: "Motion graphics" });
    await waitFor(() => expect(submit.disabled).toBe(false));
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0].autoEdit).toEqual({ strength: "normal", format: "9:16", motion: false });
  });

  it("offers no style while the clean look is off", async () => {
    await open();
    await ready();
    expect(screen.queryByRole("group", { name: "Style" })).toBeNull();
    expect(screen.queryByRole("radio")).toBeNull();
  });

  it("says why a recording cannot be edited, and offers clips from it instead", async () => {
    await open();
    await ready();
    // The two limits are said before anything is uploaded.
    expect(screen.getByText(/Up to 15 minutes of recording, and at most 10 minutes once it is cut/)).toBeTruthy();
    await userEvent.upload(screen.getByLabelText("Video file"), video("long.mp4"));
    expect((await screen.findByRole("alert")).textContent).toContain("over 15 minutes");
    await userEvent.click(screen.getByRole("button", { name: "Make clips from it instead" }));
    // The box says what it will make now.
    screen.getByText("We pick the best moments and make short clips from it.");
    expect(screen.queryByText(/You get one finished video/)).toBeNull();
    const submit = screen.getByRole("button", { name: "Make clips" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    expect(screen.queryByRole("alert")).toBeNull();
    // Without the file it offers to edit again.
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await ready();
  });

  it("is not offered while editing is off", async () => {
    const mock = createMockCloud({ editable: false });
    await renderCloud("/", { signedIn: true, mock, editor: { storage: storage() } });
    await screen.findByLabelText("YouTube link");
    await screen.findByText("We pick the best moments and make short clips from it.");
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByRole("group", { name: "Clips, at most" });
    expect(screen.queryByRole("button", { name: "Edit my video" })).toBeNull();
    expect(screen.queryByText(/are enough for/)).toBeNull();
  });
});

describe("Edit my video of several takes", () => {
  /** The names in the list, top to bottom. */
  const listed = () => within(screen.getByRole("list", { name: "Files to join, in order" })).getAllByRole("listitem").map((item) => item.querySelector(".upload-name")!.textContent!);
  const choose = (...names: string[]) => userEvent.upload(screen.getByLabelText("Video file"), names.map(video));
  const done = (count: number) => waitFor(() => expect(screen.getAllByText("Uploaded")).toHaveLength(count));
  const submit = () => screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;

  it("lists them in name order, lets them be rearranged and removed, and sends them in the order shown", async () => {
    const { services } = await open();
    const made = vi.spyOn(services.api, "createJob");
    const created = vi.spyOn(services.api, "createUpload");
    await ready();
    expect((screen.getByLabelText("Video file") as HTMLInputElement).multiple).toBe(true);
    await choose("take 10.mp4", "take 2.mp4", "take 1.mp4");
    expect(listed()).toEqual(["1. take 1.mp4", "2. take 2.mp4", "3. take 10.mp4"]);
    await done(3);
    expect(created.mock.calls.map(([file]) => [file.name, file.take])).toEqual([["take 1.mp4", true], ["take 2.mp4", true], ["take 10.mp4", true]]);
    // Several files are one video: there is nothing to choose but the editing.
    expect(screen.queryByRole("group", { name: "What to make" })).toBeNull();
    await screen.findByText(/3 files, 3:00 in all/);

    await userEvent.click(screen.getByRole("button", { name: "Move take 10.mp4 up" }));
    expect(listed()).toEqual(["1. take 1.mp4", "2. take 10.mp4", "3. take 2.mp4"]);
    // And by dragging the last to the top.
    const held = new Map<string, string>();
    const dataTransfer = { get types() { return [...held.keys()]; }, setData: (type: string, value: string) => void held.set(type, value), files: [] };
    const rows = within(screen.getByRole("list", { name: "Files to join, in order" })).getAllByRole("listitem");
    fireEvent.dragStart(rows[2], { dataTransfer });
    fireEvent.drop(rows[0], { dataTransfer });
    expect(listed()).toEqual(["1. take 2.mp4", "2. take 1.mp4", "3. take 10.mp4"]);

    // One added later goes last: the person's order is kept.
    await choose("intro.mp4", "take 1.mp4");
    expect(listed()).toEqual(["1. take 2.mp4", "2. take 1.mp4", "3. take 10.mp4", "4. intro.mp4"]);
    await done(4);
    await userEvent.click(screen.getByRole("button", { name: "Remove take 10.mp4" }));
    expect(listed()).toEqual(["1. take 2.mp4", "2. take 1.mp4", "3. intro.mp4"]);
    await waitFor(() => expect(submit().disabled).toBe(false));
    await userEvent.click(submit());
    const request = made.mock.calls[0]![0];
    expect(request).toMatchObject({ kind: "edit_full", options: { maxClips: 1 }, source: { type: "upload" } });
    expect((request.source as { keys: string[] }).keys.map((key) => key.split("/").pop())).toEqual(["take 2.mp4", "take 1.mp4", "intro.mp4"]);
  });

  it("has a file with no sound kept even when the other takes are added after its upload began", async () => {
    const { services } = await open();
    const created = vi.spyOn(services.api, "createUpload");
    await ready();
    await choose("b-roll.mp4");
    await waitFor(() => expect(created).toHaveBeenCalledTimes(1));
    await choose("talk.mp4");
    await done(2);
    // The first was alone when it began, and counts as a single file; it is kept all the same.
    expect(created.mock.calls.map(([file]) => [file.name, file.take, file.silentOk])).toEqual([["b-roll.mp4", undefined, true], ["talk.mp4", true, true]]);
  });

  it("goes on past a file that fails, which is retried by itself", async () => {
    const { services } = await open();
    const create = services.api.createUpload.bind(services.api);
    let failed = false;
    const created = vi.spyOn(services.api, "createUpload").mockImplementation((file) => {
      if (file.name === "take 2.mp4" && !failed) {
        failed = true;
        return Promise.reject(new CloudError(503, "service_down", "The service did not answer.", "Try again."));
      }
      return create(file);
    });
    await ready();
    await choose("take 1.mp4", "take 2.mp4", "take 3.mp4");
    await done(2);
    screen.getByText("Upload stopped");
    screen.getByText("Resume or remove the file that did not upload to see the price.");
    expect(submit().disabled).toBe(true);
    await userEvent.click(screen.getByRole("button", { name: "Resume take 2.mp4" }));
    await done(3);
    expect(created.mock.calls.map(([file]) => file.name)).toEqual(["take 1.mp4", "take 2.mp4", "take 3.mp4", "take 2.mp4"]);
    await waitFor(() => expect(submit().disabled).toBe(false));
  });

  it("takes up to 10, by choosing or dropping, and one alone is as before", async () => {
    await open();
    await ready();
    await choose("take 1.mp4");
    await done(1);
    expect(screen.queryByRole("list", { name: "Files to join, in order" })).toBeNull();
    screen.getByRole("group", { name: "What to make" });
    fireEvent.drop(screen.getByRole("region", { name: "Upload" }), { dataTransfer: { types: ["Files"], files: Array.from({ length: 11 }, (_, n) => video(`more ${n + 1}.mp4`)) } });
    await screen.findByText("Up to 10 files can be joined: 2 were left out.");
    expect(listed()).toHaveLength(10);
    expect(screen.queryByRole("button", { name: "Add another take" })).toBeNull();
  });

  it("takes one file only where nothing is edited", async () => {
    const { services } = await renderCloud("/", { signedIn: true, queueMs: 100, stepMs: 60, partSize: 1000 });
    const created = vi.spyOn(services.api, "createUpload");
    const input = (await screen.findByLabelText("Video file")) as HTMLInputElement;
    expect(input.multiple).toBe(false);
    fireEvent.drop(screen.getByText("Drop your video here"), { dataTransfer: { types: ["Files"], files: [video("one.mp4"), video("two.mp4")] } });
    await screen.findByText("one.mp4");
    expect(screen.queryByText("two.mp4")).toBeNull();
    // Nothing is joined there: a file with no sound is refused as it arrives.
    await waitFor(() => expect(created).toHaveBeenCalled());
    expect(created.mock.calls[0]![0]).not.toHaveProperty("silentOk");
  });
});
