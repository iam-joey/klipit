import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createCloudApi } from "../bridge/cloudApi";
import { FormError } from "./form";
import { createServices, ServicesProvider } from "./services";
import { StatusBanner } from "./StatusBanner";
import { ErrorNotice } from "../ui";
import { toProblem } from "../lib/problem";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const answer = (status: number, body: unknown, headers: Record<string, string> = {}) => new Response(JSON.stringify(body), { status, headers });

const show = (send: () => Promise<Response>) =>
  render(
    <ServicesProvider services={createServices({ fetch: send })}>
      <StatusBanner />
    </ServicesProvider>,
  );

describe("the status banner", () => {
  it.each([
    [200, "degraded", /not at its best/],
    [503, "down", /having trouble/],
  ])("says so when the API answers %i %s", async (status, word, words) => {
    show(async () => answer(status, { ok: status === 200, status: word }));
    expect((await screen.findByRole("status")).textContent).toMatch(words);
  });

  it("says nothing when all is well, and goes away when it is again", async () => {
    // The interval only: reading an answer takes real time.
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const send = vi.fn(async () => answer(200, { ok: true, status: "degraded" }));
    show(send);
    expect(await screen.findByRole("status")).toBeTruthy();
    send.mockImplementation(async () => answer(200, { ok: true, status: "ok" }));
    vi.advanceTimersByTime(2 * 60 * 1000);
    await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
  });

  it("says nothing when there is no telling", async () => {
    for (const send of [async () => answer(404, {}), async () => new Response("<html>"), () => Promise.reject(new TypeError("offline"))]) {
      await expect(createCloudApi({ fetch: send }).health()).resolves.toBe("ok");
    }
  });
});

describe("the request's id on error screens", () => {
  const failed = async (status: number, body: unknown) => {
    const api = createCloudApi({ fetch: async () => answer(status, body, { "x-request-id": "0011223344556677" }) });
    return toProblem(await api.credits().catch((thrown) => thrown));
  };

  it("is shown when the fault was ours, in forms and in notices", async () => {
    for (const [status, body] of [
      [500, { code: "unexpected", message: "Something went wrong on our side.", fix: "Try again." }],
      [503, { code: "busy", message: "Not taking videos.", fix: null }],
      [502, "a proxy's page"],
    ] as const) {
      const problem = await failed(status, body);
      for (const Shown of [FormError, ErrorNotice]) {
        render(<Shown problem={problem} />);
        expect(screen.getByRole("alert").textContent).toContain("Reference: 0011223344556677");
        cleanup();
      }
    }
  });

  it("is not for a refusal the person can set right", async () => {
    const problem = await failed(400, { code: "bad_input", message: "That is not a link.", fix: null });
    render(<FormError problem={problem} />);
    expect(screen.getByRole("alert").textContent).not.toContain("0011223344556677");
    expect(problem.detail).toBe("HTTP 400 · request 0011223344556677");
  });
});
