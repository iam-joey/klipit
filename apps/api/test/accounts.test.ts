import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { account, call, cookieOf, fakeOutside, invite, mailToken, outside, PASSWORD, read } from "./helpers";

beforeAll(fakeOutside);
beforeEach(() => outside.reset());

let nextIp = 0;
const freshIp = () => `192.0.2.${++nextIp}`;

const signup = (body: Record<string, unknown>, ip = freshIp()) =>
  call("POST", "/api/auth/signup", { password: PASSWORD, turnstile: "token", ...body }, { ip });
const signin = (email: string, password: string, ip = freshIp()) => call("POST", "/api/auth/signin", { email, password, turnstile: "token" }, { ip });
const verify = (token: string, password = PASSWORD) => call("POST", "/api/auth/verify", { token, password }, { ip: freshIp() });
const credits = async (cookie: string) => read(await call("GET", "/api/credits", undefined, { cookie }));
const uses = async (code: string) => (await env.DB.prepare("SELECT uses FROM invites WHERE code = ?1").bind(code).first<{ uses: number }>())!.uses;

/** Signed up but the address not confirmed. */
async function unconfirmed(email: string): Promise<void> {
  await invite(`code-${email}`);
  expect((await signup({ email, invite: `code-${email}` })).status).toBe(200);
}

