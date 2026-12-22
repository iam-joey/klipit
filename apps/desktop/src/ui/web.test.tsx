import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { BridgeProvider, DownloadsProvider } from "../context";
import { askPath } from "../lib/askPath";
import { fileUrl, setWeb, versioned } from "../lib/platform";
import { notifyUnauthorized, resetToken } from "../lib/token";
import { Settings } from "../screens/Settings";
import { FileDrop } from "../screens/home/FileDrop";
import { PathDialog, Reveal, TokenGate } from "./web";

beforeEach(() => resetToken());
afterEach(() => setWeb(false));

describe("web: platform helpers", () => {
  it("builds file and download addresses, and adds a version to either kind of address", () => {
    expect(fileUrl("/a/b.mp4", true)).toBe("/api/file?path=%2Fa%2Fb.mp4&download=1");
    expect(versioned("/api/file?path=x", 3)).toBe("/api/file?path=x&v=3");
    expect(versioned("asset://localhost/x", 3)).toBe("asset://localhost/x?v=3");
  });
});

describe("web: token screen", () => {
  it("shows the app until a request is refused, then asks for the token and goes to /?token=", async () => {
    const user = userEvent.setup();
    const assign = vi.fn();
    vi.stubGlobal("location", { ...window.location, assign });
    render(<TokenGate><p>the app</p></TokenGate>);
    expect(screen.getByText("the app")).toBeTruthy();
    notifyUnauthorized();
    expect(await screen.findByText("Paste your Clipkit token")).toBeTruthy();
    await user.type(screen.getByLabelText("Clipkit token"), "a b");
    await user.click(screen.getByRole("button", { name: "Open Clipkit" }));
    expect(assign).toHaveBeenCalledWith("/?token=a%20b");
    expect(sessionStorage.getItem("clipkit-token")).toBe("a b");
    vi.unstubAllGlobals();
  });
});

describe("web: a refused token", () => {
  it("says so when the server sent the token back with the mark", async () => {
    vi.stubGlobal("location", { ...window.location, search: "?wrong_token=1" });
    render(<TokenGate><p>the app</p></TokenGate>);
    notifyUnauthorized();
    expect((await screen.findByRole("alert")).textContent).toContain("That token is not the right one");
    vi.unstubAllGlobals();
  });
});

describe("web: swaps for desktop-only actions", () => {
  const withBridge = (node: React.ReactNode) => render(<BridgeProvider bridge={createMockBridge("ready", { fast: true, freeze: true })}><DownloadsProvider>{node}</DownloadsProvider></BridgeProvider>);

  it("desktop: Show in Finder; web: a download link for a file and nothing for a folder", () => {
    const { unmount } = withBridge(<Reveal path="/x/clip.mp4" kind="file" />);
    expect(screen.getByRole("button", { name: "Show in Finder" })).toBeTruthy();
    unmount();
    setWeb(true);
    withBridge(
      <>
        <Reveal path="/x/clip.mp4" kind="file" label="Download clip" />
        <Reveal path="/x/folder" />
      </>,
    );
    expect(screen.queryByRole("button", { name: "Show in Finder" })).toBeNull();
    const link = screen.getByRole("link", { name: "Download clip" });
    expect(link.getAttribute("href")).toBe("/api/file?path=%2Fx%2Fclip.mp4&download=1");
    expect(link.hasAttribute("download")).toBe(true);
    expect(screen.getAllByRole("link")).toHaveLength(1);
  });

  it("Settings has no Show in Finder, updates or logs-folder button on the web", async () => {
    setWeb(true);
    withBridge(<Settings onOpenSetup={vi.fn()} />);
    await screen.findByText("Where things are kept");
    expect(screen.queryByRole("button", { name: "Show in Finder" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Check for updates" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Open logs folder" })).toBeNull();
    expect(screen.getByRole("button", { name: "Copy recent logs" })).toBeTruthy();
  });

  it("Settings on the desktop still has them", async () => {
    withBridge(<Settings onOpenSetup={vi.fn()} />);
    expect((await screen.findAllByRole("button", { name: "Show in Finder" })).length).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: "Check for updates" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Open logs folder" })).toBeTruthy();
  });

  it("a folder choice on the web is a typed path with a note", async () => {
    const user = userEvent.setup();
    render(<PathDialog />);
    const answer = askPath("/old");
    const field = (await screen.findByLabelText("Folder path")) as HTMLInputElement;
    expect(field.value).toBe("/old");
    expect(screen.getByText(/type the folder’s path on that machine/)).toBeTruthy();
    await user.clear(field);
    await user.type(field, "/data/music");
    await user.click(screen.getByRole("button", { name: "Use this folder" }));
    await expect(answer).resolves.toBe("/data/music");
    await waitFor(() => expect(screen.queryByLabelText("Folder path")).toBeNull());
    const cancelled = askPath(null);
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    await expect(cancelled).resolves.toBeNull();
  });

  it("the drop area shows an upload on the web only", async () => {
    setWeb(true);
    const { uploadFile } = await import("../lib/upload");
    const bridge = createMockBridge("ready", { fast: true, freeze: true });
    render(<BridgeProvider bridge={bridge}><FileDrop onFile={vi.fn()} /></BridgeProvider>);
    const xhr = { open() {}, setRequestHeader() {}, send() {}, upload: {} } as unknown as XMLHttpRequest;
    void uploadFile(new File(["a"], "big.mp4"), () => xhr).catch(() => {});
    expect(await screen.findByText(/Uploading big.mp4/)).toBeTruthy();
  });
});
