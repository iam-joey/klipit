import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Job } from "../bridge/cloudApi";
import { createMockCloud, MOCK_USER } from "../bridge/cloudMock";
import { renderCloud } from "./testing";

const MAKING: Job = { kind: "clips", status: "running", queuePosition: null, etaSeconds: 300, steps: [{ name: "fetch", state: "running" }], clips: [], editable: false, error: null, title: "A talk" };

/** The browser's `Notification`, answering `permission`; what it showed is in `shown`. */
function browser(permission: NotificationPermission) {
  const shown: string[] = [];
  const asked = vi.fn(async () => permission);
  vi.stubGlobal(
    "Notification",
    class {
      static permission = permission;
      static requestPermission = asked;
      onclick = null;
      close() {}
      constructor(title: string) {
        shown.push(title);
      }
    },
  );
  return { shown, asked };
}
const hidden = (is: boolean) => vi.spyOn(document, "visibilityState", "get").mockReturnValue(is ? "hidden" : "visible");

beforeEach(() => {
  // Node's own `localStorage` hides jsdom's.
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("being told a video is ready", () => {
  it("is on until switched off on the account page", async () => {
    const mock = createMockCloud();
    await renderCloud("/account", { signedIn: true, mock });
    const emails = await screen.findByRole("switch", { name: "Email me when a video is ready" });
    expect(emails.getAttribute("aria-checked")).toBe("true");
    await userEvent.click(emails);
    await waitFor(() => expect(emails.getAttribute("aria-checked")).toBe("false"));
    const me = mock.handle({ method: "GET", path: "/api/me", session: mock.handle({ method: "POST", path: "/api/auth/signin", session: null, body: MOCK_USER }).session!, body: undefined });
    expect(me.body).toMatchObject({ emailReady: false });
  });

  it("is switched off by the email's link, signed out, at one press", async () => {
    const { services } = await renderCloud(`/unsubscribe#token=unsubscribe.${MOCK_USER.email}`);
    const unsubscribe = vi.spyOn(services.api, "unsubscribe");
    const stop = await screen.findByRole("button", { name: "Stop these emails" });
    // Opening the link alone changes nothing.
    expect(unsubscribe).not.toHaveBeenCalled();
    await userEvent.click(stop);
    await screen.findByRole("heading", { name: "Emails switched off" });
    expect(unsubscribe).toHaveBeenCalledWith(`unsubscribe.${MOCK_USER.email}`);
  });

  it("asks the browser for leave only once a job has been started", async () => {
    const { asked } = browser("default");
    await renderCloud("/", { signedIn: true, queueMs: 60_000 });
    await userEvent.type(await screen.findByLabelText("YouTube link"), "https://youtu.be/abcdefghijk");
    const start = () => screen.getByRole("button", { name: "Make clips" }) as HTMLButtonElement;
    await waitFor(() => expect(start().disabled).toBe(false));
    expect(asked).not.toHaveBeenCalled();
    await userEvent.click(start());
    await waitFor(() => expect(asked).toHaveBeenCalledTimes(1));
    // For a browser that did not put the question there is a button on the job's page.
    await userEvent.click(await screen.findByRole("button", { name: "Notify me here" }));
    expect(asked).toHaveBeenCalledTimes(2);
    screen.getByText(/we email you when it is done/);
  });

  it.each([
    ["in front", false, "granted", false, []],
    ["behind others", true, "granted", false, ["Your clips are ready (1)"]],
    ["behind others with no leave to say so", true, "denied", true, []],
  ] as const)("with its tab %s", async (_, out, permission, away, said) => {
    const { shown } = browser(permission);
    hidden(out);
    const { services } = await renderCloud("/jobs/long", { signedIn: true });
    const job = vi.spyOn(services.api, "job").mockResolvedValue(MAKING);
    await screen.findByRole("heading", { name: "Making your clips" });
    job.mockResolvedValue({ ...MAKING, status: "done", steps: [], clips: [{ n: 1, title: "One", seconds: 30, previewUrl: "/1.mp4", downloadUrl: "/1.mp4", thumbnailUrl: null }] });
    await screen.findByRole("heading", { name: "1 clip" });
    // Whether the API should still send its email.
    expect(job).toHaveBeenLastCalledWith("long", away);
    expect(shown).toEqual(said);
  });

  it("asks again when a tab that could not say so comes to the front, so that the end counts as seen", async () => {
    browser("denied");
    const visibility = hidden(true);
    const { services } = await renderCloud("/jobs/back", { signedIn: true });
    const job = vi.spyOn(services.api, "job").mockResolvedValue({ ...MAKING, status: "done", steps: [] });
    await screen.findByRole("link", { name: "Try another one" });
    const before = job.mock.calls.length;
    visibility.mockReturnValue("visible");
    document.dispatchEvent(new Event("visibilitychange"));
    await waitFor(() => expect(job.mock.calls.length).toBe(before + 1));
    expect(job).toHaveBeenLastCalledWith("back", false);
  });
});
