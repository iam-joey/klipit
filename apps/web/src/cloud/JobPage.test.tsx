import { screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Job, JobSummary } from "../bridge/cloudApi";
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
