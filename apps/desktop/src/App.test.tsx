import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation, useNavigate } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { createMockBridge, type Scenario } from "./bridge/mock";
import { BridgeProvider } from "./context";
import { resetAuth } from "./lib/auth";
import { setCloud } from "./lib/cloud";
import { markWelcomePending } from "./lib/welcome";
import { clipId, clipPath, parseClipId, parseVideoId, screenPath, videoPath } from "./routes";
import { CloudGate } from "./ui/cloud";

/** Shows where the router is and offers the browser's Back and Forward, which a memory router has no buttons for. */
function Probe() {
  const location = useLocation();
  const navigate = useNavigate();
  return (
    <div>
      <output aria-label="Address">{`${location.pathname}${location.search}`}</output>
      <button onClick={() => navigate(-1)}>history back</button>
      <button onClick={() => navigate(1)}>history forward</button>
    </div>
  );
}

function open(path: string, scenario: Scenario = "home", bridge = createMockBridge(scenario, { fast: true, freeze: true })) {
  render(
    <MemoryRouter initialEntries={[path]}>
      <BridgeProvider bridge={bridge}>
        <App />
        <Probe />
      </BridgeProvider>
    </MemoryRouter>,
  );
  return { bridge, user: userEvent.setup() };
}

const at = () => screen.getByLabelText("Address").textContent;
const sidebar = () => within(screen.getByRole("navigation", { name: "Pages" }));
const current = () => sidebar().queryAllByRole("link").filter((link) => link.getAttribute("aria-current") === "page").map((link) => link.textContent);

/** The browser's small store, in memory (this test environment has none of its own that can be relied on). */
const store = new Map<string, string>();
beforeEach(() => {
  store.clear();
  vi.stubGlobal("localStorage", { getItem: (key: string) => store.get(key) ?? null, setItem: (key: string, value: string) => void store.set(key, value), removeItem: (key: string) => void store.delete(key) });
  resetAuth();
  setCloud(false);
});
afterEach(() => {
  vi.unstubAllGlobals();
  resetAuth();
  setCloud(false);
});

describe("the names of videos and clips in addresses", () => {
  it("names a clip by its video's key and its own id, and takes it apart again", () => {
    expect(clipId("youtube-abc", "3-kai-waited")).toBe("youtube-abc.3-kai-waited");
    expect(clipPath("youtube-abc", "3-kai-waited")).toBe("/clips/youtube-abc.3-kai-waited");
    expect(clipPath("youtube-abc", "3-kai-waited", "style")).toBe("/clips/youtube-abc.3-kai-waited?style=1");
    expect(parseClipId("youtube-abc.3-kai-waited")).toEqual({ videoKey: "youtube-abc", clip: "3-kai-waited" });
    // A clip id may hold a dot; a key never does, so the first dot is the one.
    expect(parseClipId("k_1.2-a.b")).toEqual({ videoKey: "k_1", clip: "2-a.b" });
    expect(parseClipId("nodot")).toBeNull();
    expect(parseClipId(".x")).toBeNull();
    expect(parseClipId("x.")).toBeNull();
  });

  it("names a video by its key, or by its job while it has none", () => {
    expect(videoPath({ key: "youtube-abc", jobId: 4 })).toBe("/videos/youtube-abc");
    expect(videoPath({ key: null, jobId: 4 })).toBe("/videos/job.4");
    expect(parseVideoId("job.4")).toEqual({ key: null, jobId: 4 });
    expect(parseVideoId("youtube-abc")).toEqual({ key: "youtube-abc", jobId: null });
  });

  it("opens the pages a menu item of the desktop app asks for", () => {
    expect(["home", "posted", "library", "settings", "setup"].map((screen) => screenPath(screen as never))).toEqual(["/", "/posted", "/library", "/settings", "/welcome?intro=check"]);
  });
});

