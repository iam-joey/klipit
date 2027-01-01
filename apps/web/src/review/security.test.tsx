// Security review of the Cloud website. Each test states what must hold; a failure is a finding in SECURITY-REVIEW-lane4.md.
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { BrowserRouter, MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createCloudApi, readJob } from "../bridge/cloudApi";
import { createMockCloud, MOCK_USER, type MockCloud } from "../bridge/cloudMock";
import { PartError, uploadVideo, type PartTransport } from "../bridge/cloudUpload";
import { CloudApp } from "../cloud/CloudApp";
import { ErrorBoundary } from "../cloud/ErrorBoundary";
import { startMonitoring } from "../cloud/monitoring";
import { createServices, ServicesProvider, type Services } from "../cloud/services";
import { SessionProvider } from "../cloud/session";

const sentry = vi.hoisted(() => ({ init: vi.fn() }));
vi.mock("@sentry/react", () => ({ init: sentry.init, breadcrumbsIntegration: () => ({ name: "Breadcrumbs" }), reactErrorHandler: () => () => {} }));

/** Node's own `localStorage` hides jsdom's. */
const kept = new Map<string, string>();
const storage = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) };

beforeEach(() => {
  kept.clear();
  vi.stubGlobal("localStorage", storage);
  window.history.replaceState(null, "", "/");
});

const everything = () => [...kept].flat().join("\n");
const video = (name: string) => new File([new Uint8Array(3000)], name, { type: "video/mp4" });
/** A part that never arrives: the upload stays half done. */
const stuck: PartTransport = () => new Promise(() => {});

async function signedIn(mock: MockCloud, transport: PartTransport = stuck): Promise<Services> {
  const services = createServices({ fetch: mock.fetch, transport, pollMs: 20 });
  await services.api.signin(MOCK_USER.email, MOCK_USER.password);
  return services;
}

function open(services: Services, path: string) {
  return render(
    <ServicesProvider services={services}>
      <MemoryRouter initialEntries={[path]}>
        <SessionProvider>
          <CloudApp />
        </SessionProvider>
      </MemoryRouter>
    </ServicesProvider>,
  );
}

describe("what goes to Sentry (W8, L1)", () => {
  it("M1: an upload's breadcrumb names neither the file nor the account", () => {
    startMonitoring("https://key@sentry.test/1");
    const { beforeBreadcrumb } = sentry.init.mock.calls.at(-1)![0] as { beforeBreadcrumb: (b: object) => { data?: { url?: string } } | null };
    // What the SDK records for every XMLHttpRequest part upload (breadcrumbsIntegration, `xhr` is on).
    const url = "https://acct.r2.cloudflarestorage.com/clipkit-files/u/9f1c22ab/uploads/77aa/My-Divorce-Hearing.mp4?partNumber=1&X-Amz-Signature=abc";
    const sent = JSON.stringify(beforeBreadcrumb({ category: "xhr", data: { method: "PUT", url, status_code: 200 } }));
    expect(sent).not.toContain("My-Divorce-Hearing");
    expect(sent).not.toContain("9f1c22ab");
  });
});

describe("what the browser keeps (I6)", () => {
  it("M2: presigned part links are not written to localStorage", async () => {
    const mock = createMockCloud({ partSize: 1000 });
    const api = createCloudApi({ fetch: mock.fetch });
    await api.signin(MOCK_USER.email, MOCK_USER.password);
    const failing: PartTransport = () => Promise.reject(new PartError(400));
    await uploadVideo(video("talk.mp4"), { api, userId: "u", transport: failing, storage }, { signal: new AbortController().signal, onStatus: () => {} }).catch(() => {});
    expect(everything()).not.toContain("X-Amz-");
  });

  async function halfUpload() {
    const services = await signedIn(createMockCloud({ partSize: 1000 }));
    open(services, "/");
    await userEvent.upload(await screen.findByLabelText("Video file"), video("My-Divorce-Hearing.mp4"));
    await waitFor(() => expect(kept.size).toBeGreaterThan(0));
    await userEvent.click(screen.getByRole("link", { name: "Account" }));
    // (The page's code is fetched when it is first opened.)
    await screen.findByRole("heading", { name: "Account" });
  }

  it("M2: after sign out nothing on this browser names the file or can write to the upload", async () => {
    await halfUpload();
    await userEvent.click(screen.getByRole("button", { name: "Sign out" }));
    await screen.findByRole("heading", { name: "Sign in" });
    expect(everything()).not.toContain("My-Divorce-Hearing");
    expect(everything()).not.toContain("/parts/");
  });

  it("M2: after the account is deleted nothing of the upload is left", async () => {
    await halfUpload();
    await userEvent.click(screen.getByRole("button", { name: "Delete account…" }));
    await userEvent.type(screen.getByLabelText("Your password"), MOCK_USER.password);
    await userEvent.click(screen.getByRole("button", { name: "Delete my account" }));
    await screen.findByRole("heading", { name: "Sign in" });
    expect(everything()).not.toContain("My-Divorce-Hearing");
    expect(everything()).not.toContain("/parts/");
  });
});

