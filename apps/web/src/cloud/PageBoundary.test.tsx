import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockCloud, MOCK_USER } from "../bridge/cloudMock";
import type { PartUpload } from "../bridge/cloudUpload";
import { createServices } from "./services";
import { renderCloud } from "./testing";

/** Whether the Account page's code can be had: asked for when the page is loaded, so this is what a lost connection looks like. */
const code = vi.hoisted(() => ({ lost: true }));
vi.mock("./Account", async (original) => {
  const real = await original<typeof import("./Account")>();
  return {
    get Account() {
      if (code.lost) throw new TypeError("Failed to fetch dynamically imported module");
      return real.Account;
    },
  };
});

/** Node's own `localStorage` hides jsdom's. */
const kept = new Map<string, string>();
beforeEach(() => {
  kept.clear();
  vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) });
});

describe("a page whose code does not load", () => {
  it("is a notice in its own place, leaves an upload going, and loads when asked again", async () => {
    // React reports what the boundary caught.
    vi.spyOn(console, "error").mockImplementation(() => {});
    const mock = createMockCloud({ partSize: 1000 });
    const parts: PartUpload[] = [];
    const services = createServices({ fetch: mock.fetch, transport: (part) => (parts.push(part), new Promise<string>(() => {})), pollMs: 20 });
    await services.api.signin(MOCK_USER.email, MOCK_USER.password);
    await renderCloud("/", { mock, services });
    await userEvent.upload(await screen.findByLabelText("Video file"), new File([new Uint8Array(3000)], "talk.mp4", { type: "video/mp4" }));
    await waitFor(() => expect(parts.length).toBeGreaterThan(0));

    await userEvent.click(screen.getByRole("link", { name: "Account" }));
    expect((await screen.findByRole("alert")).textContent).toContain("This page didn't load.");
    expect(screen.getByRole("navigation", { name: "Pages" })).toBeTruthy();
    expect(parts.some((part) => part.signal.aborted)).toBe(false);

    code.lost = false;
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByRole("heading", { name: "Account" })).toBeTruthy();
    expect(parts.some((part) => part.signal.aborted)).toBe(false);
  });
});
