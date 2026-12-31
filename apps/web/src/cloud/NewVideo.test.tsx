import { fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { renderCloud } from "./testing";
import { youtubeLink } from "./words";

const quick = { signedIn: true, queueMs: 300, stepMs: 150 };
const link = () => screen.findByLabelText("YouTube link");
const button = () => screen.getByRole("button", { name: "Make clips" }) as HTMLButtonElement;
const video = (name = "talk.mp4", type = "video/mp4") => new File([new Uint8Array(3000)], name, { type });

describe("a new video on the Cloud website", () => {
  it("knows a YouTube video link", () => {
    for (const good of ["https://www.youtube.com/watch?v=dQw4w9WgXcQ", "youtu.be/dQw4w9WgXcQ", "https://youtube.com/shorts/abc123", "https://m.youtube.com/live/abc123?x=1"]) expect(youtubeLink(good), good).not.toBeNull();
    for (const bad of ["", "hello", "https://vimeo.com/1", "https://youtube.com/", "https://youtube.com/@someone", "https://evil.com/youtube.com/watch?v=abc"]) expect(youtubeLink(bad), bad).toBeNull();
  });

  it("prices a link, then shows the job to its end", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/abcdef");
    expect(button().disabled).toBe(true);
    await screen.findByText("about 12 credits", { exact: false });
    await waitFor(() => expect(button().disabled).toBe(false));
    await userEvent.click(button());
    await screen.findByText("You are 2nd in line");
    await screen.findByRole("heading", { name: "Making your clips" });
    await screen.findByRole("heading", { name: "3 clips" }, { timeout: 5000 });
    expect(screen.getAllByRole("link", { name: "Download" })).toHaveLength(3);
  });

  it("uploads a file and makes clips from it", async () => {
    await renderCloud("/", { ...quick, partSize: 1000 });
    await link();
    await userEvent.upload(screen.getByLabelText("Video file"), video());
    await screen.findByText("Uploaded");
    await screen.findByText("about 8 credits", { exact: false });
    await userEvent.click(button());
    await screen.findByRole("heading", { name: "talk.mp4" });
  });

  it("takes a dropped file, and says when it is not a video", async () => {
    await renderCloud("/", quick);
    await link();
    fireEvent.drop(screen.getByText("Or drop a video file here"), { dataTransfer: { files: [video("notes.txt", "text/plain")], types: ["Files"] } });
    expect((await screen.findByRole("alert")).textContent).toContain("not a video");
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await link();
  });

  it("will not start what the credits do not cover", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/long-one");
    await screen.findByText("about 500 credits", { exact: false });
    expect(screen.getByRole("alert").textContent).toContain("enough credits");
    expect(button().disabled).toBe(true);
  });

  it("shows why a video cannot be priced", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/private");
    expect((await screen.findByRole("alert")).textContent).toContain("private");
  });

  it("cancels a job after asking", async () => {
    const { services } = await renderCloud("/", { ...quick, queueMs: 60_000 });
    await userEvent.type(await link(), "https://youtu.be/abcdef");
    await screen.findByText("about 12 credits", { exact: false });
    await userEvent.click(button());
    await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    await userEvent.click(screen.getByRole("button", { name: "Stop" }));
    await screen.findByText("You canceled this video.");
    expect((await services.api.jobs())[0].status).toBe("canceled");
  });

  it("shows why a job failed", async () => {
    await renderCloud("/", quick);
    await userEvent.type(await link(), "https://youtu.be/silent1");
    await screen.findByText("about 12 credits", { exact: false });
    await userEvent.click(button());
    await screen.findByText("No speech was found in this video.", {}, { timeout: 5000 });
  });
});
