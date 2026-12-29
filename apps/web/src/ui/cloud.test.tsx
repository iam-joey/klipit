import { act, render as plainRender, screen, waitFor, within } from "@testing-library/react";
import type { ReactElement } from "react";
import { MemoryRouter } from "react-router-dom";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ask } from "../bridge/http";
import { createMockBridge } from "../bridge/mock";
import { App } from "../App";
import { BridgeProvider, DownloadsProvider } from "../context";
import { authState, detectCloud, explain, handleUnauthorized, resetAuth, validate } from "../lib/auth";
import { has, isCloud, setCloud } from "../lib/cloud";
import { fixesFor } from "../lib/fixes";
import { setWeb } from "../lib/platform";
import { isDenied, resetToken } from "../lib/token";
import { jobView, steps } from "../test-jobs";
import { Settings } from "../screens/Settings";
import { ExportDialog } from "../screens/results/ExportDialog";
import { JobList } from "../screens/home/JobList";
import { AccountMenu, CloudGate, SignInScreen } from "./cloud";

/** Every page lives at an address, so everything that has a link or a gate is shown inside a router. */
const render = (ui: ReactElement, path = "/") => plainRender(<MemoryRouter initialEntries={[path]}>{ui}</MemoryRouter>);

const reply = (status: number, body: unknown, type = "application/json") =>
  new Response(typeof body === "string" ? body : JSON.stringify(body), { status, headers: { "Content-Type": type } });

beforeEach(() => {
  resetAuth();
  resetToken();
});
afterEach(() => {
  vi.unstubAllGlobals();
  resetAuth();
  setWeb(false);
});

describe("cloud detection (GET /auth/me)", () => {
  const probe = (response: Response | Error) => vi.fn(async () => (response instanceof Error ? Promise.reject(response) : response)) as unknown as typeof fetch;

  it("200 with an email: cloud, signed in", async () => {
    expect(await detectCloud(probe(reply(200, { id: "u1", email: "a@b.co" })))).toEqual({ kind: "signed-in", email: "a@b.co" });
    expect(isCloud()).toBe(true);
  });

  it("401 with JSON: cloud, sign-in page (and whether invites are needed up front)", async () => {
    expect(await detectCloud(probe(reply(401, { code: "not_signed_in", message: "x" })))).toEqual({ kind: "signed-out", inviteRequired: false });
    expect(isCloud()).toBe(true);
    expect(await detectCloud(probe(reply(401, { invite_required: true })))).toEqual({ kind: "signed-out", inviteRequired: true });
  });

  it("404, a self-hosted server's own page, a 401 that is not JSON, or no answer: self-hosted, not cloud", async () => {
    for (const response of [reply(404, "nope", "text/plain"), reply(200, "<!doctype html>", "text/html"), reply(401, "no", "text/plain"), new Error("offline")]) {
      setCloud(true);
      expect((await detectCloud(probe(response))).kind).toBe("self-hosted");
      expect(isCloud()).toBe(false);
    }
  });
});

describe("sign-in form checks", () => {
  it("asks for a real email, a 10-character password to sign up, any password to sign in", () => {
    expect(validate("signin", "nope", "x")).toMatch(/email/);
    expect(validate("signup", "a@b.co", "short")).toMatch(/at least 10/);
    expect(validate("signin", "a@b.co", "short")).toBeNull();
    expect(validate("signin", "a@b.co", "")).toMatch(/password/);
    expect(validate("signup", " a@b.co ", "long enough pw")).toBeNull();
  });

  it("turns the gateway's refusals into plain sentences", () => {
    expect(explain("signin", 401, null).message).toMatch(/do not match/);
    expect(explain("signup", 409, null).message).toMatch(/already an account/);
    expect(explain("signin", 429, null).message).toMatch(/Too many/);
    expect(explain("signup", 400, { code: "invite_required", message: "An invite code is needed." })).toMatchObject({ needsInvite: true, message: "An invite code is needed." });
    expect(explain("signup", 403, { code: "bad_invite", message: "That invite code is not valid." }).needsInvite).toBe(true);
    expect(explain("signin", 500, null).message).toMatch(/their side|its side|our side|on its side/);
  });
});

