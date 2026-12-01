// What the window tells the debug log (the engine's file, see crates/engine/src/logging): errors nobody caught, and the
// buttons that start work. Never what the person typed, a link, a title or any words from a video: only fixed words and counts.

import type { Bridge, LogLevel, LogSource } from "../bridge/types";

/** More than this many error lines in one run of the window is a loop, and the rest are not sent. */
const MOST_ERRORS = 50;
const STACK_LINES = 8;

function write(bridge: Bridge, level: LogLevel, source: LogSource, message: string) {
  try {
    void bridge.logFromWindow(level, source, message).catch(() => {});
  } catch {
    // Logging must never be the thing that breaks the window.
  }
}

/** An error, a rejection's reason or anything else that was thrown, as a few plain lines. */
export function describeError(thrown: unknown): string {
  if (thrown instanceof Error) {
    const places = (thrown.stack ?? "").split("\n").filter((line) => /^\s*(at |\S+@)/.test(line)).slice(0, STACK_LINES);
    return [`${thrown.name}: ${thrown.message}`, ...places.map((line) => line.trim())].join("\n");
  }
  if (thrown && typeof thrown === "object" && "message" in thrown) {
    // A Problem from the engine is {code, message, ...}.
    const { code, message } = thrown as { code?: unknown; message: unknown };
    return `${typeof code === "string" ? `${code}: ` : ""}${String(message)}`;
  }
  return String(thrown);
}

/** An error the React error boundary caught. */
export function logRenderError(bridge: Bridge, error: unknown, componentStack?: string | null) {
  const where = (componentStack ?? "").split("\n").map((line) => line.trim()).filter(Boolean).slice(0, STACK_LINES).join(" < ");
  write(bridge, "error", "react", [describeError(error), where ? `in ${where}` : ""].filter(Boolean).join("\n"));
}

/** Sends uncaught errors and unhandled promise rejections to the log. Returns the function that stops it. */
export function installWindowLogging(bridge: Bridge, target: Pick<Window, "addEventListener" | "removeEventListener"> = window): () => void {
  let sent = 0;
  const send = (source: LogSource, message: string) => {
    if (sent++ < MOST_ERRORS) write(bridge, "error", source, message);
  };
  const onError = (event: ErrorEvent) => send("error", event.error ? describeError(event.error) : `${event.message} (${event.filename}:${event.lineno}:${event.colno})`);
  const onRejection = (event: PromiseRejectionEvent) => send("rejection", describeError(event.reason));
  target.addEventListener("error", onError as EventListener);
  target.addEventListener("unhandledrejection", onRejection as EventListener);
  return () => {
    target.removeEventListener("error", onError as EventListener);
    target.removeEventListener("unhandledrejection", onRejection as EventListener);
  };
}

type Action = { say: (...args: never[]) => string; after?: boolean };

/** The buttons that start or change work. What is said is fixed words, ids and counts. */
const ACTIONS = {
  findClips: { say: () => "Find clips pressed" },
  exportClips: { say: (_key: string, ids: string[], size: string) => `Export pressed: ${ids.length} clips at size ${size}` },
  saveSettings: { say: () => "Settings saved", after: true },
  restyle: { say: () => "Restyle pressed" },
  showMore: { say: () => "Show more clips pressed" },
  setCamera: { say: (_key: string, box: unknown) => (box ? "Facecam box set" : "Facecam box cleared") },
  cancelJob: { say: (id: number) => `Stop pressed for job ${id}` },
  downloadModel: { say: (id: string) => `Download pressed for the speech model ${id}` },
  pauseDownload: { say: (id: string) => `Pause pressed for the speech model ${id}` },
  removeModel: { say: (id: string) => `Remove pressed for the speech model ${id}` },
  instagramConnect: { say: () => "Connect Instagram pressed" },
  instagramPost: { say: (request: { accounts: string[]; post_at: number | null }) => `Post to Instagram pressed: ${request.accounts.length} accounts, ${request.post_at ? "later" : "now"}` },
  checkForUpdate: { say: () => "Check for updates pressed" },
  installUpdate: { say: () => "Restart to update pressed" },
  openLogsFolder: { say: () => "Open logs folder pressed" },
  recentLogs: { say: () => "Copy recent logs pressed" },
} satisfies Partial<Record<keyof Bridge, Action>>;

/** The same bridge, with a line in the log whenever one of the buttons above reaches the engine. */
export function withActionLog(bridge: Bridge): Bridge {
  const wrapped: Record<string, unknown> = { ...bridge };
  for (const [name, action] of Object.entries(ACTIONS) as [keyof typeof ACTIONS, Action][]) {
    const original = bridge[name] as (...args: unknown[]) => Promise<unknown>;
    wrapped[name] = (...args: unknown[]) => {
      const line = () => write(bridge, "info", "action", (action.say as (...args: unknown[]) => string)(...args));
      if (!action.after) line();
      const result = original.apply(bridge, args);
      if (action.after) void result.then(line, () => {});
      return result;
    };
  }
  return wrapped as unknown as Bridge;
}
