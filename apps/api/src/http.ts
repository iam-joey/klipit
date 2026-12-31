import type { Env } from "./env";

/** Every error the website sees: `{ code, message, fix }`, the same shape as the engine's Problem. */
export class Problem extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly fix: string | null = null,
    readonly extra: Record<string, unknown> = {},
    readonly headers: Record<string, string> = {},
  ) {
    super(message);
  }

  response(): Response {
    const body = { code: this.code, message: this.message, fix: this.fix, subject: null, detail: null, ...this.extra };
    return json(body, this.status, this.headers);
  }
}

export const badInput = (message: string, fix: string | null = null) => new Problem(400, "bad_input", message, fix);
export const notFound = () => new Problem(404, "not_found", "There is nothing here.");

export function json(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json",
      "cache-control": "no-store",
      "x-content-type-options": "nosniff",
      "referrer-policy": "no-referrer",
      "strict-transport-security": "max-age=31536000",
      ...headers,
    },
  });
}

export interface Context {
  request: Request;
  env: Env;
  ctx: ExecutionContext;
  url: URL;
  params: Record<string, string>;
}

export type Handler = (context: Context) => Promise<Response>;

interface Route {
  method: string;
  path: string;
  parts: string[];
  handler: Handler;
}

/** `route("GET", "/api/jobs/:id", handler)` and nothing more. */
export class Router {
  private routes: Route[] = [];

  on(method: string, path: string, handler: Handler): this {
    this.routes.push({ method, path, parts: path.split("/"), handler });
    return this;
  }

  /** `route` is the pattern that matched: what may be logged, where the path itself may not. */
  match(method: string, path: string): { handler: Handler; params: Record<string, string>; route: string } | null {
    const parts = path.split("/");
    for (const route of this.routes) {
      if (route.method !== method || route.parts.length !== parts.length) continue;
      const params: Record<string, string> = {};
      const fits = route.parts.every((want, at) => {
        if (!want.startsWith(":")) return want === parts[at];
        params[want.slice(1)] = parts[at]!;
        return parts[at] !== "";
      });
      if (fits) return { handler: route.handler, params, route: route.path };
    }
    return null;
  }
}

export const MAX_JSON_BYTES = 64 * 1024;

/** The body, read piece by piece and given up as soon as it is too big, whatever length it claims to have. */
export async function readBody(request: Pick<Request, "headers" | "body">, max = MAX_JSON_BYTES): Promise<Uint8Array> {
  const tooBig = new Problem(413, "bad_input", "That is too much to send.");
  if (Number(request.headers.get("content-length") ?? 0) > max) throw tooBig;
  const chunks: Uint8Array[] = [];
  let size = 0;
  const reader = request.body?.getReader();
  while (reader) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.byteLength;
    if (size > max) {
      await reader.cancel();
      throw tooBig;
    }
    chunks.push(value);
  }
  const all = new Uint8Array(size);
  let at = 0;
  for (const chunk of chunks) {
    all.set(chunk, at);
    at += chunk.byteLength;
  }
  return all;
}

/** A JSON object, or null when the bytes are anything else. */
export function jsonObject(bytes: Uint8Array): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(new TextDecoder().decode(bytes));
    if (value && typeof value === "object" && !Array.isArray(value)) return value as Record<string, unknown>;
  } catch {
    // not JSON
  }
  return null;
}

/** The request's body as a JSON object. */
export async function readJson(request: Request): Promise<Record<string, unknown>> {
  const body = jsonObject(await readBody(request));
  if (!body) throw badInput("Send a JSON object.");
  return body;
}

export const text = (value: unknown): string => (typeof value === "string" ? value : "");

export const clientIp = (request: Request, env: Env): string =>
  (env.TEST_HOOKS === "1" ? request.headers.get("x-test-client-ip") : null) ?? request.headers.get("cf-connecting-ip") ?? "unknown";

/**
 * The address as the per-address limits count it. One IPv6 host has a whole /64 of addresses, so only that part counts.
 */
export function addressKey(ip: string): string {
  if (!ip.includes(":")) return ip;
  const mapped = /^::ffff:(\d+\.\d+\.\d+\.\d+)$/i.exec(ip);
  if (mapped) return mapped[1]!;
  const [head, tail] = ip.split("::");
  const left = head ? head.split(":") : [];
  const right = tail ? tail.split(":") : [];
  const groups = [...left, ...Array<string>(Math.max(0, 8 - left.length - right.length)).fill("0"), ...right];
  return `${groups.slice(0, 4).map((group) => parseInt(group, 16).toString(16)).join(":")}::/64`;
}
