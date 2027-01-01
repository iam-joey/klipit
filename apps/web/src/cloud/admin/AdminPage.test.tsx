import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { createMockCloud, MOCK_USER } from "../../bridge/cloudMock";
import { mockTransport } from "../../bridge/cloudMockTransport";
import { createServices } from "../services";
import { renderCloud } from "../testing";
import type { Numbers, Overview, Person } from "./api";

const numbers: Numbers = {
  signups: 2,
  confirmed: 1,
  active: 1,
  jobs: [{ kind: "clips", made: 3, done: 2, failed: 1 }],
  failures: [{ code: "download_failed", reason: "The video could not be downloaded from the link.", whose: "The video", n: 1 }],
  spend: [{ service: "deepgram", what: "speech", usd: 0.5 }],
  credits: { sold: 1000, welcome: 200, given: 0, used: 300, refunded: 0, received: [{ currency: "USD", cents: 1000, refundedCents: 0 }] },
  money: { usedUsd: 3, costUsd: 1 },
};
const overview: Overview = {
  today: numbers,
  week: numbers,
  now: { running: 1, waiting: 0 },
  caps: { spentUsd: 1.25, capUsd: 20, userCapUsd: 5, newUserCapUsd: 1, mails: 2, mailCap: 100, linkLooks: 0, welcomeCap: 5000 },
  margin: 3,
  signups: [{ userId: "user-1", email: "p***@example.com", at: 1_800_000_000, confirmed: false }],
  failures: [],
};
const someone = (balance: number): Person => ({
  user: { id: "user-1", email: "priya@example.com", createdAt: 1_800_000_000, confirmed: true, disabled: false },
  credits: { balance, held: 0, owed: 0 },
  jobs: [{ id: "job-1", kind: "clips", status: "failed", createdAt: 1_800_000_000, title: "My talk", problem: "The video could not be downloaded from the link.", charged: 0, refunded: 0, costUsd: 0.02 }],
  history: [{ at: 1_800_000_000, credits: 100, kind: "signup", why: null }],
  payments: [],
});

/** The admin page over an API that answers this account as an admin. `stale`: its session is too old for changes. */
async function admin(options: { stale?: boolean } = {}) {
  const mock = createMockCloud();
  const sent: { path: string; body: Record<string, unknown> }[] = [];
  let balance = 100;
  let stale = false;
  const answering: typeof fetch = async (input, init) => {
    const path = new URL(String(input), "http://app.test").pathname;
    // Signing in again makes the session new.
    if (path === "/api/auth/signin") stale = false;
    if (!path.startsWith("/api/admin/")) return mock.fetch(input, init);
    const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
    sent.push({ path, body });
    const answer = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });
    if (path === "/api/admin/overview") return answer(overview);
    if (stale) return answer({ code: "password_needed", message: "Confirm it is you first.", fix: "Type your password, then try again." }, 403);
    if (path === "/api/admin/lookup") return body.user === "nobody@example.com" ? answer({ code: "not_found", message: "There is no such account." }, 404) : answer(someone(balance));
    if (path === "/api/admin/grant") balance += Number(body.credits);
    return answer({ balance, already: false });
  };
  const services = createServices({ fetch: answering, transport: mockTransport(mock), pollMs: 20 });
  await renderCloud("/admin", { mock, services, signedIn: true });
  await screen.findByRole("heading", { name: "Admin", level: 1 });
  await screen.findByRole("heading", { name: "Look someone up" });
  // Set now: the sign-in above is not the one that makes it new.
  stale = options.stale ?? false;
  return { sent, user: userEvent.setup() };
}

const lookUp = async (user: ReturnType<typeof userEvent.setup>, email: string) => {
  await user.type(screen.getByLabelText("Their email address"), email);
  await user.click(screen.getByRole("button", { name: "Look up" }));
};

