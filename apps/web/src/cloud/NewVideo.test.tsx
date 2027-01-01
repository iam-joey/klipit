import { fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { CloudError } from "../bridge/cloudApi";
import { createMockCloud } from "../bridge/cloudMock";
import { renderCloud } from "./testing";
import { youtubeLink } from "./words";

const quick = { signedIn: true, queueMs: 300, stepMs: 150 };
const link = () => screen.findByLabelText("YouTube link");
const button = () => screen.getByRole("button", { name: "Make clips" }) as HTMLButtonElement;
const video = (name = "talk.mp4", type = "video/mp4") => new File([new Uint8Array(3000)], name, { type });

describe("a new video on the Cloud website", () => {
  it("knows a YouTube video link", () => {
    const video = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    for (const good of [`${video}&t=4`, "youtu.be/dQw4w9WgXcQ?si=x", "https://youtube.com/shorts/dQw4w9WgXcQ/", "https://www.youtube.com/live/dQw4w9WgXcQ?si=x", "http://m.youtube.com/watch?v=dQw4w9WgXcQ"]) expect(youtubeLink(good), good).toBe(video);
    for (const bad of [
      "",
      "hello",
      "https://vimeo.com/1",
      "https://youtube.com/",
      "https://youtube.com/@someone",
      "https://youtube.com/embed/dQw4w9WgXcQ",
      "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
      "https://youtu.be/short",
      "https://me@youtube.com/watch?v=dQw4w9WgXcQ",
      "https://evil.com/youtube.com/watch?v=dQw4w9WgXcQ",
    ])
      expect(youtubeLink(bad), bad).toBeNull();
  });

  it("prices a link, then shows the job to its end", async () => {
    // The job moves only when the clock is moved here: by the real one a busy machine could miss a state altogether.
    let at = Date.now();
    await renderCloud("/", { signedIn: true, mock: createMockCloud({ queueMs: 1000, stepMs: 1000, now: () => at }) });
    await userEvent.type(await link(), "https://youtu.be/abcdefghijk");
    expect(button().disabled).toBe(true);
    // Clips are charged by what they cost to make: the price shown is the most.
    await screen.findByText("Up to 12 credits");
    screen.getByText(/^usually less · ready in/);
    await waitFor(() => expect(button().disabled).toBe(false));
    await userEvent.click(button());
    await screen.findByText("You are 2nd in line");
    at += 1500;
    await screen.findByRole("heading", { name: "Making your clips" });
    at += 60_000;
    await screen.findByRole("heading", { name: "3 clips" });
    expect(screen.getAllByRole("link", { name: "Download" })).toHaveLength(3);
  });

  it("uploads a file and makes clips from it", async () => {
    await renderCloud("/", { ...quick, partSize: 1000 });
    await link();
    await userEvent.upload(screen.getByLabelText("Video file"), video());
    await screen.findByText("Uploaded");
    await screen.findByText("8 credits", { exact: false });
    await userEvent.click(button());
    await screen.findByRole("heading", { name: "talk.mp4" });
  });

  it("takes a dropped file, and says when it is not a video", async () => {
    await renderCloud("/", quick);
    await link();
    fireEvent.drop(screen.getByText("Drop your video here"), { dataTransfer: { files: [video("notes.txt", "text/plain")], types: ["Files"] } });
    expect((await screen.findByRole("alert")).textContent).toContain("not a video");
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await link();
  });

  it("will not start what the credits do not cover", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/long-video0");
    expect((await screen.findByRole("alert")).textContent).toContain("You need 500 credits for this video and have 100 credits.");
    expect(button().disabled).toBe(true);
  });

  it("shows why a video cannot be priced", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/private-vid");
    expect((await screen.findByRole("alert")).textContent).toContain("private");
  });

  it.each([
    ["private-vid", "That video is private.", true],
    ["age-limited", "That video is age-restricted.", true],
    ["live-stream", "That stream is still live.", false],
    ["missing-vid", "That video was not found.", false],
    ["hours-video", "That video is more than 4 hours long", false],
  ])("says what to do about a video it cannot take: %s", async (id, said, byFile) => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), `https://youtu.be/${id}`);
    expect((await screen.findByRole("alert")).textContent).toContain(said);
    // A button that cannot be pressed would only puzzle; a file of one's own is offered where that helps.
    expect(screen.queryByRole("button", { name: "Make clips" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Upload the video file" }) !== null).toBe(byFile);
  });

  it.each([
    ["https://youtube.com/@someone", "a channel or a playlist"],
    ["https://vimeo.com/123456", "Only YouTube links work here."],
    ["my video", "not a link to a YouTube video"],
  ])("says what is wrong with %s", async (given, said) => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), given);
    await screen.findByText(said, { exact: false });
  });

  it("puts what else there is in a small row, each only while it is offered", async () => {
    await renderCloud("/", quick);
    await link();
    const more = screen.getByRole("navigation", { name: "More" });
    expect(Array.from(more.querySelectorAll("a"), (a) => a.textContent)).toEqual(["Make a video from an idea"]);
  });

  it("has no such row when nothing else is offered", async () => {
    await renderCloud("/", { ...quick, faceless: false });
    await link();
    expect(screen.queryByRole("navigation", { name: "More" })).toBeNull();
  });

  it("says when the credits are used up, and where to get more while they are sold", async () => {
    await renderCloud("/", { ...quick, credits: 0, selling: true });
    await screen.findByText("You have no credits left, so nothing new can be started.", { exact: false });
    expect(screen.getByRole("link", { name: "Get more credits" }).getAttribute("href")).toBe("/account");
  });

  it("cancels a job after asking", async () => {
    const { services } = await renderCloud("/", { ...quick, queueMs: 60_000 });
    await userEvent.type(await link(), "https://youtu.be/abcdefghijk");
    await screen.findByText("12 credits", { exact: false });
    await userEvent.click(button());
    await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    await userEvent.click(screen.getByRole("button", { name: "Stop" }));
    await screen.findByText("You canceled this video.");
    expect((await services.api.jobs())[0].status).toBe("canceled");
  });

  it("shows why a job failed", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/silent-vid1");
    await screen.findByText("12 credits", { exact: false });
    await userEvent.click(button());
    await screen.findByText("No speech was found in this video.");
  });

  it("says when the video turned out longer than the credits pay for", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/overrun-vid");
    await screen.findByText("12 credits", { exact: false });
    await userEvent.click(button());
    await screen.findByText("This video is longer than your credits pay for.");
    expect(screen.getByText("Use a shorter video, or add credits.")).toBeTruthy();
  });

  it("asks the price again when the video could not be checked", async () => {
    const { services } = await renderCloud("/", quick);
    const down = new CloudError(503, "service_down", "Clipkit could not check that video just now.", "Try again in a minute.");
    vi.spyOn(services.api, "estimate").mockRejectedValueOnce(down);
    await userEvent.type(await link(), "https://youtu.be/abcdefghijk");
    expect((await screen.findByRole("alert")).textContent).toContain("Try again in a minute.");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await screen.findByText("12 credits", { exact: false });
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  });

  it("says when an uploaded file cannot be read, with nothing to resume", async () => {
    await renderCloud("/", { ...quick, partSize: 1000 });
    await link();
    await userEvent.upload(screen.getByLabelText("Video file"), video("broken.mp4"));
    expect((await screen.findByRole("alert")).textContent).toContain("That file could not be read.");
    expect(screen.queryByRole("button", { name: "Resume" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await link();
  });

  it("shows the API's words when the balance ran out meanwhile", async () => {
    const { services } = await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/abcdefghijk");
    await screen.findByText("12 credits", { exact: false });
    await waitFor(() => expect(button().disabled).toBe(false));
    const refusal = new CloudError(402, "out_of_credits", "Out of credits.", "This video needs about 12 credits; you have 3.");
    vi.spyOn(services.api, "createJob").mockRejectedValue(refusal);
    await userEvent.click(button());
    expect((await screen.findByRole("alert")).textContent).toContain("you have 3");
  });
});