describe("sign-up and confirmation", () => {
  it("needs a usable invite, a passed check, a real address and a password of a fair length", async () => {
    await invite("once");
    const refused = await signup({ email: "a@example.com" });
    expect(refused.status).toBe(403);
    expect(await read(refused)).toMatchObject({ code: "invite_required" });
    expect((await signup({ email: "a@example.com", invite: "wrong" })).status).toBe(403);
    expect((await signup({ email: "nope", invite: "once" })).status).toBe(400);
    expect((await signup({ email: "a@example.com", invite: "once", password: "short" })).status).toBe(400);
    expect((await signup({ email: "a@example.com", invite: "once", password: "x".repeat(129) })).status).toBe(400);
    expect((await signup({ email: "a@example.com", invite: "once", turnstile: "" })).status).toBe(400);
    outside.turnstileOk = false;
    expect((await signup({ email: "a@example.com", invite: "once" })).status).toBe(400);
    outside.turnstileOk = true;

    const made = await signup({ email: " A@Example.com ", invite: "once" });
    expect(made.status).toBe(200);
    expect(await read(made)).toEqual({ ok: true });
    expect(made.headers.get("set-cookie")).toBeNull();
    // The invite is used up.
    expect((await signup({ email: "b@example.com", invite: "once" })).status).toBe(403);
    // The account has no password yet; the one typed waits, hashed, with the link, which is itself stored as a hash.
    const row = await env.DB.prepare("SELECT password_hash FROM users WHERE email = 'a@example.com'").first<{ password_hash: string }>();
    expect(row!.password_hash).toBe("!");
    const stored = await env.DB.prepare("SELECT token_hash, password_hash FROM email_tokens").all<{ token_hash: string; password_hash: string }>();
    expect(stored.results[0]!.password_hash).toMatch(/^scrypt\$/);
    expect(outside.mails.at(-1)!.text).toContain("https://app.test/verify#token=");
    expect(stored.results.map((r) => r.token_hash)).not.toContain(mailToken("a@example.com", "verify"));
  });

  it("does not say whether an address has an account, and leaves that account alone", async () => {
    const first = await account();
    outside.reset();
    await invite("second");
    const taken = await signup({ email: first.email, invite: "second", password: "another password!" });
    const answer = [taken.status, await read(taken), taken.headers.get("set-cookie")];
    await invite("third");
    const fresh = await signup({ email: "fresh@example.com", invite: "third" });
    expect(answer).toEqual([fresh.status, await read(fresh), fresh.headers.get("set-cookie")]);
    expect(await uses("second")).toBe(1);
    expect(outside.mails.find((mail) => mail.to === first.email)!.subject).toContain("already have");
    expect((await signin(first.email, PASSWORD)).status).toBe(200);
  });

  it("confirms only with a password typed at a sign-up, whichever of its links is used", async () => {
    await unconfirmed("squatted@example.com");
    const theirs = mailToken("squatted@example.com", "verify");
    await invite("mine");
    await signup({ email: "squatted@example.com", invite: "mine", password: "the owner's own password" });
    expect(await read(await verify(theirs, ""))).toMatchObject({ code: "password_needed" });
    expect((await verify(theirs, "a password nobody chose")).status).toBe(403);
    // The owner's password works with either link; the other sign-up's password then does not.
    expect((await verify(theirs, "the owner's own password")).status).toBe(200);
    expect((await signin("squatted@example.com", PASSWORD)).status).toBe(401);
    expect((await signin("squatted@example.com", "the owner's own password")).status).toBe(200);
  });

  it("gives the welcome credits only on confirmation, and only once", async () => {
    await unconfirmed("new@example.com");
    const early = await signin("new@example.com", PASSWORD);
    expect(early.status).toBe(401);
    expect(await read(early)).toEqual(await read(await signin("nobody@example.com", PASSWORD)));
    expect(early.headers.get("set-cookie")).toBeNull();
    const token = mailToken("new@example.com", "verify");
    for (let at = 0; at < 2; at++) expect(await read(await verify(token))).toEqual({ ok: true, email: "new@example.com" });
    const signedIn = await signin("new@example.com", PASSWORD);
    expect(await read(signedIn)).toMatchObject({ email: "new@example.com", emailVerified: true });
    expect(signedIn.headers.get("set-cookie")).toMatch(/^__Host-clipkit_session=[0-9a-f]{64}; Path=\/; HttpOnly; Secure; SameSite=Lax; Max-Age=2592000$/);
    const view = await credits(cookieOf(signedIn));
    expect(view).toMatchObject({ balance: 100, held: 0 });
    expect(view.history).toHaveLength(1);
    expect(view.history[0]).toMatchObject({ kind: "signup", delta: 100 });
    // What things cost us is not told.
    expect(Object.keys(view.history[0]!).sort()).toEqual(["created_at", "delta", "id", "job_id", "kind"]);
    expect((await verify("0".repeat(64))).status).toBe(400);
  });

  it("confirms no address without the secret that the welcome credits are remembered by", async () => {
    await unconfirmed("nosecret@example.com");
    const body = { token: mailToken("nosecret@example.com", "verify"), password: PASSWORD };
    const answer = await call("POST", "/api/auth/verify", body, { ip: freshIp(), env: { SIGNUP_HASH_SECRET: "short" } });
    expect(answer.status).toBe(503);
    expect((await signin("nosecret@example.com", PASSWORD)).status).toBe(401);
  });

  it("serves nothing but this machine with settings that are only for it", async () => {
    for (const over of [{ TURNSTILE_SECRET_KEY: "1x0000000000000000000000000000000AA" }, { MAIL_MODE: "log" }, { APP_URL: "http://app.test" }]) {
      expect((await call("GET", "/api/health", undefined, { env: over })).status, JSON.stringify(over)).toBe(503);
    }
    expect((await call("GET", "/api/health")).status).toBe(200);
  });

  it("an old link does not work", async () => {
    await unconfirmed("late@example.com");
    await env.DB.prepare("UPDATE email_tokens SET expires_at = unixepoch() - 1").run();
    expect((await verify(mailToken("late@example.com", "verify"))).status).toBe(400);
  });

  it("closed means closed", async () => {
    const answer = await call("POST", "/api/auth/signup", { email: "c@example.com", password: PASSWORD }, { env: { SIGNUPS: "closed" } });
    expect(answer.status).toBe(403);
  });

  it("allows 5 sign-ups an hour from one address", async () => {
    const answers = [];
    for (let at = 0; at < 6; at++) answers.push((await signup({ email: "x@example.com" }, "192.0.2.200")).status);
    expect(answers).toEqual([403, 403, 403, 403, 403, 429]);
  });
});