describe("the admin page", () => {
  it("is a page that is not there to anyone else", async () => {
    await renderCloud("/admin", { signedIn: true });
    expect(await screen.findByRole("heading", { name: "Page not found" })).toBeTruthy();
    expect(screen.queryByText("Admin")).toBeNull();
  });

  it("asks a signed-out visitor to sign in", async () => {
    await renderCloud("/admin");
    expect(await screen.findByRole("button", { name: "Sign in" })).toBeTruthy();
  });

  it("shows the numbers, with masked addresses that open the person", async () => {
    const { user, sent } = await admin();
    expect(screen.getByText("Right now: 1 being made, 0 waiting.")).toBeTruthy();
    expect(screen.getByRole("row", { name: "Clips from a video 3 3" })).toBeTruthy();
    expect(screen.getByRole("row", { name: "Difference $2.00 (67%) $2.00 (67%)" })).toBeTruthy();
    expect(screen.getByText("$1.25")).toBeTruthy();
    expect(screen.queryByText("priya@example.com")).toBeNull();
    await user.click(screen.getByRole("button", { name: "p***@example.com" }));
    expect(await screen.findByRole("heading", { name: "priya@example.com" })).toBeTruthy();
    expect(sent.at(-1)).toEqual({ path: "/api/admin/lookup", body: { user: "user-1" } });
  });

  it("says when there is no such account", async () => {
    const { user } = await admin();
    await lookUp(user, "nobody@example.com");
    expect(await screen.findByText("There is no such account.")).toBeTruthy();
  });

  it("gives credits only with a reason, and after asking once more", async () => {
    const { user, sent } = await admin();
    const grants = () => sent.filter((request) => request.path === "/api/admin/grant");
    await lookUp(user, "priya@example.com");
    await user.type(await screen.findByLabelText("Credits"), "500");
    await user.click(screen.getByRole("button", { name: "Add credits" }));
    expect(await screen.findByText("Say why.")).toBeTruthy();
    await user.type(screen.getByLabelText("Why you are giving them"), "Their video was spoiled");
    await user.click(screen.getByRole("button", { name: "Add credits" }));
    const sure = await screen.findByRole("dialog");
    expect(sure.textContent).toContain("Add 500 credits ($5.00) to priya@example.com?");
    expect(grants()).toHaveLength(0);
    await user.click(within(sure).getByRole("button", { name: "Yes, do it" }));
    expect(await screen.findByText("Done. They now have 600 credits.")).toBeTruthy();
    expect(grants()).toEqual([{ path: "/api/admin/grant", body: { user: "user-1", credits: 500, reason: "Their video was spoiled", ref: expect.stringMatching(/^web-[\w-]{36}$/) } }]);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByLabelText<HTMLInputElement>("Credits").value).toBe("");
  });

  it("asks for the password again when the session is too old, then does what was asked", async () => {
    const { user, sent } = await admin({ stale: true });
    await lookUp(user, "priya@example.com");
    const box = await screen.findByRole("dialog", { name: "Confirm it is you" });
    await user.type(within(box).getByLabelText("Your password"), MOCK_USER.password);
    await user.click(within(box).getByRole("button", { name: "Continue" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    await user.click(screen.getByRole("button", { name: "Look up" }));
    expect(await screen.findByRole("heading", { name: "priya@example.com" })).toBeTruthy();
    expect(sent.filter((request) => request.path === "/api/admin/lookup")).toHaveLength(2);
  });

  it("resets the unpaid limit with a reason", async () => {
    const { user, sent } = await admin();
    await lookUp(user, "priya@example.com");
    await user.click(await screen.findByRole("button", { name: "Reset the limit" }));
    expect(await screen.findByText("Say why.")).toBeTruthy();
    await user.type(screen.getByLabelText("Why you are resetting it"), "They were testing");
    await user.click(screen.getByRole("button", { name: "Reset the limit" }));
    await waitFor(() => expect(screen.getByRole("status").textContent).toContain("starts again"));
    expect(sent.find((request) => request.path === "/api/admin/unpaid")?.body).toMatchObject({ user: "user-1", reason: "They were testing" });
  });
});
