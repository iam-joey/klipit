// Review attacks on accounts. Each test states what must hold; a failure is a finding in SECURITY-REVIEW-lane3.md.
import { createExecutionContext, waitOnExecutionContext } from "cloudflare:test";
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { cleanEmail } from "../../src/accounts";
import worker from "../../src/index";
import { account, call, fakeOutside, invite, mailToken, outside, PASSWORD, read } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.prepare("DELETE FROM rate_events").run();
});

const ATTACKER = "attacker password 123";

async function signup(email: string, password: string, ip: string): Promise<void> {
  const code = `code-${crypto.randomUUID()}`;
  await invite(code);
  const response = await call("POST", "/api/auth/signup", { email, password, invite: code, turnstile: "t" }, { ip });
  expect(response.status).toBe(200);
}

const signin = (email: string, password: string, ip: string) => call("POST", "/api/auth/signin", { email, password }, { ip });

describe("rate limits (A6)", () => {
  it("M1: a new IPv6 address from the same /64 does not start a new count", async () => {
    const statuses: number[] = [];
    for (let n = 1; n <= 8; n++) {
      const body = { email: `flood${n}@example.com`, password: PASSWORD, invite: "wrong", turnstile: "t" };
      statuses.push((await call("POST", "/api/auth/signup", body, { ip: `2001:db8:1:2::${n}` })).status);
    }
    expect(statuses).toContain(429);
  });
});

describe("who has an account stays private (A7)", () => {
  it("M2: sign-up followed by sign-in does not tell whether the address was taken", async () => {
    const taken = await account();
    const fresh = "nobody-yet@example.com";
    const probe = async (email: string, ip: string) => {
      await signup(email, ATTACKER, ip);
      const response = await signin(email, ATTACKER, ip);
      return { status: response.status, code: (await read(response)).code };
    };
    expect(await probe(fresh, "198.51.100.1")).toEqual(await probe(taken.email, "198.51.100.2"));
  });
});

describe("nobody else sets the password of an account (A14)", () => {
  it("M3: a second sign-up with the same address does not take over the link the owner clicks", async () => {
    const email = "victim-one@example.com";
    await signup(email, PASSWORD, "198.51.100.10");
    await signup(email, ATTACKER, "198.51.100.11");
    // The owner opens the newest "confirm your email" mail, as anyone would.
    await call("POST", "/api/auth/verify", { token: mailToken(email, "verify") }, { ip: "198.51.100.10" });
    expect((await signin(email, ATTACKER, "198.51.100.11")).status).not.toBe(200);
  });

  it("M3: confirming a sign-up somebody else made does not give them the account", async () => {
    const email = "victim-two@example.com";
    await signup(email, ATTACKER, "198.51.100.12");
    await call("POST", "/api/auth/verify", { token: mailToken(email, "verify") }, { ip: "198.51.100.13" });
    expect((await signin(email, ATTACKER, "198.51.100.12")).status).not.toBe(200);
  });
});

describe("sign-in after failures needs Turnstile (A11)", () => {
  it("M5: after 3 wrong passwords a sign-in without a Turnstile token is refused", async () => {
    const who = await account();
    for (let n = 0; n < 3; n++) expect((await signin(who.email, "not the password", who.ip)).status).toBe(401);
    expect((await signin(who.email, PASSWORD, who.ip)).status).not.toBe(200);
  });
});

describe("request bodies (DoS)", () => {
  const CHUNK = 64 * 1024;
  const CHUNKS = 128; // 8 MiB; a real attacker sends the zone's limit, 100 MB

  async function bytesRead(path: string): Promise<{ status: number; read: number }> {
    let pulled = 0;
    const body = new ReadableStream<Uint8Array>(
      {
        pull(controller) {
          if (pulled >= CHUNKS) return controller.close();
          pulled++;
          controller.enqueue(new Uint8Array(CHUNK).fill(0x20));
        },
      },
      { highWaterMark: 0 },
    );
    const headers = { "content-type": "application/json", origin: "https://app.test", "cf-connecting-ip": "198.51.100.20" };
    const ctx = createExecutionContext();
    const response = await worker.fetch(new Request(`https://api.test${path}`, { method: "POST", headers, body }), env, ctx);
    await waitOnExecutionContext(ctx);
    return { status: response.status, read: pulled * CHUNK };
  }

  it("M4: sign-in stops reading a body without a length once it is too big", async () => {
    const result = await bytesRead("/api/auth/signin");
    expect(result.status).toBe(413);
    expect(result.read).toBeLessThan(1024 * 1024);
  });

  it("M4: the unsigned events route does too", async () => {
    const result = await bytesRead("/internal/jobs/x/events");
    expect(result.status).toBe(413);
    expect(result.read).toBeLessThan(1024 * 1024);
  });
});

describe("addresses", () => {
  it("L1: mail-header syntax is not an address", () => {
    for (const email of ["x<victim@example.com>", "(x)victim@example.com", "a,victim@example.com", '"x"victim@example.com']) {
      expect(cleanEmail(email), email).toBeNull();
    }
  });
});
