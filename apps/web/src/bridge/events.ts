/** The part of the browser's EventSource the hub uses (so a test can stand in for it). */
export interface EventSourceLike {
  readyState: number;
  onopen: ((event: unknown) => void) | null;
  onerror: ((event: unknown) => void) | null;
  addEventListener(name: string, listener: (event: { data: string }) => void): void;
  close(): void;
}

export interface HubOptions {
  create?: (url: string) => EventSourceLike;
  /** The waits before each new try; the last one repeats. */
  backoff?: number[];
}

const CLOSED = 2;

/**
 * One shared stream of the server's events (`GET /api/events`, server-sent events). `event: <name>` lines are fanned out to whoever listens to that name.
 * The stream opens with the first listener and closes with the last. When it breaks for good the hub tries again, waiting longer each time.
 */
export function createEventHub(url: string, options: HubOptions = {}) {
  const create = options.create ?? ((address: string) => new EventSource(address) as unknown as EventSourceLike);
  const backoff = options.backoff ?? [1000, 2000, 5000, 10000, 30000];
  const listeners = new Map<string, Set<(payload: unknown) => void>>();
  let source: EventSourceLike | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let failures = 0;

  const count = () => [...listeners.values()].reduce((sum, set) => sum + set.size, 0);

  function attach(current: EventSourceLike, name: string) {
    current.addEventListener(name, (event) => {
      let payload: unknown;
      try {
        payload = JSON.parse(event.data);
      } catch {
        return;
      }
      listeners.get(name)?.forEach((listener) => listener(payload));
    });
  }

  function open() {
    const current = create(url);
    source = current;
    listeners.forEach((_, name) => attach(current, name));
    current.onopen = () => {
      failures = 0;
    };
    current.onerror = () => {
      // The browser tries again by itself while the stream is only interrupted; a stream it gave up on (closed) is opened anew here.
      if (current.readyState !== CLOSED || source !== current) return;
      current.close();
      source = null;
      const wait = backoff[Math.min(failures, backoff.length - 1)];
      failures += 1;
      retry = setTimeout(() => {
        retry = undefined;
        if (count() > 0 && !source) open();
      }, wait);
    };
  }

  function listen<T>(name: string, listener: (payload: T) => void): () => void {
    let set = listeners.get(name);
    if (!set) {
      set = new Set();
      listeners.set(name, set);
      if (source) attach(source, name);
    }
    set.add(listener as (payload: unknown) => void);
    if (!source && retry === undefined) open();
    return () => {
      set.delete(listener as (payload: unknown) => void);
      if (count() === 0) {
        clearTimeout(retry);
        retry = undefined;
        source?.close();
        source = null;
        failures = 0;
      }
    };
  }

  /** Opens the stream again at once (the person signed in or out, so the old stream belongs to someone else, or was refused): no waiting out a back-off. */
  function reconnect() {
    clearTimeout(retry);
    retry = undefined;
    failures = 0;
    source?.close();
    source = null;
    if (count() > 0) open();
  }

  return { listen, reconnect };
}