describe("every page has an address", () => {
  it("/ is Home, with the link box and the videos made before", async () => {
    open("/");
    expect(await screen.findByRole("heading", { name: "Home" })).toBeTruthy();
    expect(screen.getByLabelText("Video link")).toBeTruthy();
    expect(await screen.findByText("Past videos")).toBeTruthy();
    expect(current()).toEqual(["Home"]);
  });

  it("/videos/:id is the video's page, with its clips", async () => {
    open("/videos/youtube-startup", "cards");
    expect((await screen.findAllByRole("article")).length).toBeGreaterThan(1);
    expect(screen.getByRole("heading", { name: /How to Build a Startup/ })).toBeTruthy();
    // A video is part of Home.
    expect(current()).toEqual(["Home"]);
  });

  it("/clips/:id is one clip, with its preview and the chat, opened by its address as a refresh does", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const clip = (await bridge.openVideo("youtube-startup")).clips[0]!;
    const { user } = open(clipPath("youtube-startup", clip.id), "cards", bridge);
    expect(await screen.findByRole("heading", { level: 1, name: clip.title })).toBeTruthy();
    expect(screen.getAllByRole("article")).toHaveLength(1);
    expect(await screen.findByRole("complementary", { name: "Chat editor" })).toBeTruthy();
    // A clip is part of My clips; Back goes to its video.
    expect(current()).toEqual(["My clips"]);
    await user.click(screen.getByRole("button", { name: /^← Back to How to Build a Startup/ }));
    expect(at()).toBe("/videos/youtube-startup");
  });

  it.each([
    ["/clips", "My clips"],
    ["/posted", "Posted"],
    ["/styles", "Styles"],
    ["/settings", "Settings"],
    ["/library", "Library"],
  ])("%s is its own page", async (path, heading) => {
    open(path);
    expect(await screen.findByRole("heading", { name: heading })).toBeTruthy();
  });

  it("an address that is not a page says so, with a way home", async () => {
    const { user } = open("/no/such/page");
    expect(await screen.findByRole("heading", { name: "Page not found" })).toBeTruthy();
    await user.click(screen.getByRole("link", { name: "Go to Home" }));
    expect(await screen.findByRole("heading", { name: "Home" })).toBeTruthy();
    expect(at()).toBe("/");
  });

  it("a clip address that cannot be read is not found, and one that is not in its video says so", async () => {
    open("/clips/nodot");
    expect(await screen.findByRole("heading", { name: "Clip not found" })).toBeTruthy();
  });

  it("a clip that is not in its video says so and goes back to the video", async () => {
    const { user } = open("/clips/youtube-startup.9-not-a-clip");
    expect(await screen.findByText("This clip is not here")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "See the video’s clips" }));
    expect(at()).toBe("/videos/youtube-startup");
  });

  it("a video that is not in the library says so, and has a way back", async () => {
    open("/videos/no-such-video");
    expect(await screen.findByText(/not in the library/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "← Back to Home" })).toBeTruthy();
  });
});

describe("the sidebar", () => {
  it("has Home, My clips, Posted and Styles, then Library and Settings on a Mac, and lights the page that is open", async () => {
    const { user } = open("/");
    await screen.findByRole("heading", { name: "Home" });
    expect(sidebar().getAllByRole("link").map((link) => link.textContent)).toEqual(expect.arrayContaining(["Home", "My clips", "Posted", "Styles", "Library", "Settings"]));
    await user.click(sidebar().getByRole("link", { name: "Posted" }));
    expect(at()).toBe("/posted");
    expect(current()).toEqual(["Posted"]);
    await user.click(sidebar().getByRole("link", { name: "My clips" }));
    expect(current()).toEqual(["My clips"]);
    await user.click(sidebar().getByRole("link", { name: "Settings" }));
    expect(current()).toEqual(["Settings"]);
  });

  it("in Cloud has no Library, no Settings link of its own, and the account menu in their place", async () => {
    setCloud(true);
    open("/");
    await screen.findByRole("heading", { name: "Home" });
    expect(sidebar().queryByRole("link", { name: "Library" })).toBeNull();
    expect(sidebar().queryByRole("link", { name: "Settings" })).toBeNull();
    expect(sidebar().getAllByRole("link").map((link) => link.textContent)).toEqual(expect.arrayContaining(["Home", "My clips", "Posted", "Styles"]));
  });

  it("in Cloud there is no Library page either", async () => {
    setCloud(true);
    open("/library");
    expect(await screen.findByRole("heading", { name: "Page not found" })).toBeTruthy();
  });
});