describe("account screens", () => {
  it("L1: closing the delete box forgets the typed password", async () => {
    open(await signedIn(createMockCloud()), "/account");
    await userEvent.click(await screen.findByRole("button", { name: "Delete account…" }));
    await userEvent.type(screen.getByLabelText("Your password"), MOCK_USER.password);
    await userEvent.click(screen.getByRole("button", { name: "Keep my account" }));
    await userEvent.click(screen.getByRole("button", { name: "Delete account…" }));
    expect((screen.getByLabelText("Your password") as HTMLInputElement).value).toBe("");
  });

  it("L2: a reset link for another account does not leave this one signed in behind a signed-out screen", async () => {
    const mock = createMockCloud();
    mock.addUser("other@example.com", "a long enough one", true);
    const services = await signedIn(mock);
    await services.api.forgot("other@example.com", "t");
    open(services, mock.mail.at(-1)!.path);
    await userEvent.type(await screen.findByLabelText("New password"), "another long password");
    await userEvent.click(screen.getByRole("button", { name: "Save the password" }));
    await screen.findByText("Your password is changed. Sign in with the new one.");
    expect(await services.api.me()).toBeNull();
  });

  it("L3: a link to //another.host does not break the page after sign in", async () => {
    window.history.replaceState(null, "", `${window.location.origin}//evil.example/x`);
    const services = createServices({ fetch: createMockCloud().fetch });
    vi.spyOn(console, "error").mockImplementation(() => {});
    render(
      <ErrorBoundary>
        <ServicesProvider services={services}>
          <BrowserRouter>
            <SessionProvider>
              <CloudApp />
            </SessionProvider>
          </BrowserRouter>
        </ServicesProvider>
      </ErrorBoundary>,
    );
    await userEvent.type(await screen.findByLabelText("Email"), MOCK_USER.email);
    await userEvent.type(screen.getByLabelText("Password"), MOCK_USER.password);
    await userEvent.click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Sign in" })).toBeNull());
    expect(window.location.host).not.toBe("evil.example");
    expect(screen.queryByText("Something went wrong")).toBeNull();
  });
});

describe("what comes from the API", () => {
  it("L4: a backslash address is not taken for a path", () => {
    const clip = { n: 1, title: "x", seconds: 1, previewUrl: "/\\evil.example/a.mp4", downloadUrl: "/\\evil.example/a.mp4" };
    expect(readJob({ status: "done", clips: [clip] }).clips).toHaveLength(0);
  });
});

describe("uploads", () => {
  it("L5: cancelling while the upload is being made does not leave it on the server", async () => {
    const mock = createMockCloud();
    const api = createCloudApi({ fetch: mock.fetch });
    await api.signin(MOCK_USER.email, MOCK_USER.password);
    const stop = new AbortController();
    const abortUpload = vi.fn(api.abortUpload);
    const createUpload: typeof api.createUpload = async (file) => {
      const made = await api.createUpload(file);
      stop.abort(); // Cancel is pressed while the answer is on its way.
      return made;
    };
    const deps = { api: { ...api, createUpload, abortUpload }, userId: "u", transport: stuck, storage };
    await uploadVideo(video("talk.mp4"), deps, { signal: stop.signal, onStatus: () => {} }).catch(() => {});
    expect(abortUpload).toHaveBeenCalled();
  });
});