describe("sign-in", () => {
  it("answers the same for a wrong password and an unknown address, and signs out", async () => {
    const person = await account();
    const wrong = await signin(person.email, "not the password");
    const unknown = await signin("nobody@example.com", "not the password");
    expect(wrong.status).toBe(401);
    expect(await read(wrong)).toEqual(await read(unknown));

    const good = await signin(person.email.toUpperCase(), PASSWORD);
    const cookie = cookieOf(good);
    expect(cookie).not.toBe(person.cookie);
    expect((await call("GET", "/api/me", undefined, { cookie })).status).toBe(200);
    const out = await call("POST", "/api/auth/signout", undefined, { cookie });
    expect(out.headers.get("set-cookie")).toContain("Max-Age=0");
    const after = await call("GET", "/api/me", undefined, { cookie });
    expect(after.status).toBe(401);
    expect(await read(after)).toMatchObject({ code: "not_signed_in", invite_required: true });
  });

  it("locks an address after 10 wrong passwords, also against the right one", async () => {
    const person = await account();
    for (let at = 0; at < 10; at++) expect((await signin(person.email, "wrong password!")).status).toBe(401);
    const locked = await signin(person.email, PASSWORD);
    expect(locked.status).toBe(429);
    expect(locked.headers.get("retry-after")).toBe("300");
  });

  it("does not count a try that did not pass the bot check towards the lock", async () => {
    const person = await account();
    for (let at = 0; at < 3; at++) await signin(person.email, "wrong password!");
    outside.turnstileOk = false;
    for (let at = 0; at < 12; at++) expect((await signin(person.email, "wrong password!")).status).toBe(400);
    outside.turnstileOk = true;
    expect((await signin(person.email, PASSWORD)).status).toBe(200);
  });

  it("gives no session for a password that a reset replaced while it was being checked", async () => {
    const person = await account();
    // The reset lands between the check of the password and the writing of the session.
    const racing = new Proxy(env.DB, {
      get(db, property) {
        if (property !== "prepare") return Reflect.get(db, property).bind(db);
        return (sql: string) => {
          const statement = db.prepare(sql);
          if (!sql.startsWith("INSERT INTO sessions")) return statement;
          return {
            bind: (...values: unknown[]) => ({
              run: async () => {
                await db.prepare("UPDATE users SET password_hash = 'replaced' WHERE id = ?1").bind(person.id).run();
                return statement.bind(...values).run();
              },
            }),
          };
        };
      },
    });
    const answer = await call("POST", "/api/auth/signin", { email: person.email, password: PASSWORD }, { ip: freshIp(), env: { DB: racing } });
    expect(answer.status).toBe(401);
    expect(answer.headers.get("set-cookie")).toBeNull();
  });

  it("does not let parallel guesses past the limit", async () => {
    const person = await account();
    const answers = await Promise.all(Array.from({ length: 20 }, () => signin(person.email, "wrong password!", "192.0.2.201")));
    expect(answers.filter((a) => a.status === 401).length).toBeLessThanOrEqual(10);
  });

  it("sends an unconfirmed account a new link when it signs up again", async () => {
    await unconfirmed("slow@example.com");
    outside.reset();
    await invite("again");
    await signup({ email: "slow@example.com", invite: "again" });
    expect((await verify(mailToken("slow@example.com", "verify"))).status).toBe(200);
  });

  it("refuses changes asked by another site, and bodies that are not JSON", async () => {
    const person = await account();
    const from = (headers: Record<string, string>, body?: unknown) => call("POST", "/api/auth/signout", body, { headers, cookie: person.cookie });
    expect((await from({ origin: "https://evil.example" })).status).toBe(403);
    expect((await from({ origin: "null" })).status).toBe(403);
    expect((await from({ origin: "" })).status).toBe(403);
    expect((await from({ "content-type": "text/plain" }, "{}")).status).toBe(200);
    const form = await call("POST", "/api/auth/signin", "{}", { headers: { "content-type": "application/x-www-form-urlencoded" } });
    expect(form.status).toBeGreaterThanOrEqual(400);
    const own = await call("GET", "/api/health", undefined, { headers: { origin: "https://app.test" } });
    expect(own.headers.get("access-control-allow-origin")).toBe("https://app.test");
    expect(own.headers.get("access-control-allow-credentials")).toBe("true");
    const other = await call("GET", "/api/health", undefined, { headers: { origin: "https://evil.example" } });
    expect(other.headers.get("access-control-allow-origin")).toBeNull();
  });
});

describe("forgotten password", () => {
  const forgot = (email: string) => call("POST", "/api/auth/forgot", { email, turnstile: "token" }, { ip: freshIp() });
  const reset = (token: string, password: string) => call("POST", "/api/auth/reset", { token, password }, { ip: freshIp() });

  it("sends a link only to real accounts, not too many, and always answers the same", async () => {
    const person = await account();
    outside.reset();
    expect(await read(await forgot("nobody@example.com"))).toEqual({ ok: true });
    expect(outside.mails).toHaveLength(0);
    for (let at = 0; at < 5; at++) expect(await read(await forgot(person.email))).toEqual({ ok: true });
    expect(outside.mails).toHaveLength(3);
  });

  it("sets a new password once, ends every session and confirms the address", async () => {
    await unconfirmed("forgetful@example.com");
    await forgot("forgetful@example.com");
    const token = mailToken("forgetful@example.com", "reset");
    expect((await reset(token, "short")).status).toBe(400);
    expect((await reset(token, "a brand new password")).status).toBe(200);
    expect((await reset(token, "another password!")).status).toBe(400);
    expect((await signin("forgetful@example.com", PASSWORD)).status).toBe(401);
    const good = await signin("forgetful@example.com", "a brand new password");
    expect((await credits(cookieOf(good))).balance).toBe(100);

    await forgot("forgetful@example.com");
    expect((await reset(mailToken("forgetful@example.com", "reset"), "yet another password")).status).toBe(200);
    expect((await call("GET", "/api/me", undefined, { cookie: cookieOf(good) })).status).toBe(401);
  });
});