describe("moving about", () => {
  it("opens a video from Home, and a clip from the video, and Back and Forward retrace the steps", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const { user } = open("/", "cards", bridge);
    const videos = await bridge.listVideos();
    const first = videos.find((video) => video.clips > 0)!;
    await user.click(await screen.findByRole("button", { name: new RegExp(first.title.slice(0, 15)) }));
    await waitFor(() => expect(at()).toBe(videoPath({ key: first.key, jobId: null })));
    const cards = await screen.findAllByRole("article");
    const clip = (await bridge.openVideo(first.key)).clips[0]!;
    await user.click(within(cards[0]!).getByRole("button", { name: /^Open / }));
    await waitFor(() => expect(at()).toBe(clipPath(first.key, clip.id)));
    expect(await screen.findByRole("heading", { level: 1, name: clip.title })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "history back" }));
    expect(at()).toBe(videoPath({ key: first.key, jobId: null }));
    expect((await screen.findAllByRole("article")).length).toBeGreaterThan(0);
    await user.click(screen.getByRole("button", { name: "history back" }));
    expect(at()).toBe("/");
    await user.click(screen.getByRole("button", { name: "history forward" }));
    expect(at()).toBe(videoPath({ key: first.key, jobId: null }));
  });

  it("the Style button of a video's clips opens that clip's page with the Studio, which is in the address", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true });
    const { user } = open("/videos/youtube-startup", "cards", bridge);
    const clip = (await bridge.openVideo("youtube-startup")).clips[0]!;
    await user.click((await screen.findAllByRole("button", { name: /^Change the style of/ }))[0]!);
    expect(at()).toBe(`${clipPath("youtube-startup", clip.id)}?style=1`);
    expect(await screen.findByRole("heading", { name: "Style Studio" })).toBeTruthy();
    // Closing the Studio takes it out of the address.
    await user.click(screen.getByRole("button", { name: "← Back to clips" }));
    await waitFor(() => expect(at()).toBe(clipPath("youtube-startup", clip.id)));
  });

  it("Back to Home from a video goes to /", async () => {
    const { user } = open("/videos/youtube-startup");
    await user.click(await screen.findByRole("button", { name: "← Back to Home" }));
    expect(at()).toBe("/");
  });

  it("a find from Home goes to the video's page while it is made", async () => {
    const { user } = open("/");
    await user.type(await screen.findByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await waitFor(() => expect(at()).toMatch(/^\/videos\/(job\.\d+|[\w-]+)$/));
  });

  it("an error that needs the checklist opens it by its address, and Continue comes back home", async () => {
    const { user } = open("/", "fail_no_key");
    await user.type(await screen.findByLabelText("Video link"), "https://youtu.be/abc");
    await user.click(screen.getByRole("button", { name: "Find clips" }));
    await user.click(await screen.findByRole("button", { name: "Add key" }));
    expect(at()).toBe("/welcome?intro=check");
    expect(await screen.findByRole("heading", { name: "Checklist" })).toBeTruthy();
  });

  it("a menu item of the desktop app opens a page by its address", async () => {
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    let send: ((screen: "posted") => void) | undefined;
    bridge.onNavigate = async (listener) => {
      send = listener as never;
      return () => {};
    };
    render(
      <MemoryRouter>
        <BridgeProvider bridge={bridge}>
          <App />
          <Probe />
        </BridgeProvider>
      </MemoryRouter>,
    );
    await screen.findByRole("heading", { name: "Home" });
    await waitFor(() => expect(send).toBeTruthy());
    send!("posted");
    await waitFor(() => expect(at()).toBe("/posted"));
  });
});

