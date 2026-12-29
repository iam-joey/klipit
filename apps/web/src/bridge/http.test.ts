import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createEventHub, type EventSourceLike } from "./events";
import { ask, createHttpBridge } from "./http";
import { commandMethods } from "./commands";
import { resetToken, setToken, isDenied } from "../lib/token";

const reply = (status: number, body?: unknown) => new Response(body === undefined ? "" : JSON.stringify(body), { status });

let fetchMock: ReturnType<typeof vi.fn>;
beforeEach(() => {
  fetchMock = vi.fn();
  vi.stubGlobal("fetch", fetchMock);
  resetToken();
});
afterEach(() => vi.unstubAllGlobals());

describe("http bridge: commands", () => {
  it("posts the args object to /api/cmd/<name> and returns the JSON", async () => {
    fetchMock.mockResolvedValue(reply(200, [{ key: "a" }]));
    const bridge = createHttpBridge();
    await expect(bridge.setTicks("v1", ["c1", "c2"])).resolves.toEqual([{ key: "a" }]);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe("/api/cmd/set_ticks");
    expect(init.method).toBe("POST");
    expect(JSON.parse(init.body)).toEqual({ key: "v1", ids: ["c1", "c2"] });
  });

  it("uses the same names and args as the desktop app for the shared table", async () => {
    const calls: [string, unknown][] = [];
    const methods = commandMethods((async (command: string, args?: unknown) => (calls.push([command, args]), null)) as never);
    await methods.studioLook("k", "c");
    await methods.instagramPosts(undefined);
    expect(calls).toEqual([
      ["studio_look", { key: "k", clip: "c", keys: null }],
      ["instagram_posts", { videoKey: null }],
    ]);
  });

  it("sends an empty object for a command with no args, and null for a unit result", async () => {
    fetchMock.mockResolvedValue(reply(200));
    await expect(ask("current_job")).resolves.toBeNull();
    expect(JSON.parse(fetchMock.mock.calls[0][1].body)).toEqual({});
  });

  it("sends the token as a bearer header when one is kept", async () => {
    setToken("secret");
    fetchMock.mockResolvedValue(reply(200, {}));
    await ask("app_info");
    expect(fetchMock.mock.calls[0][1].headers.Authorization).toBe("Bearer secret");
  });

  it("maps an error status with a Problem body to that Problem", async () => {
    const problem = { code: "busy", message: "Busy.", fix: "Wait.", subject: null, detail: null };
    fetchMock.mockResolvedValue(reply(409, problem));
    await expect(ask("find_clips")).rejects.toEqual(problem);
  });

  it("makes a Problem of an error that is not one, and of a server that cannot be reached", async () => {
    fetchMock.mockResolvedValueOnce(new Response("boom", { status: 500 }));
    await expect(ask("x")).rejects.toMatchObject({ code: "server_error", detail: "HTTP 500: boom" });
    fetchMock.mockRejectedValueOnce(new TypeError("Failed to fetch"));
    await expect(ask("x")).rejects.toMatchObject({ code: "server_unreachable" });
  });

  it("a 401 asks for the token", async () => {
    fetchMock.mockResolvedValue(reply(401, { error: "no" }));
    await expect(ask("x")).rejects.toMatchObject({ code: "unauthorized" });
    expect(isDenied()).toBe(true);
  });

  it("gives file addresses by /api/file", async () => {
    const bridge = createHttpBridge();
    expect(bridge.assetUrl("/data/a b/clip.mp4")).toBe("/api/file?path=%2Fdata%2Fa%20b%2Fclip.mp4");
    expect(fetchMock).not.toHaveBeenCalled();
  });
});

