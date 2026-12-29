import { act, render as plainRender, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { BridgeProvider } from "../context";
import { setCloud } from "../lib/cloud";
import { creditsText, lineText, refreshCredits, resetCredits } from "../lib/credits";
import { CreditsCard } from "../screens/CreditsCard";
import { Home } from "../screens/Home";

const gateway = (body: unknown) => vi.fn(async () => new Response(JSON.stringify(body), { status: 200, headers: { "Content-Type": "application/json" } })) as unknown as typeof fetch;
const view = (balance: number, extra: object = {}) => ({ balance, held: 0, daily_cap: null, history: [], ...extra });

beforeEach(() => {
  resetCredits();
  setCloud(true);
});
afterEach(() => {
  resetCredits();
  setCloud(false);
});

describe("the credits store", () => {
  it("reads the gateway's answer, asks nothing outside Cloud, and keeps what it had when the gateway fails", async () => {
    setCloud(false);
    const never = gateway(view(5));
    await refreshCredits(never);
    expect(never).not.toHaveBeenCalled();
    setCloud(true);
    await refreshCredits(gateway(view(42, { held: 7 })));
    render(<CreditsCard />);
    expect(screen.getByText("42 credits").textContent).toBe("42 credits");
    expect(screen.getByText(/7 credits set aside/)).toBeTruthy();
    await act(() => refreshCredits(vi.fn(async () => new Response("no", { status: 500 })) as unknown as typeof fetch));
    expect(screen.getByText("42 credits")).toBeTruthy();
  });

  it("says things in plain words", () => {
    expect(creditsText(1)).toBe("1 credit");
    expect(creditsText(1200)).toBe("1,200 credits");
    expect(lineText({ id: 1, delta: 100, kind: "signup", job_id: null, detail: null, created_at: 0 })).toBe("Welcome credits");
    expect(lineText({ id: 2, delta: 50, kind: "grant", job_id: null, detail: { note: "thanks" }, created_at: 0 })).toBe("Credits added: thanks");
    expect(lineText({ id: 3, delta: -4, kind: "render", job_id: "9", detail: null, created_at: 0 })).toBe("Making clips");
  });
});

const render = (ui: React.ReactElement) => plainRender(<MemoryRouter>{ui}</MemoryRouter>);

describe("Settings → Credits", () => {
  it("lists the history with what each line did", async () => {
    await refreshCredits(
      gateway(
        view(95, {
          daily_cap: 500,
          history: [
            { id: 2, delta: -5, kind: "ai", job_id: "3", detail: {}, created_at: 1_800_000_000 },
            { id: 1, delta: 100, kind: "signup", job_id: null, detail: {}, created_at: 1_799_999_000 },
          ],
        }),
      ),
    );
    render(<CreditsCard />);
    const list = screen.getByRole("list", { name: "Credit history" });
    expect(list.textContent).toContain("Finding and writing");
    expect(list.textContent).toContain("-5");
    expect(list.textContent).toContain("Welcome credits");
    expect(list.textContent).toContain("+100");
    expect(screen.getByText(/limit of 500 credits a day/)).toBeTruthy();
  });
});

describe("the start button in Cloud", () => {
  function home(estimate: { credits: number; approximate: boolean }) {
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    vi.spyOn(bridge, "estimateJob").mockResolvedValue({ usd: 0.04, credits: estimate.credits, minutes: 30, approximate: estimate.approximate });
    plainRender(
      <MemoryRouter>
        <BridgeProvider bridge={bridge}>
          <Home onOpen={vi.fn()} />
        </BridgeProvider>
      </MemoryRouter>,
    );
    return bridge;
  }

  it("shows what the job is expected to cost once a link is typed", async () => {
    await refreshCredits(gateway(view(100)));
    const user = userEvent.setup();
    const bridge = home({ credits: 12, approximate: false });
    expect(screen.getByRole("button", { name: "Find clips" })).toBeTruthy();
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    expect(await screen.findByRole("button", { name: "Find clips · ~12 credits" })).toBeTruthy();
    expect(bridge.estimateJob).toHaveBeenCalledWith(expect.objectContaining({ input: "https://youtu.be/abc" }));
  });

  it("says 'about' when the length was guessed", async () => {
    await refreshCredits(gateway(view(100)));
    const user = userEvent.setup();
    home({ credits: 30, approximate: true });
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    expect(await screen.findByRole("button", { name: "Find clips · about 30 credits" })).toBeTruthy();
  });

  it("with no credits the button is off and says why", async () => {
    await refreshCredits(gateway(view(0)));
    const user = userEvent.setup();
    home({ credits: 12, approximate: false });
    await user.type(screen.getByLabelText("Video link"), "https://youtu.be/abc");
    await waitFor(() => expect(screen.getByRole("status").textContent).toMatch(/out of credits/i));
    expect(screen.getByRole("button", { name: /Find clips/ }).hasAttribute("disabled")).toBe(true);
  });
});
