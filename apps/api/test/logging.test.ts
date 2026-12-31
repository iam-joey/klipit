import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { errorInfo, scrub } from "../src/scrub";
import { forgetSent, report } from "../src/sentry";
import { account, call, fakeOutside, outside, read } from "./helpers";

beforeAll(fakeOutside);
beforeEach(() => {
  outside.reset();
  forgetSent();
});

const DSN = "https://publickey@sentry.test/42";

const PERSONAL = [
  "joey.smith+x@example.co.in",
  "203.0.113.77",
  "2001:db8:85a3::8a2e:370:7334",
  "My Birthday Video.mp4",
  "दिवाली.mov",
  "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "sess-SECRETVALUE",
  "dQw4w9WgXcQ",
  "X-Amz-Signature=feedface",
];

describe("scrubbing", () => {
  it("takes out addresses, file names, tokens, cookies and links", () => {
    const text = scrub(
      [
        "no user joey.smith+x@example.co.in from 203.0.113.77 and 2001:db8:85a3::8a2e:370:7334",
        "cannot read: My Birthday Video.mp4",
        "cannot read: दिवाली.mov",
        "token 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "cookie: __Host-clipkit_session=sess-SECRETVALUE; a=1",
        "fetch https://www.youtube.com/watch?v=dQw4w9WgXcQ failed",
        "at https://acc.r2.cloudflarestorage.com/clipkit-files/u/abc/x?X-Amz-Signature=feedface",
      ].join("\n"),
    );
    for (const found of PERSONAL) expect(text).not.toContain(found);
    expect(text).toContain("https://www.youtube.com");
    expect(text).toContain("[email]");
    expect(text).toContain("[file]");
  });

  it("takes out the bucket's keys, what is quoted, what a parser quotes, and any configured secret", () => {
    expect(scrub("missing u/abc123/uploads/def456/holiday in goa (final)")).toBe("missing u/[id]/uploads/[file]");
    expect(scrub('bad title "Me and Priya" in column "title"')).toBe('bad title "…" in column "title"');
    expect(scrub('Unexpected token \'P\', "Priya\'s party"... is not valid JSON')).toBe("not valid JSON");
    expect(scrub(`refused ${env.MODAL_START_TOKEN} here`, env)).toBe("refused [redacted] here");
    expect(scrub("Authorization=Bearer abc.def")).not.toContain("abc.def");
  });

  it("leaves what says where the fault is", () => {
    const plain = "D1_ERROR: no such column: lane at 12:34:56, job 0123456789abcdef0123456789abcdef";
    expect(scrub(plain)).toBe(plain);
  });

  it("keeps our code's names and lines from a stack, not the message line", () => {
    const error = new TypeError("bad thing for joey@example.com");
    error.stack = "TypeError: bad thing for joey@example.com\n    at createJob (file:///x/y/index.js:12:5)\n    at async handle (index.js:40:9)";
    const info = errorInfo(error);
    expect(info).toEqual({
      type: "TypeError",
      message: "bad thing for [email]",
      frames: [
        { function: "createJob", filename: "index.js", lineno: 12, colno: 5 },
        { function: "async handle", filename: "index.js", lineno: 40, colno: 9 },
      ],
    });
  });
});

describe("Sentry", () => {
  const boom = () => new TypeError("lost joey@example.com");

  it("is off without a DSN", async () => {
    await report(env, boom(), { where: "cron" });
    expect(outside.sentry).toEqual([]);
  });

  it("sends an envelope with nothing personal in it, once for the same error", async () => {
    const on = { ...env, SENTRY_DSN: DSN };
    for (let n = 0; n < 3; n++) await report(on, boom(), { where: "request", requestId: "r1", route: "/api/jobs/:id", method: "GET" });
    expect(outside.sentry).toHaveLength(1);
    const { url, auth, body } = outside.sentry[0]!;
    expect(url).toBe("https://sentry.test/api/42/envelope/");
    expect(auth).toContain("sentry_key=publickey");
    expect(body).not.toContain("joey@example.com");
    const [header, item, event] = body.trim().split("\n").map((line) => JSON.parse(line));
    expect(item).toMatchObject({ type: "event", length: new TextEncoder().encode(body.trim().split("\n")[2]!).byteLength });
    expect(event.event_id).toBe(header.event_id);
    expect(event.tags).toEqual({ where: "request", request_id: "r1", route: "/api/jobs/:id", method: "GET" });
    expect(event.exception.values[0]).toMatchObject({ type: "TypeError", value: "lost [email]" });
    expect(Object.keys(event)).not.toEqual(expect.arrayContaining(["request"]));
    expect(event.user).toBeUndefined();
  });

  it("never fails the caller", async () => {
    outside.sentryStatus = 500;
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    await report({ ...env, SENTRY_DSN: DSN }, boom(), { where: "cron" });
    await report({ ...env, SENTRY_DSN: "nonsense" }, new Error("other"), { where: "cron" });
    warn.mockRestore();
  });
});

describe("the request log", () => {
  const lines = (spy: { mock: { calls: unknown[][] } }) => spy.mock.calls.map((found) => String(found[0]));

  it("gives every answer an id, and one JSON line with the route and not the address", async () => {
    const who = await account();
    const log = vi.spyOn(console, "log").mockImplementation(() => {});
    const found = await call("GET", "/api/jobs/aaaabbbbccccdddd?email=joey@example.com", undefined, { cookie: who.cookie });
    const nothing = await call("GET", "/api/joey@example.com", undefined);
    const written = lines(log);
    log.mockRestore();

    expect(found.status).toBe(404);
    const id = found.headers.get("x-request-id")!;
    expect(id).toMatch(/^[0-9a-f]{16}$/);
    expect(nothing.headers.get("x-request-id")).not.toBe(id);
    const line = JSON.parse(written.find((text) => text.includes(id))!);
    expect(line).toEqual({ msg: "request", requestId: id, method: "GET", route: "/api/jobs/:id", status: 404, ms: expect.any(Number), code: "not_found" });
    expect(written.join("\n")).not.toMatch(/joey|aaaabbbb|clipkit_session|203\.0\./);
  });

  it("lets the website's own origin read the id", async () => {
    const response = await call("GET", "/api/health");
    expect(response.headers.get("access-control-expose-headers")).toBe("x-request-id");
  });

  it("reports an unexpected error with the request's id, and tells the person nothing of it", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => {});
    const broken = {
      prepare() {
        throw new Error("D1 broke for joey@example.com");
      },
    } as unknown as D1Database;
    const response = await call("GET", "/api/me", undefined, { cookie: "__Host-clipkit_session=abc", env: { DB: broken, SENTRY_DSN: DSN } });
    const written = lines(error).join("\n");
    error.mockRestore();

    expect(response.status).toBe(500);
    expect(await read(response)).toMatchObject({ code: "unexpected" });
    const id = response.headers.get("x-request-id")!;
    expect(written).toContain(id);
    expect(written).not.toContain("joey@example.com");
    expect(outside.sentry).toHaveLength(1);
    expect(outside.sentry[0]!.body).toContain(id);
    expect(outside.sentry[0]!.body).not.toContain("joey@example.com");
  });
});
