import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { goTo } from "./goTo";
import { cleanedReturn } from "./returnAddress";
import { DUMMY_TOKEN } from "./Turnstile";
import { createMockCloud, MOCK_INVITE, MOCK_USER } from "../bridge/cloudMock";
import { renderCloud } from "./testing";

vi.mock("./goTo", () => ({ goTo: vi.fn() }));

const heading = (name: string) => screen.findByRole("heading", { name });

async function fill(label: string, value: string) {
  const field = screen.getByLabelText(label);
  await userEvent.clear(field);
  await userEvent.type(field, value);
}

describe("accounts on the Cloud website", () => {
  it("signs up with an invite, then asks to check the email", async () => {
    const { mock } = await renderCloud("/signup");
    await heading("Create your account");
    await userEvent.click(screen.getByRole("button", { name: "Create account" }));
    expect((await screen.findByRole("alert")).textContent).toContain("email address");
    await fill("Invite code", "WRONG");
    await fill("Email", "new@example.com");
    await fill("Password", "a long enough one");
    await userEvent.click(screen.getByRole("button", { name: "Create account" }));
    await screen.findByText("That invite code is not right.", { selector: ".notice-title" });
    await fill("Invite code", MOCK_INVITE);
    await userEvent.click(screen.getByRole("button", { name: "Create account" }));
    await heading("Check your email");
    expect(mock.mail[0]).toMatchObject({ to: "new@example.com", kind: "verify" });
    // Nobody is signed in until the link is used.
    await userEvent.click(screen.getByRole("link", { name: "Back to sign in" }));
    await fill("Email", "new@example.com");
    await fill("Password", "a long enough one");
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
    expect((await screen.findByRole("alert")).textContent).toContain("open the link we emailed you");
    // A new link, by way of "forgot password".
    await userEvent.click(screen.getByRole("link", { name: "Get a new link" }));
    expect((await screen.findByLabelText("Email")) as HTMLInputElement).toHaveProperty("value", "new@example.com");
  });

  it("verifies the email link with the password chosen at sign-up", async () => {
    const mock = createMockCloud();
    mock.handle({ method: "POST", path: "/api/auth/signup", session: null, body: { email: "new@example.com", password: "a long enough one", invite: MOCK_INVITE, turnstile: "t" } });
    const { services } = await renderCloud(mock.mail[0].path, { mock });
    await heading("Confirm your email");
    await fill("Password", "not the one chosen");
    await userEvent.click(screen.getByRole("button", { name: "Confirm" }));
    expect((await screen.findByRole("alert")).textContent).toContain("not the password chosen at sign-up");
    await fill("Password", "a long enough one");
    await userEvent.click(screen.getByRole("button", { name: "Confirm" }));
    await heading("Email verified");
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
    await heading("Sign in");
    await services.api.signin("new@example.com", "a long enough one");
  });

  it("says when a verification link does not work", async () => {
    await renderCloud("/verify#token=nothing");
    await fill("Password", "a long enough one");
    await userEvent.click(screen.getByRole("button", { name: "Confirm" }));
    await heading("That did not work");
    expect(screen.getByRole("alert").textContent).toContain("old or already used");
  });

  it("adds the bot check to sign in after three failures", async () => {
    const { services } = await renderCloud("/signin");
    const signin = vi.spyOn(services.api, "signin");
    await heading("Sign in");
    await fill("Email", MOCK_USER.email);
    for (let i = 0; i < 3; i++) {
      expect(screen.queryByText("The bot check is off in this build.")).toBeNull();
      await fill("Password", "not it at all");
      await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
      await waitFor(() => expect(signin).toHaveBeenCalledTimes(i + 1));
    }
    await screen.findByText("The bot check is off in this build.");
    await fill("Password", MOCK_USER.password);
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
    await heading("Home");
    expect(signin.mock.calls.map((call) => call[2])).toEqual([undefined, undefined, undefined, DUMMY_TOKEN]);
  });

  it("signs in, shows credits, and signs out", async () => {
    await renderCloud("/account");
    await heading("Sign in");
    await fill("Email", MOCK_USER.email);
    await fill("Password", "not it at all");
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
    expect((await screen.findByRole("alert")).textContent).toContain("is not right");
    await fill("Password", MOCK_USER.password);
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
    // Back where the person was headed.
    await heading("Account");
    await waitFor(() => expect(screen.getAllByText("100 credits").length).toBeGreaterThan(0));
    await userEvent.click(screen.getByRole("button", { name: "Sign out" }));
    await heading("Sign in");
  });

  it("sells credit packs only when the API offers them, and leaves for the payment page", async () => {
    const off = await renderCloud("/account", { signedIn: true });
    await heading("Account");
    await waitFor(() => expect(screen.getAllByText("100 credits").length).toBeGreaterThan(0));
    expect(screen.queryByRole("heading", { name: "Buy credits" })).toBeNull();
    off.unmount();

    await renderCloud("/account", { signedIn: true, selling: true });
    await heading("Buy credits");
    await userEvent.click(screen.getByRole("button", { name: "1,000 credits for $10.00" }));
    await waitFor(() => expect(goTo).toHaveBeenCalledWith("/account?checkout=returned"));
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("says what is owed, and on the way back that the credits are coming", async () => {
    await renderCloud("/account?checkout=returned", { signedIn: true, owed: 460 });
    await screen.findByText(/460 credits owed/);
    expect(screen.getByRole("status").textContent).toContain("If your payment went through");
  });

  it("keeps nothing Dodo adds to the way back, however it adds it", () => {
    for (const added of ["&payment_id=pay_1&status=succeeded&email=me%40example.com", "?payment_id=pay_1&email=me%40example.com"]) {
      expect(cleanedReturn(`?checkout=returned${added}`)).toBe("?checkout=returned");
    }
    expect(cleanedReturn("?email=me%40example.com")).toBe("");
    expect(cleanedReturn("?checkout=returned")).toBeNull();
    expect(cleanedReturn("")).toBeNull();
  });

  it("resets a forgotten password", async () => {
    const { mock } = await renderCloud("/forgot");
    await heading("Forgot your password?");
    await fill("Email", MOCK_USER.email);
    await userEvent.click(screen.getByRole("button", { name: "Send the link" }));
    await screen.findByRole("status");
    expect(mock.mail[0].kind).toBe("reset");
  });

  it("chooses a new password from the link", async () => {
    const mock = createMockCloud();
    mock.handle({ method: "POST", path: "/api/auth/forgot", session: null, body: { email: MOCK_USER.email } });
    const { services } = await renderCloud(mock.mail[0].path, { mock });
    await heading("Choose a new password");
    await fill("New password", "another long one");
    await userEvent.click(screen.getByRole("button", { name: "Save the password" }));
    await heading("Sign in");
    expect(screen.getByRole("status").textContent).toContain("password is changed");
    await services.api.signin(MOCK_USER.email, "another long one");
  });

  it("deletes the account only after asking", async () => {
    const { services } = await renderCloud("/account", { signedIn: true });
    await heading("Account");
    await userEvent.click(screen.getByRole("button", { name: "Delete account…" }));
    await userEvent.click(screen.getByRole("button", { name: "Keep my account" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Delete account…" }));
    await fill("Your password", "not it at all");
    await userEvent.click(screen.getByRole("button", { name: "Delete my account" }));
    expect((await screen.findByRole("alert")).textContent).toContain("password is not right");
    await fill("Your password", MOCK_USER.password);
    await userEvent.click(screen.getByRole("button", { name: "Delete my account" }));
    await heading("Sign in");
    expect(screen.getByRole("status").textContent).toContain("deleted");
    await expect(services.api.me()).resolves.toBeNull();
  });

  it("downloads the account's data as a file", async () => {
    const saved: Blob[] = [];
    URL.createObjectURL = vi.fn((blob: Blob) => (saved.push(blob), "blob:data"));
    URL.revokeObjectURL = vi.fn();
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
      expect(this.download).toBe("clipkit-data.json");
    });
    await renderCloud("/account", { signedIn: true });
    await heading("Account");
    await userEvent.click(screen.getByRole("button", { name: "Download my data" }));
    await waitFor(() => expect(click).toHaveBeenCalledTimes(1));
    const text = await new Promise<string>((done) => {
      const reader = new FileReader();
      reader.onload = () => done(String(reader.result));
      reader.readAsText(saved[0]);
    });
    expect(JSON.parse(text)).toMatchObject({ account: { email: MOCK_USER.email } });
    click.mockRestore();
  });

  it("goes back to sign in when the session ends", async () => {
    const { mock, services } = await renderCloud("/account", { signedIn: true });
    await heading("Account");
    mock.expireSessions();
    await expect(services.api.credits()).rejects.toMatchObject({ status: 401 });
    await heading("Sign in");
    expect(screen.getByRole("status").textContent).toContain("session has ended");
  });
});
