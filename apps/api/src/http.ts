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
  parts: string[];
  handler: Handler;
}

/** `route("GET", "/api/jobs/:id", handler)` and nothing more. */
export class Router {
  private routes: Route[] = [];

  on(method: string, path: string, handler: Handler): this {
    this.routes.push({ method, parts: path.split("/"), handler });
    return this;
  }

  match(method: string, path: string): { handler: Handler; params: Record<string, string> } | null {
    const parts = path.split("/");
    for (const route of this.routes) {
      if (route.method !== method || route.parts.length !== parts.length) continue;
      const params: Record<string, string> = {};
      const fits = route.parts.every((want, at) => {
        if (!want.startsWith(":")) return want === parts[at];
        params[want.slice(1)] = parts[at]!;
        return parts[at] !== "";
      });
      if (fits) return { handler: route.handler, params };
    }
    return null;
  }
}

export const MAX_JSON_BYTES = 64 * 1024;

/** The request's body as a JSON object. */
export async function readJson(request: Request): Promise<Record<string, unknown>> {
  if (Number(request.headers.get("content-length") ?? 0) > MAX_JSON_BYTES) throw new Problem(413, "bad_input", "That is too much to send.");
  const text = await request.text();
  if (text.length > MAX_JSON_BYTES) throw new Problem(413, "bad_input", "That is too much to send.");
  try {
    const value: unknown = JSON.parse(text);
    if (value && typeof value === "object" && !Array.isArray(value)) return value as Record<string, unknown>;
  } catch {
    // said below
  }
  throw badInput("Send a JSON object.");
}

export const text = (value: unknown): string => (typeof value === "string" ? value : "");

export const clientIp = (request: Request, env: Env): string =>
  (env.TEST_HOOKS === "1" ? request.headers.get("x-test-client-ip") : null) ?? request.headers.get("cf-connecting-ip") ?? "unknown";
