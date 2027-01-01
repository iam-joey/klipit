import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockCloud, MOCK_USER } from "../bridge/cloudMock";
import type { PartUpload } from "../bridge/cloudUpload";
import { createServices } from "./services";
import { renderCloud } from "./testing";

/** Node's own `localStorage` hides jsdom's. */
const kept = new Map<string, string>();
beforeEach(() => {
  kept.clear();
  vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) });
});

/** Home, signed in, with an upload that stays half done. */
async function uploading() {
  const mock = createMockCloud({ partSize: 1000 });
  const parts: PartUpload[] = [];
  const services = createServices({ fetch: mock.fetch, transport: (part) => (parts.push(part), new Promise<string>(() => {})), pollMs: 20 });
  await services.api.signin(MOCK_USER.email, MOCK_USER.password);
  await renderCloud("/", { mock, services });
  const choose = await screen.findByLabelText("Video file");
  expect(warns()).toBe(false);
  await userEvent.upload(choose, new File([new Uint8Array(3000)], "talk.mp4", { type: "video/mp4" }));
  await waitFor(() => expect(parts.length).toBeGreaterThan(0));
  return { stopped: () => parts.some((part) => part.signal.aborted) };
}

/** Whether closing the tab now would be asked about. */
const warns = () => !window.dispatchEvent(new Event("beforeunload", { cancelable: true }));

describe("an upload on its way", () => {
  it("goes on while the privacy policy and the terms are read", async () => {
    const upload = await uploading();
    for (const [link, heading] of [["Privacy", /^Privacy/], ["Terms", /^Terms/]] as const) {
      await userEvent.click(screen.getAllByRole("link", { name: link }).at(-1)!);
      expect(await screen.findByRole("heading", { level: 1, name: heading })).toBeTruthy();
      expect(upload.stopped()).toBe(false);
      expect(warns()).toBe(true);
    }
    await userEvent.click(screen.getByRole("link", { name: /Clipkit/ }));
    expect(await screen.findByText("talk.mp4")).toBeTruthy();
    expect(upload.stopped()).toBe(false);
  });

  it("stops at signing out, and nothing warns after that", async () => {
    const upload = await uploading();
    expect(warns()).toBe(true);
    await userEvent.click(screen.getByRole("link", { name: "Account" }));
    await userEvent.click(await screen.findByRole("button", { name: "Sign out" }));
    await screen.findByRole("heading", { name: "Sign in" });
    expect(upload.stopped()).toBe(true);
    expect(warns()).toBe(false);
  });
});
