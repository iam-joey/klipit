import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { startAnalytics } from "./analytics";
import { renderCloud } from "./testing";

vi.mock("posthog-js", () => ({ default: { init: vi.fn(), capture: vi.fn(), reset: vi.fn() } }));

const heading = (name: string) => screen.findByRole("heading", { name });

describe("privacy and terms", () => {
  it.each([
    ["/privacy", "Privacy Policy"],
    ["/terms", "Terms of Service"],
  ])("%s is a marked draft, open signed out and signed in", async (path, title) => {
    for (const signedIn of [false, true]) {
      const view = await renderCloud(path, { signedIn });
      await heading(title);
      expect(screen.getByRole("note").textContent).toContain("DRAFT — needs lawyer review");
      view.unmount();
    }
  });

  it("are linked from sign-up, which says what signing up agrees to", async () => {
    await renderCloud("/signup");
    await heading("Create your account");
    expect(screen.getByText(/By signing up you agree/).textContent).toContain("Terms of Service");
    for (const [name, href] of [
      ["Terms of Service", "/terms"],
      ["Privacy Policy", "/privacy"],
      ["Terms", "/terms"],
      ["Privacy", "/privacy"],
    ]) {
      expect(screen.getByRole("link", { name }).getAttribute("href")).toBe(href);
    }
  });

  it("are at the foot of the signed-in pages", async () => {
    await renderCloud("/account", { signedIn: true });
    await heading("Account");
    await userEvent.click(screen.getByRole("link", { name: "Terms" }));
    await heading("Terms of Service");
    // No question about analytics in a build without them.
    expect(screen.queryByRole("region", { name: "Analytics" })).toBeNull();
  });

  it("asks before analytics, and the answer can be changed on the privacy page", async () => {
    startAnalytics({ VITE_POSTHOG_KEY: "phc_test" });
    await renderCloud("/privacy");
    await heading("Privacy Policy");
    expect(screen.getByRole("region", { name: "Analytics" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "No thanks" }));
    expect(screen.queryByRole("region", { name: "Analytics" })).toBeNull();
    expect(screen.getByText("not allowed")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Allow analytics" }));
    expect(screen.getByRole("button", { name: "Turn analytics off" })).toBeTruthy();
  });
});
