import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../bridge/mock";
import { BridgeProvider } from "../context";
import { ErrorBoundary } from "../ui/ErrorBoundary";
import { describeError, installWindowLogging, withActionLog } from "./log";

const bridge = () => createMockBridge("ready", { fast: true, freeze: true });

/** A window that only keeps its listeners, so a test can fire what the browser would. */
function fakeWindow() {
  const listeners = new Map<string, Set<EventListener>>();
  return {
    addEventListener: (name: string, listener: EventListener) => void (listeners.get(name) ?? listeners.set(name, new Set()).get(name)!).add(listener),
    removeEventListener: (name: string, listener: EventListener) => void listeners.get(name)?.delete(listener),
    fire: (name: string, event: object) => listeners.get(name)?.forEach((listener) => listener(event as Event)),
    count: (name: string) => listeners.get(name)?.size ?? 0,
  };
}

describe("The window's errors in the log", () => {
  it("sends an uncaught error and an unhandled rejection, and stops sending after a flood", () => {
    const mock = bridge();
    const log = vi.spyOn(mock, "logFromWindow");
    const target = fakeWindow();
    const stop = installWindowLogging(mock, target as unknown as Window);

    target.fire("error", { error: new TypeError("x is not a function"), message: "x is not a function" });
    target.fire("unhandledrejection", { reason: { code: "no_key", message: "No Deepgram key is saved yet." } });
    expect(log).toHaveBeenNthCalledWith(1, "error", "error", expect.stringContaining("TypeError: x is not a function"));
    expect(log).toHaveBeenNthCalledWith(2, "error", "rejection", "no_key: No Deepgram key is saved yet.");

    for (let n = 0; n < 100; n++) target.fire("error", { message: "again", filename: "a.js", lineno: 1, colno: 2 });
    expect(log.mock.calls.length).toBe(50);

    stop();
    expect(target.count("error") + target.count("unhandledrejection")).toBe(0);
  });

  it("says an error in a few plain lines", () => {
    const text = describeError(new RangeError("too far"));
    expect(text.split("\n")[0]).toBe("RangeError: too far");
    expect(text.split("\n").length).toBeLessThanOrEqual(9);
    expect(describeError("just text")).toBe("just text");
  });

  it("writes an error the screens threw to the log and shows a plain notice instead of a blank window", () => {
    const mock = bridge();
    const log = vi.spyOn(mock, "logFromWindow");
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});
    function Broken(): never {
      throw new Error("drew it wrong");
    }
    render(
      <BridgeProvider bridge={mock}>
        <ErrorBoundary>
          <Broken />
        </ErrorBoundary>
      </BridgeProvider>,
    );
    quiet.mockRestore();
    expect(screen.getByText("Something went wrong in the window.")).toBeTruthy();
    expect(log).toHaveBeenCalledWith("error", "react", expect.stringContaining("Error: drew it wrong"));
  });

  it("logging that fails is never a second error", async () => {
    const mock = bridge();
    mock.logFromWindow = () => Promise.reject(new Error("no log"));
    const target = fakeWindow();
    installWindowLogging(mock, target as unknown as Window);
    expect(() => target.fire("error", { error: new Error("boom") })).not.toThrow();
    await Promise.resolve();
  });
});

describe("The buttons in the log", () => {
  it("notes Find clips, Export (with how many, not which) and a saved setting, and still does the work", async () => {
    const mock = bridge();
    const log = vi.spyOn(mock, "logFromWindow");
    const find = vi.spyOn(mock, "findClips");
    const logged = withActionLog(mock);

    const options = { input: "https://example.com/watch?v=secret", content_type: "podcast", count: "auto" } as never;
    await logged.findClips(options);
    expect(find).toHaveBeenCalledWith(options);
    expect(log).toHaveBeenCalledWith("info", "action", "Find clips pressed");

    await logged.exportClips("youtube-abc", ["a", "b", "c"], "1080").catch(() => {});
    expect(log).toHaveBeenCalledWith("info", "action", "Export pressed: 3 clips at size 1080");

    log.mockClear();
    const save = logged.saveSettings(await logged.getSettings());
    expect(log).not.toHaveBeenCalled();
    await save;
    expect(log).toHaveBeenCalledWith("info", "action", "Settings saved");

    // Nothing the person typed or a video says is ever in what is sent.
    const sent = log.mock.calls.map((call) => call[2]).join("\n");
    expect(sent).not.toMatch(/example\.com|secret|youtube-abc/);
  });

  it("does not note a settings save that failed", async () => {
    const mock = bridge();
    mock.saveSettings = () => Promise.reject(new Error("refused"));
    const log = vi.spyOn(mock, "logFromWindow");
    await expect(withActionLog(mock).saveSettings({} as never)).rejects.toThrow("refused");
    expect(log).not.toHaveBeenCalled();
  });
});