describe("the gateway's own error bodies (crates/cloud/src/routes.rs)", () => {
  const gateway = (code: string, message: string) => ({ code, message, fix: null, subject: null, detail: null });
  it("a missing or wrong invite code shows the invite field; the other codes read in plain words", () => {
    const missing = explain("signup", 403, gateway("invite_required", "Clipkit is invite-only for now. Enter your invite code."));
    expect(missing).toMatchObject({ needsInvite: true, message: "Clipkit is invite-only for now. Enter your invite code." });
    expect(explain("signup", 403, gateway("invite_required", "That invite code is not right.")).needsInvite).toBe(true);
    expect(explain("signup", 403, gateway("bad_input", "Sign-ups are closed."))).toMatchObject({ needsInvite: false, message: "Sign-ups are closed." });
    expect(explain("signup", 409, gateway("bad_input", "There is an account with that email already. Sign in instead.")).message).toMatch(/already an account/);
    expect(explain("signup", 400, gateway("bad_input", "Use a password of at least 10 characters.")).message).toBe("Use a password of at least 10 characters.");
    expect(explain("signin", 401, gateway("not_signed_in", "The email or the password is not right.")).message).toMatch(/do not match/);
    expect(explain("signin", 429, gateway("busy", "Too many sign-in attempts. Wait a few minutes and try again.")).message).toMatch(/Too many tries/);
    expect(explain("signin", 502, gateway("service_down", "Your Clipkit session is not answering.")).message).toMatch(/problem on its side/);
    expect(explain("signin", 503, gateway("service_down", "x")).message).toMatch(/problem on its side/);
  });
  it("GET /auth/me with invite_required shows the invite field up front", async () => {
    const probe = vi.fn(async () => reply(401, { ...gateway("not_signed_in", "Sign in to use Clipkit."), invite_required: true })) as unknown as typeof fetch;
    expect(await detectCloud(probe)).toEqual({ kind: "signed-out", inviteRequired: true });
  });
});

describe("SignInScreen", () => {
  const fill = async (user: ReturnType<typeof userEvent.setup>, email: string, password: string) => {
    await user.type(screen.getByLabelText("Email"), email);
    await user.type(screen.getByLabelText("Password"), password);
  };

  it("checks the form before sending anything", async () => {
    const user = userEvent.setup();
    const sent = vi.fn();
    vi.stubGlobal("fetch", sent);
    render(<SignInScreen />);
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/email address/);
    await user.click(screen.getByRole("button", { name: "Create an account" }));
    expect(screen.queryByRole("alert")).toBeNull();
    await fill(user, "a@b.co", "short");
    await user.click(screen.getByRole("button", { name: "Create account" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/at least 10/);
    expect(sent).not.toHaveBeenCalled();
  });

  it("signs in: sends the login, then the gate shows the app", async () => {
    const user = userEvent.setup();
    const sent = vi.fn(async () => reply(200, { id: "u1", email: "a@b.co" }));
    vi.stubGlobal("fetch", sent);
    await detectCloud(vi.fn(async () => reply(401, { code: "not_signed_in" })) as unknown as typeof fetch);
    render(<CloudGate><p>the app</p></CloudGate>);
    expect(screen.queryByText("the app")).toBeNull();
    await fill(user, "a@b.co", "correct horse");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByText("the app")).toBeTruthy();
    expect(sent).toHaveBeenCalledWith("/auth/login", expect.objectContaining({ method: "POST", body: JSON.stringify({ email: "a@b.co", password: "correct horse" }) }));
  });

  it("says plainly when the password is wrong, and shows a working state while it waits", async () => {
    const user = userEvent.setup();
    let release: (r: Response) => void = () => {};
    vi.stubGlobal("fetch", vi.fn(() => new Promise<Response>((done) => (release = done))));
    render(<SignInScreen />);
    await fill(user, "a@b.co", "wrong password");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("button", { name: "Signing in…" })).toHaveProperty("disabled", true);
    await act(async () => release(reply(401, { code: "bad_login", message: "Bad login" })));
    expect((await screen.findByRole("alert")).textContent).toBe("That email and password do not match. Check them and try again.");
    expect(screen.getByRole("button", { name: "Sign in" })).toHaveProperty("disabled", false);
  });

  it("shows the invite field when sign-up is refused for want of a code, and sends it on the next try", async () => {
    const user = userEvent.setup();
    const sent = vi
      .fn()
      .mockResolvedValueOnce(reply(403, { code: "invite_required", message: "Clipkit is invite-only for now." }))
      .mockResolvedValueOnce(reply(201, { id: "u2", email: "new@b.co" }));
    vi.stubGlobal("fetch", sent);
    render(<SignInScreen />);
    await user.click(screen.getByRole("button", { name: "Create an account" }));
    expect(screen.queryByLabelText("Invite code")).toBeNull();
    await fill(user, "new@b.co", "a long password");
    await user.click(screen.getByRole("button", { name: "Create account" }));
    expect((await screen.findByRole("alert")).textContent).toBe("Clipkit is invite-only for now.");
    await user.type(screen.getByLabelText("Invite code"), "BETA-1");
    await user.click(screen.getByRole("button", { name: "Create account" }));
    await waitFor(() => expect(authState()).toEqual({ kind: "signed-in", email: "new@b.co" }));
    expect(JSON.parse(sent.mock.calls[1][1].body)).toEqual({ email: "new@b.co", password: "a long password", invite: "BETA-1" });
    expect(sent.mock.calls[1][0]).toBe("/auth/signup");
  });

  it("shows the invite field at once when the gateway said invites are needed", () => {
    render(<SignInScreen inviteRequired />);
    return userEvent.setup().click(screen.getByRole("button", { name: "Create an account" })).then(() => expect(screen.getByLabelText("Invite code")).toBeTruthy());
  });

  it("says when Clipkit cannot be reached", async () => {
    const user = userEvent.setup();
    vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("offline")));
    render(<SignInScreen />);
    await fill(user, "a@b.co", "whatever it is");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect((await screen.findByRole("alert")).textContent).toMatch(/Cannot reach Clipkit/);
  });
});

