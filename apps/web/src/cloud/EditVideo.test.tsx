import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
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
/** For what is waited for, on a busy machine. */
const LONG = { timeout: 10_000 };
const video = (name: string) => new File([new Uint8Array(3000)], name, { type: "video/mp4" });
const mode = async () => userEvent.click(await screen.findByRole("button", { name: "Edit my video" }));

describe("Edit my video on the Cloud website", { timeout: 60_000 }, () => {
  it("uploads a file, takes the two choices, shows the progress and gives the video to edit or download", async () => {
    const { mock, pass } = stopped();
    const { services } = await open({ mock });
    const made = vi.spyOn(services.api, "createJob");
    await mode();
    screen.getByText("Your 100 credits are enough for about 8 minutes of “Edit my video”.");
    expect(screen.queryByLabelText("YouTube link")).toBeNull();
    expect(screen.queryByRole("group", { name: "Clips, at most" })).toBeNull();
    screen.getByText("Drop your video here");
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByText("Uploaded", undefined, LONG);
    await userEvent.click(screen.getByRole("button", { name: "Strong" }));
    await userEvent.click(screen.getByRole("button", { name: "Wide (16:9)" }));
    const submit = screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false), LONG);
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0]).toMatchObject({ kind: "edit_full", autoEdit: { strength: "strong", format: "16:9" }, source: { type: "upload" }, options: { maxClips: 1 } });

    // Out of the line, and working.
    await screen.findByRole("heading", { name: /in line/ }, LONG);
    pass(1500);
    await screen.findByRole("heading", { name: "Editing your video" }, LONG);
    screen.getByText("Cut the talk");
    screen.getByText("Make the video");
    pass(60_000);
    await screen.findByRole("heading", { name: "Your video", level: 2 }, LONG);
    expect(screen.getByRole("link", { name: "Download" })).toBeTruthy();
    await userEvent.click(screen.getByRole("link", { name: "Open in editor" }));
    await screen.findByRole("heading", { name: "Edit clip 1" }, LONG);
  });

  it("offers motion graphics, on until they are turned off", async () => {
    const { services } = await open();
    const made = vi.spyOn(services.api, "createJob");
    await mode();
    const group = within(await screen.findByRole("group", { name: "Motion graphics" }));
    expect(group.getByRole("button", { name: "On" }).getAttribute("aria-pressed")).toBe("true");
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByText("Uploaded");
    const submit = screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    await userEvent.click(group.getByRole("button", { name: "Off" }));
    await waitFor(() => expect(submit.disabled).toBe(false));
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0].autoEdit).toEqual({ strength: "normal", format: "9:16", motion: false });
  });

  it("does not offer motion graphics while they are off", async () => {
    const { services } = await open({ mock: createMockCloud({ motion: false }) });
    const made = vi.spyOn(services.api, "createJob");
    await mode();
    expect(screen.queryByRole("group", { name: "Motion graphics" })).toBeNull();
    await userEvent.upload(screen.getByLabelText("Video file"), video("talk.mp4"));
    await screen.findByText("Uploaded");
    const submit = screen.getByRole("button", { name: "Edit video" }) as HTMLButtonElement;
    await waitFor(() => expect(submit.disabled).toBe(false));
    await userEvent.click(submit);
    expect(made.mock.calls[0]![0].autoEdit).toEqual({ strength: "normal", format: "9:16" });
  });

  it("says why a recording cannot be edited", async () => {
    await open();
    await mode();
    await userEvent.upload(screen.getByLabelText("Video file"), video("long.mp4"));
    expect((await screen.findByRole("alert", undefined, LONG)).textContent).toContain("over 15 minutes");
  });

  it("is not offered while editing is off", async () => {
    const mock = createMockCloud({ editable: false });
    await renderCloud("/", { signedIn: true, mock, editor: { storage: storage() } });
    await screen.findByLabelText("YouTube link");
    expect(screen.queryByRole("button", { name: "Edit my video" })).toBeNull();
    expect(screen.queryByText(/are enough for/)).toBeNull();
  });
});
