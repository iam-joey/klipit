import { screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { readJob, type Job, type JobSummary } from "../bridge/cloudApi";
import { renderCloud } from "./testing";

const EXPORT: Job = { kind: "clips", exported: true, status: "running", queuePosition: null, etaSeconds: 30, steps: [{ name: "render", state: "running" }, { name: "finish", state: "waiting" }], clips: [], editable: false, error: null, title: "talk.mp4" };

describe("the page of an exported edit", () => {
  it("says a video is being exported, not that clips are being made", async () => {
    const { services } = await renderCloud("/jobs/exp", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue(EXPORT);
    await screen.findByRole("heading", { name: "Exporting your video" }, { timeout: 3000 });
    screen.getByText("Make the video");
    expect(screen.queryByText("Pick the best moments")).toBeNull();
  });

  it("is listed among the videos as an export", async () => {
    const { services } = await renderCloud("/", { signedIn: true });
    const listed: JobSummary[] = [{ jobId: "exp", kind: "clips", exported: true, status: "done", title: "talk.mp4", createdAt: null }];
    vi.spyOn(services.api, "jobs").mockResolvedValue(listed);
    await screen.findByText("Exported edit", undefined, { timeout: 3000 });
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

  it("says nothing of it otherwise", async () => {
    const { services } = await renderCloud("/jobs/whole", { signedIn: true });
    vi.spyOn(services.api, "job").mockResolvedValue(readJob(done));
    await screen.findByRole("heading", { name: "Your video" }, { timeout: 3000 });
    expect(screen.queryByText(/had picture for only/)).toBeNull();
  });
});