describe("a 401 from /api", () => {
  it("in cloud goes back to the sign-in page", async () => {
    await detectCloud(vi.fn(async () => reply(200, { id: "u", email: "a@b.co" })) as unknown as typeof fetch);
    vi.stubGlobal("fetch", vi.fn(async () => reply(401, { code: "not_signed_in", message: "Sign in" })));
    render(<CloudGate><p>the app</p></CloudGate>);
    expect(screen.getByText("the app")).toBeTruthy();
    await expect(ask("list_videos")).rejects.toMatchObject({ code: "unauthorized", message: "Your session has ended." });
    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeTruthy();
    expect(screen.queryByText("the app")).toBeNull();
    expect(isDenied()).toBe(false);
  });

  it("self-hosted still goes to the token screen", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => reply(401, { code: "not_signed_in", message: "Token" })));
    await expect(ask("list_videos")).rejects.toMatchObject({ code: "unauthorized", message: "The server needs your Clipkit token." });
    expect(isDenied()).toBe(true);
    expect(authState().kind).toBe("unknown");
  });
});

describe("account menu", () => {
  it("shows the email and signs out", async () => {
    const user = userEvent.setup();
    const sent = vi.fn(async () => reply(200, {}));
    vi.stubGlobal("fetch", sent);
    await detectCloud(vi.fn(async () => reply(200, { id: "u", email: "me@b.co" })) as unknown as typeof fetch);
    render(<CloudGate><AccountMenu /><p>the app</p></CloudGate>);
    await user.click(screen.getByRole("button", { name: /me@b.co/ }));
    expect(within(screen.getByRole("menu")).getByText("me@b.co")).toBeTruthy();
    await user.click(screen.getByRole("menuitem", { name: "Sign out" }));
    expect(sent).toHaveBeenCalledWith("/auth/logout", expect.objectContaining({ method: "POST" }));
    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeTruthy();
  });

  it("is not there in self-hosted mode", () => {
    handleUnauthorized();
    render(<AccountMenu />);
    expect(screen.queryByRole("button")).toBeNull();
  });
});