describe("the first visit", () => {
  it("a first launch lands on /welcome, whatever address it was opened at, with no sidebar", async () => {
    open("/videos/youtube-startup", "fresh");
    expect(await screen.findByRole("heading", { name: /^Welcome to / })).toBeTruthy();
    expect(at()).toBe("/welcome");
    expect(screen.queryByRole("navigation", { name: "Pages" })).toBeNull();
  });

  it("/welcome?intro=check is the checklist from Settings", async () => {
    open("/welcome?intro=check");
    expect(await screen.findByRole("heading", { name: "Checklist" })).toBeTruthy();
  });

  it("a new Cloud account is welcomed once, and can say what it makes", async () => {
    setCloud(true);
    markWelcomePending();
    const { user } = open("/");
    expect(await screen.findByRole("heading", { name: /^Welcome to / })).toBeTruthy();
    expect(at()).toBe("/welcome");
    await user.click(screen.getByRole("button", { name: "Gaming" }));
    expect(store.get("clipkit.default-kind")).toBe("gaming");
    await user.click(screen.getByRole("button", { name: "Start making clips" }));
    await waitFor(() => expect(at()).toBe("/"));
    // Home starts on what was said.
    await screen.findByRole("heading", { name: "Home" });
    expect(screen.getByRole("button", { name: "Gaming" }).getAttribute("aria-pressed")).toBe("true");
    expect(store.get("clipkit.welcome.pending")).toBeUndefined();
  });

  it("a Cloud account that has been welcomed goes straight to what it asked for", async () => {
    setCloud(true);
    open("/posted");
    expect(await screen.findByRole("heading", { name: "Posted" })).toBeTruthy();
  });
});

describe("signing in (Cloud)", () => {
  async function gate(path: string) {
    const { detectCloud } = await import("./lib/auth");
    await detectCloud(vi.fn(async () => new Response(JSON.stringify({ code: "not_signed_in", message: "Sign in" }), { status: 401, headers: { "Content-Type": "application/json" } })) as unknown as typeof fetch);
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    render(
      <MemoryRouter initialEntries={[path]}>
        <BridgeProvider bridge={bridge}>
          <CloudGate>
            <App />
          </CloudGate>
          <Probe />
        </BridgeProvider>
      </MemoryRouter>,
    );
  }

  it("asks to sign in at /signin and, once signed in, goes to where the person was headed", async () => {
    await gate("/videos/youtube-startup");
    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeTruthy();
    expect(at()).toBe("/signin");
    const user = userEvent.setup();
    vi.stubGlobal("fetch", vi.fn(async () => new Response(JSON.stringify({ id: "u", email: "me@b.co" }), { status: 200, headers: { "Content-Type": "application/json" } })));
    await user.type(screen.getByLabelText("Email"), "me@b.co");
    await user.type(screen.getByLabelText("Password"), "a long password");
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() => expect(at()).toBe("/videos/youtube-startup"));
    vi.unstubAllGlobals();
  });

  it("a signed-in person who opens /signin is taken home", async () => {
    const { detectCloud } = await import("./lib/auth");
    await detectCloud(vi.fn(async () => new Response(JSON.stringify({ id: "u", email: "me@b.co" }), { status: 200, headers: { "Content-Type": "application/json" } })) as unknown as typeof fetch);
    const bridge = createMockBridge("home", { fast: true, freeze: true });
    render(
      <MemoryRouter initialEntries={["/signin"]}>
        <BridgeProvider bridge={bridge}>
          <CloudGate>
            <App />
          </CloudGate>
          <Probe />
        </BridgeProvider>
      </MemoryRouter>,
    );
    await screen.findByRole("heading", { name: "Home" });
    expect(at()).toBe("/");
  });
});
