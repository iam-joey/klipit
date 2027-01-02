import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { readJob, type Job, type JobSummary } from "../bridge/cloudApi";
import { renderCloud } from "./testing";

const EXPORT: Job = { kind: "clips", exported: true, status: "running", queuePosition: null, etaSeconds: 30, steps: [{ name: "render", state: "running" }, { name: "finish", state: "waiting" }], clips: [], editable: false, error: null, title: "talk.mp4" };

describe("the page of an exported edit", () => {
  it("says a video is being exported, not that clips are being made", async () => {
    const { services } = await renderCloud("/jobs/exp", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue(EXPORT);
    await screen.findByRole("heading", { name: "Exporting your video" });
    screen.getByText("Make the video");
    expect(screen.queryByText("Pick the best moments")).toBeNull();
  });

  it("is listed among the videos as an export", async () => {
    const { services } = await renderCloud("/", { signedIn: true });
    const listed: JobSummary[] = [{ jobId: "exp", kind: "clips", exported: true, status: "done", title: "talk.mp4", createdAt: null }];
    vi.spyOn(services.api, "jobs").mockResolvedValue(listed);
    await screen.findByText("Exported edit");
  });
});

describe("the page of a recording that was edited only as far as it has a picture", () => {
  const done = { ...EXPORT, kind: "edit_full", exported: false, status: "done", steps: [], clips: [{ n: 1, title: "talk", seconds: 4, previewUrl: "/v.mp4", downloadUrl: "/v.mp4", thumbnailUrl: null }] };

  it.each([
    [{ kept: 5, of: 60 }, "Your recording had picture for only 0:05 of 1:00, so we edited those 5 seconds. You paid for them, plus at least what turning the whole recording into text cost."],
    [{ kept: 1.1, of: 900 }, "Your recording had picture for only 0:01 of 15:00, so we edited that 1 second. You paid for it, plus at least what turning the whole recording into text cost."],
    [{ kept: 451, of: 900 }, "Your recording had picture for only 7:31 of 15:00, so we edited that part. You paid for it, plus at least what turning the whole recording into text cost."],
  ])("says so: %o", async (cutShort, said) => {
    const { services } = await renderCloud("/jobs/cut", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue(readJob({ ...done, cutShort }));
    await screen.findByText(said, undefined, { timeout: 3000 });
  });

  it("says when b-roll was asked for and none is in the video", async () => {
    const { services } = await renderCloud("/jobs/bare", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue(readJob({ ...done, noBroll: true }));
    await screen.findByText("We couldn't find B-roll that matched, so none was added. You weren't charged for it.", undefined, { timeout: 3000 });
  });

  it("says nothing of it otherwise", async () => {
    const { services } = await renderCloud("/jobs/whole", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue(readJob(done));
    await screen.findByRole("heading", { name: "Your video" }, { timeout: 3000 });
    expect(screen.queryByText(/had picture for only/)).toBeNull();
    expect(screen.queryByText(/find B-roll/)).toBeNull();
  });
});

describe("the page of a video being made into clips", () => {
  const clip = (n: number, reason?: string) => ({ n, title: `Moment ${n}`, seconds: 32, previewUrl: `/${n}.mp4`, downloadUrl: `/${n}.mp4?download=1`, thumbnailUrl: null, ...(reason && { reason }) });
  const making: Job = { ...EXPORT, exported: false, steps: [{ name: "fetch", state: "done" }, { name: "pick", state: "running" }, { name: "render", state: "running" }], title: "A talk" };

  it("says what is happening, then hands over the first clip while the rest are made", async () => {
    const { services } = await renderCloud("/jobs/early", { signedIn: true });
    const job = vi.spyOn(services.api, "job").mockResolvedValue(making);
    await screen.findByText(/Looking for the best moments\. Your first clip shows here/);
    job.mockResolvedValue(readJob({ ...making, clips: [clip(1, "Opens on a surprise.")] }));
    await screen.findByText("Your first clip is ready.");
    screen.getByRole("heading", { name: "1 clip so far" });
    expect(screen.queryByRole("list", { name: "Steps" })).toBeNull();
    expect(screen.getByText("0:32").parentElement!.textContent).toBe("0:32 · Opens on a surprise.");
    screen.getByRole("link", { name: "Download" });
    expect(screen.queryByRole("button", { name: "Download all" })).toBeNull();
  });

  it("saves every clip at one press", async () => {
    const { services } = await renderCloud("/jobs/done", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue({ ...making, status: "done", steps: [], clips: [clip(1), clip(2)] });
    const saved: string[] = [];
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      saved.push(this.getAttribute("href")!);
    });
    await userEvent.click(await screen.findByRole("button", { name: "Download all" }));
    await waitFor(() => expect(saved).toEqual(["/1.mp4?download=1", "/2.mp4?download=1"]));
    screen.getByText(/allow it to save several files/);
    click.mockRestore();
  });

  it("offers the file instead of a video YouTube would not give", async () => {
    const { services } = await renderCloud("/jobs/gone", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue({ ...making, status: "failed", steps: [], error: { code: "private", message: "That video is private.", fix: "Upload the file instead." } });
    await screen.findByRole("link", { name: "Upload the video file" });
    screen.getByText("That video is private.");
  });

  it("does not ask for another video when the fault was ours", async () => {
    const { services } = await renderCloud("/jobs/ours", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue({ ...making, status: "failed", steps: [], error: { code: "our_fault", message: "Something went wrong on our side.", fix: "You were not charged. Try it again." } });
    await screen.findByRole("link", { name: "Try again" });
    screen.getByText("You were not charged. Try it again.");
  });
});