describe("what Cloud hides", () => {
  const bridge = () => createMockBridge("ready", { fast: true, freeze: true });
  const inSettings = async () => {
    render(<BridgeProvider bridge={bridge()}><DownloadsProvider><Settings onOpenSetup={vi.fn()} /></DownloadsProvider></BridgeProvider>);
    await screen.findByText("Swear words");
  };

  it("Settings: model setup, export folder, machine settings, folders and the checklist are there locally", async () => {
    await inSettings();
    for (const label of ["Speech model", "Thinking model", "Export folder", "Videos made at the same time", "Where things are kept", "Checklist"]) expect(screen.getAllByText(label).length, label).toBeGreaterThan(0);
  });

  it("Settings in Cloud: none of those", async () => {
    setCloud(true);
    await inSettings();
    for (const label of ["Speech model", "Export folder", "Videos made at the same time", "Where things are kept", "Checklist"]) expect(screen.queryByText(label), label).toBeNull();
    // The model picker stays (only providers with a key are in it); typing a key does not: the operator sets those.
    expect(screen.getAllByText("Thinking model").length).toBeGreaterThan(0);
    expect(screen.queryByLabelText(/ key$/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Choose…" })).toBeNull();
    expect(screen.getByText("Swear words")).toBeTruthy();
  });

  const sizes = [{ id: "1080", label: "1080p", is_default: true, picture_fills: true }] as never;
  const exportDialog = () => render(<BridgeProvider bridge={bridge()}><ExportDialog videoKey="k" sizes={sizes} count={2} folder="/x" songs="clean" hasMusicFolder onChooseMusicFolder={vi.fn()} onExport={vi.fn()} onFolderChanged={vi.fn()} onClose={vi.fn()} /></BridgeProvider>);

  it("the export window asks where to save locally, and in Cloud only offers to export", async () => {
    const { unmount } = exportDialog();
    expect(await screen.findByText("Save to")).toBeTruthy();
    unmount();
    setCloud(true);
    exportDialog();
    expect(screen.queryByText("Save to")).toBeNull();
    expect(screen.queryByRole("button", { name: "Change…" })).toBeNull();
    expect(screen.getByRole("button", { name: "Export" })).toHaveProperty("disabled", false);
  });

  it("the sidebar has no Library (local speech models) and no checklist in Cloud, and has them locally", async () => {
    const app = () => render(<BridgeProvider bridge={bridge()}><App /></BridgeProvider>);
    const { unmount } = app();
    expect(await screen.findByRole("link", { name: "Library" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Settings" })).toBeTruthy();
    unmount();
    setCloud(true);
    app();
    await screen.findByRole("link", { name: "Styles" });
    expect(screen.queryByRole("link", { name: "Library" })).toBeNull();
  });

  it("the buttons for keys and Claude Code sign-in go too", () => {
    const problem = { code: "no_key", message: "", fix: null, subject: "deepgram", detail: null };
    const signedOut = { ...problem, code: "not_signed_in", subject: "claude" };
    expect(fixesFor(problem)).toContain("setup");
    expect(fixesFor(signedOut)).toContain("sign_in");
    setCloud(true);
    expect(fixesFor(problem)).not.toContain("setup");
    expect(fixesFor(signedOut)).toEqual(["retry"]);
    expect(has("localPaths")).toBe(false);
  });
});

describe("waiting for a free slot", () => {
  it("a job in that state says so with its place, and an ordinary line still reads as before", () => {
    const slot = jobView({ id: 1, state: "running", steps: steps(0, true), slot_wait: { position: 2 } });
    const line = jobView({ id: 2, state: "queued", steps: steps(0, true), waiting: { place: 2, behind: "x" } });
    render(<JobList jobs={[slot, line]} onOpen={vi.fn()} />);
    expect(screen.getByText("Waiting for a free slot (2nd in line)")).toBeTruthy();
    expect(screen.getByText("Waiting · 2nd in line")).toBeTruthy();
  });
});

describe("the worker's slot_wait on a job", () => {
  it("is read from slot_wait.position, also for a job that is running", async () => {
    const { slotPlace, isWaiting, waitingText } = await import("../lib/results");
    const job = jobView({ id: 1, state: "running", steps: steps(0, true), waiting: null, slot_wait: { position: 3 } });
    expect(slotPlace(job)).toBe(3);
    expect(isWaiting(job)).toBe(true);
    expect(waitingText(job)).toMatch(/Waiting for a free slot \(3rd in line\)/);
    expect(slotPlace(jobView({ id: 2, state: "running", steps: steps(1, false), slot_wait: null }))).toBeNull();
    expect(slotPlace(jobView({ id: 3, state: "running", steps: steps(1, false) }))).toBeNull();
  });
});
