import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { createMockCloud, MOCK_SCRIPT } from "../bridge/cloudMock";
import { renderCloud } from "./testing";

const open = (path = "/faceless", more: Parameters<typeof renderCloud>[1] = {}) => renderCloud(path, { signedIn: true, queueMs: 60, stepMs: 40, ...more });
const button = (name: string | RegExp) => screen.getByRole("button", { name }) as HTMLButtonElement;
const line = (n: number) => screen.getByRole("textbox", { name: `Line ${n}` }) as HTMLTextAreaElement;

/** A mock whose jobs move only when the test moves its clock, so that a busy machine cannot miss a state. */
function stopped() {
  let at = Date.now();
  return { mock: createMockCloud({ queueMs: 60, stepMs: 40, now: () => at }), finish: () => void (at += 60_000) };
}

/** From the idea page to the script, ready to be changed. */
async function write(idea = "a short story about Hanuman", seconds = "30 sec") {
  await userEvent.type(await screen.findByRole("textbox", { name: "Your idea" }), idea);
  await userEvent.click(await screen.findByRole("button", { name: seconds }));
  await waitFor(() => expect(button("Write the script").disabled).toBe(false));
  await userEvent.click(button("Write the script"));
}

describe("a video from an idea", () => {
  it("is not there while the API does not offer it", async () => {
    await open("/faceless", { faceless: false });
    await screen.findByRole("heading", { name: "Page not found" });
    expect(screen.queryByRole("link", { name: "Idea to video" })).toBeNull();
  });

  it("writes a script, takes the person's changes, shows the price, makes the video and marks it as made with AI", async () => {
    const { mock, finish } = stopped();
    const { services } = await open("/", { mock });
    const written = vi.spyOn(services.api, "writeScript");
    const made = vi.spyOn(services.api, "makeVideo");
    await userEvent.click(await screen.findByRole("link", { name: "Idea to video" }));
    await userEvent.click(await screen.findByRole("button", { name: "Hinglish" }));
    await userEvent.click(await screen.findByRole("button", { name: "30 sec" }));
    screen.getByText("Script: up to 9 credits");
    screen.getByText(/then the video: up to 36 credits, usually less · you have 100 credits/);
    expect(button("Write the script").disabled).toBe(true);
    await write();
    expect(written).toHaveBeenCalledWith({ idea: "a short story about Hanuman", language: "hinglish", seconds: 30 });
    await screen.findByRole("heading", { name: "Writing your script" });

    finish();
    await screen.findByRole("textbox", { name: "Line 1" });
    expect(line(1).value).toBe(MOCK_SCRIPT[0].text);
    screen.getByText(`The voice reads: ${MOCK_SCRIPT[0].say}`);
    // A changed line is read as it stands.
    await userEvent.clear(line(2));
    await userEvent.type(line(2), "Usne sooraj ko laddoo samjha.");
    expect(screen.queryByText(`The voice reads: ${MOCK_SCRIPT[1].say}`)).toBeNull();
    await userEvent.clear(screen.getByRole("textbox", { name: "Picture for line 2" }));
    await userEvent.click(button("Remove line 4"));
    screen.getByText("This video: up to 36 credits");
    // The script was charged what it cost.
    await screen.findByText(/30 seconds · usually less · you have 95 credits/);
    expect(made).not.toHaveBeenCalled();
    await userEvent.click(button("Make the video"));
    expect(made).toHaveBeenCalledWith(expect.any(String), [
      { text: MOCK_SCRIPT[0].text, picture: MOCK_SCRIPT[0].picture },
      { text: "Usne sooraj ko laddoo samjha." },
      { text: MOCK_SCRIPT[2].text, picture: MOCK_SCRIPT[2].picture },
    ]);

    finish();
    await screen.findByText("Made with AI");
    await screen.findByRole("heading", { name: "Your video" });
    await screen.findByRole("link", { name: "Download" });
    screen.getByText("Made with AI");
    expect(screen.queryByRole("link", { name: /Edit|editor/ })).toBeNull();
    await userEvent.click(screen.getByRole("link", { name: "Home" }));
    const row = await screen.findByRole("link", { name: /a short story about Hanuman/ });
    expect(row.textContent).toContain("Made with AI");
    expect(screen.queryByText("Video script")).toBeNull();
  });

  it("shows the steps and the label while the video is being made", async () => {
    const { mock, finish } = stopped();
    await open("/faceless", { mock });
    await write();
    finish();
    await screen.findByRole("textbox", { name: "Line 1" });
    await userEvent.click(button("Make the video"));
    // The clock stands, so it is held in the line, where the steps are listed too, and cannot be over before "Cancel" is pressed.
    await screen.findByRole("heading", { name: /in line/ });
    screen.getByText("Made with AI");
    screen.getByText("Record the voice");
    screen.getByText("Draw the pictures");
    screen.getByText("Make the video");
    await userEvent.click(button("Cancel"));
    await screen.findByRole("heading", { name: "Stop making this video?" });
  });

  it("holds the script to the limits of its length", async () => {
    await open();
    await write();
    await screen.findByRole("textbox", { name: "Line 1" });
    for (let n = 5; n <= 8; n++) await userEvent.click(button("Add a line"));
    expect(button("Add a line").disabled).toBe(true);
    screen.getByText("Every line needs words.");
    expect(button("Make the video").disabled).toBe(true);
    for (let n = 8; n > 3; n--) await userEvent.click(button(`Remove line ${n}`));
    expect(button("Remove line 1").disabled).toBe(true);
    expect(button("Make the video").disabled).toBe(false);
    await userEvent.clear(line(1));
    await userEvent.click(line(1));
    await userEvent.paste("a ".repeat(86));
    screen.getByText("Too long for 30 seconds: shorten or remove a line.");
    expect(button("Make the video").disabled).toBe(true);
  });

  it("says why an idea was not taken, and lets another be tried", async () => {
    await open();
    await write("a forbidden thing");
    await screen.findByText("We cannot make a video from that.");
    await userEvent.click(screen.getByRole("link", { name: "Try another idea" }));
    await screen.findByRole("textbox", { name: "Your idea" });
  });

  it("does not say a written script is still being written when no price can be had for it", async () => {
    const { services } = await open();
    await userEvent.type(await screen.findByRole("textbox", { name: "Your idea" }), "a story");
    await waitFor(() => expect(button("Write the script").disabled).toBe(false));
    vi.spyOn(services.api, "facelessOptions").mockResolvedValue({ scriptCredits: 9, lengths: [] });
    await userEvent.click(button("Write the script"));
    await screen.findByText("This script cannot be made into a video any more.");
    expect(screen.queryByRole("heading", { name: "Writing your script" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
  });

  it("can be cancelled while the script is written", async () => {
    await open("/faceless", { queueMs: 60_000 });
    await write();
    await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    await screen.findByRole("textbox", { name: "Your idea" });
    // What was held for it is back.
    await screen.findByText(/you have 100 credits/);
  });

  it("does not start what the credits do not pay for", async () => {
    await open("/faceless", { credits: 5 });
    await userEvent.type(await screen.findByRole("textbox", { name: "Your idea" }), "a story");
    await screen.findByText("Not enough credits");
    expect(button("Write the script").disabled).toBe(true);
  });

  it("does not make a video the credits do not pay for, once the script is there", async () => {
    await open("/faceless", { credits: 20 });
    await screen.findByText("Your credits pay for the script, but may not be enough for the video afterwards.");
    await write();
    await screen.findByRole("textbox", { name: "Line 1" });
    await screen.findByText("Not enough credits");
    expect(button("Make the video").disabled).toBe(true);
  });
});