class FakeSource implements EventSourceLike {
  static all: FakeSource[] = [];
  readyState = 1;
  onopen: ((event: unknown) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;
  handlers = new Map<string, ((event: { data: string }) => void)[]>();
  closed = false;
  constructor(public url: string) {
    FakeSource.all.push(this);
  }
  addEventListener(name: string, listener: (event: { data: string }) => void) {
    this.handlers.set(name, [...(this.handlers.get(name) ?? []), listener]);
  }
  close() {
    this.closed = true;
    this.readyState = 2;
  }
  emit(name: string, data: unknown) {
    this.handlers.get(name)?.forEach((handler) => handler({ data: JSON.stringify(data) }));
  }
}

describe("http bridge: events", () => {
  beforeEach(() => {
    FakeSource.all = [];
    vi.useFakeTimers();
  });
  afterEach(() => vi.useRealTimers());
  const hub = () => createEventHub("/api/events", { create: (url) => new FakeSource(url), backoff: [100, 200] });

  it("shares one stream and fans each event out to the listeners of its name", () => {
    const events = hub();
    const engine = vi.fn();
    const engine2 = vi.fn();
    const chat = vi.fn();
    events.listen("engine", engine);
    events.listen("engine", engine2);
    events.listen("chat", chat);
    expect(FakeSource.all).toHaveLength(1);
    FakeSource.all[0].emit("engine", { type: "job" });
    FakeSource.all[0].emit("chat", { n: 1 });
    expect(engine).toHaveBeenCalledWith({ type: "job" });
    expect(engine2).toHaveBeenCalledWith({ type: "job" });
    expect(chat).toHaveBeenCalledWith({ n: 1 });
  });

  it("closes the stream with the last listener", () => {
    const events = hub();
    const off = events.listen("engine", () => {});
    off();
    expect(FakeSource.all[0].closed).toBe(true);
  });

  it("opens a new stream with backoff when the browser gives up, and keeps the listeners", () => {
    const events = hub();
    const listener = vi.fn();
    events.listen("engine", listener);
    const first = FakeSource.all[0];
    first.readyState = 2;
    first.onerror?.({});
    expect(FakeSource.all).toHaveLength(1);
    vi.advanceTimersByTime(100);
    expect(FakeSource.all).toHaveLength(2);
    // Fails again before it ever opened: the wait grows.
    FakeSource.all[1].readyState = 2;
    FakeSource.all[1].onerror?.({});
    vi.advanceTimersByTime(150);
    expect(FakeSource.all).toHaveLength(2);
    vi.advanceTimersByTime(60);
    expect(FakeSource.all).toHaveLength(3);
    FakeSource.all[2].emit("engine", { ok: 1 });
    expect(listener).toHaveBeenCalledWith({ ok: 1 });
  });

  it("reconnects at once, without waiting out a back-off, and keeps the listeners (a person signed in or out)", () => {
    const events = hub();
    const listener = vi.fn();
    events.listen("engine", listener);
    // Refused (nobody was signed in): the next try would be after the back-off.
    FakeSource.all[0].readyState = 2;
    FakeSource.all[0].onerror?.({});
    events.reconnect();
    expect(FakeSource.all).toHaveLength(2);
    vi.advanceTimersByTime(10000);
    expect(FakeSource.all).toHaveLength(2);
    FakeSource.all[1].emit("engine", { ok: 2 });
    expect(listener).toHaveBeenCalledWith({ ok: 2 });
    // A working stream of the last account is closed and a new one opened.
    events.reconnect();
    expect(FakeSource.all[1].closed).toBe(true);
    expect(FakeSource.all).toHaveLength(3);
    // No listeners: nothing is opened.
    const quiet = hub();
    quiet.reconnect();
    expect(FakeSource.all).toHaveLength(3);
  });

  it("leaves an interrupted stream to the browser's own retry", () => {
    const events = hub();
    events.listen("engine", () => {});
    FakeSource.all[0].readyState = 0;
    FakeSource.all[0].onerror?.({});
    vi.advanceTimersByTime(10000);
    expect(FakeSource.all).toHaveLength(1);
  });

  it("onEvent of the bridge is on the engine name", async () => {
    const created: FakeSource[] = [];
    const bridge = createHttpBridge({ create: (url) => { const s = new FakeSource(url); created.push(s); return s; } });
    const seen = vi.fn();
    await bridge.onEvent(seen);
    created[0].emit("engine", { type: "x" });
    expect(seen).toHaveBeenCalledWith({ type: "x" });
    expect(created[0].url).toBe("/api/events");
  });
});