describe("deleting the account", () => {
  it("asks for the password when the session is not new", async () => {
    const person = await account();
    const remove = (body?: unknown) => call("DELETE", "/api/me", body, { cookie: person.cookie });
    expect((await remove({ password: "not the password" })).status).toBe(403);
    await env.DB.prepare("UPDATE sessions SET created_at = created_at - 3600 WHERE user_id = ?1").bind(person.id).run();
    expect(await read(await remove())).toMatchObject({ code: "password_needed" });
    expect((await remove({ password: PASSWORD })).status).toBe(200);
  });

  it("removes the person's rows and files and nobody else's; the ledger stays", async () => {
    const person = await account();
    const other = await account();
    await env.FILES.put(`u/${person.id}/uploads/x/video.mp4`, "mine");
    await env.FILES.put(`u/${person.id}/j/y/clips/1.mp4`, "mine");
    await env.FILES.put(`u/${other.id}/uploads/z/video.mp4`, "theirs");

    expect((await call("DELETE", "/api/me", undefined, { cookie: person.cookie })).status).toBe(200);
    expect((await call("GET", "/api/me", undefined, { cookie: person.cookie })).status).toBe(401);
    expect((await env.FILES.list({ prefix: `u/${person.id}/` })).objects).toHaveLength(0);
    expect((await env.FILES.list({ prefix: `u/${other.id}/` })).objects).toHaveLength(1);
    const count = async (sql: string) => (await env.DB.prepare(sql).bind(person.id).first<{ n: number }>())!.n;
    expect(await count("SELECT COUNT(*) AS n FROM users WHERE id = ?1")).toBe(0);
    for (const table of ["sessions", "email_tokens"]) expect(await count(`SELECT COUNT(*) AS n FROM ${table} WHERE user_id = ?1`), table).toBe(0);
    expect(await count("SELECT COUNT(*) AS n FROM credit_ledger WHERE user_id = ?1")).toBe(1);
    expect((await call("GET", "/api/me", undefined, { cookie: other.cookie })).status).toBe(200);
  });
});

describe("welcome credits", () => {
  it("are given once to an address, also after the account is deleted and made again", async () => {
    const email = "again@example.com";
    for (const expected of [100, 0]) {
      await unconfirmed(email);
      await verify(mailToken(email, "verify"));
      const signedIn = await signin(email, PASSWORD);
      const cookie = cookieOf(signedIn);
      expect(await credits(cookie)).toMatchObject({ balance: expected });
      expect((await call("DELETE", "/api/me", { password: PASSWORD }, { cookie })).status).toBe(200);
      await env.DB.prepare("DELETE FROM rate_events").run();
    }
    const kept = await env.DB.prepare("SELECT key FROM credit_ledger WHERE kind = 'signup'").all<{ key: string }>();
    expect(JSON.stringify(kept.results)).not.toContain("example.com");
  });
});

describe("local test hooks", () => {
  const local = (path: string, init: RequestInit = {}) => new Request(`http://127.0.0.1:8787${path}`, init);

  it("do not exist unless switched on and asked from this machine", async () => {
    expect((await call("GET", "/__test/outbox?to=a@example.com")).status).toBe(404);
    // Switched on, but the request is not to localhost.
    expect((await call("GET", "/__test/outbox?to=a@example.com", undefined, { env: { TEST_HOOKS: "1" } })).status).toBe(404);
    const { default: worker } = await import("../src/index");
    const context = { waitUntil() {}, passThroughOnException() {}, props: {} } as unknown as ExecutionContext;
    expect((await worker.fetch(local("/__test/outbox?to=a@example.com"), env, context)).status).toBe(404);
    expect((await worker.fetch(local("/__test/outbox?to=a@example.com"), { ...env, TEST_HOOKS: "1" }, context)).status).toBe(200);
  });
});
