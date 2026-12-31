import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { account, call, cookieOf, fakeOutside, invite, mailToken, outside, PASSWORD, read } from "./helpers";

beforeAll(fakeOutside);
beforeEach(() => outside.reset());

const signup = (body: Record<string, unknown>, ip: string) =>
  call("POST", "/api/auth/signup", { password: PASSWORD, turnstile: "token", ...body }, { ip });
const signin = (email: string, password: string, ip = "192.0.2.10") => call("POST", "/api/auth/signin", { email, password }, { ip });
const credits = async (cookie: string) => read(await call("GET", "/api/credits", undefined, { cookie }));

describe("sign-up and confirmation", () => {
  it("needs a usable invite, a passed check, a real address and a long password", async () => {
    await invite("once");
    const refused = await signup({ email: "a@example.com" }, "192.0.2.1");
    expect(refused.status).toBe(403);
    expect(await read(refused)).toMatchObject({ code: "invite_required" });
    expect((await signup({ email: "a@example.com", invite: "wrong" }, "192.0.2.1")).status).toBe(403);
    expect((await signup({ email: "nope", invite: "once" }, "192.0.2.1")).status).toBe(400);
    expect((await signup({ email: "a@example.com", invite: "once", password: "short" }, "192.0.2.1")).status).toBe(400);
    outside.turnstileOk = false;
    expect((await signup({ email: "a@example.com", invite: "once" }, "192.0.2.1")).status).toBe(400);
    outside.turnstileOk = true;

    const made = await signup({ email: " A@Example.com ", invite: "once" }, "192.0.2.1");
    expect(made.status).toBe(200);
    expect(await read(made)).toMatchObject({ email: "a@example.com", emailVerified: false });
    expect(made.headers.get("set-cookie")).toMatch(/^clipkit_session=[0-9a-f]{64}; Path=\/; HttpOnly; Secure; SameSite=Lax; Max-Age=2592000$/);
    // The invite is used up.
    expect((await signup({ email: "b@example.com", invite: "once" }, "192.0.2.1")).status).toBe(403);
    // The password is stored as a hash, the session and the link only as hashes.
    const row = await env.DB.prepare("SELECT password_hash FROM users WHERE email = 'a@example.com'").first<{ password_hash: string }>();
    expect(row!.password_hash).toMatch(/^scrypt\$/);
    const stored = await env.DB.prepare("SELECT token_hash FROM email_tokens").all<{ token_hash: string }>();
    expect(stored.results.map((r) => r.token_hash)).not.toContain(mailToken("a@example.com", "verify"));
  });

  it("refuses a taken address without using the invite", async () => {
    const first = await account();
    await invite("second");
    const again = await signup({ email: first.email, invite: "second" }, "192.0.2.2");
    expect(again.status).toBe(409);
    expect((await env.DB.prepare("SELECT uses FROM invites WHERE code = 'second'").first<{ uses: number }>())!.uses).toBe(0);
  });

  it("gives the welcome credits only on confirmation, and only once", async () => {
    const person = await account({ verify: false });
    expect(await credits(person.cookie)).toMatchObject({ balance: 0, held: 0 });
    const token = mailToken(person.email, "verify");
    for (let at = 0; at < 2; at++) {
      const answer = await call("POST", "/api/auth/verify", { token });
      expect(await read(answer)).toEqual({ ok: true, email: person.email });
    }
    const view = await credits(person.cookie);
    expect(view.balance).toBe(100);
    expect(view.history).toHaveLength(1);
    expect(view.history[0]).toMatchObject({ kind: "signup", delta: 100 });
    expect((await call("POST", "/api/auth/verify", { token: "0".repeat(64) })).status).toBe(400);
    expect((await read(await call("GET", "/api/me", undefined, { cookie: person.cookie }))).emailVerified).toBe(true);
  });

  it("an old link does not work", async () => {
    const person = await account({ verify: false });
    await env.DB.prepare("UPDATE email_tokens SET expires_at = unixepoch() - 1 WHERE user_id = ?1").bind(person.id).run();
    expect((await call("POST", "/api/auth/verify", { token: mailToken(person.email, "verify") })).status).toBe(400);
  });

  it("closed means closed", async () => {
    const answer = await call("POST", "/api/auth/signup", { email: "c@example.com", password: PASSWORD }, { env: { SIGNUPS: "closed" } });
    expect(answer.status).toBe(403);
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
    expect(good.status).toBe(200);
    const cookie = cookieOf(good);
    expect((await call("GET", "/api/me", undefined, { cookie })).status).toBe(200);
    const out = await call("POST", "/api/auth/signout", {}, { cookie });
    expect(out.headers.get("set-cookie")).toContain("Max-Age=0");
    const after = await call("GET", "/api/me", undefined, { cookie });
    expect(after.status).toBe(401);
    expect(await read(after)).toMatchObject({ code: "not_signed_in", invite_required: true });
  });

  it("locks an address after 5 wrong passwords, also against the right one", async () => {
    const person = await account();
    for (let at = 0; at < 5; at++) expect((await signin(person.email, "wrong password!", `192.0.2.${20 + at}`)).status).toBe(401);
    const locked = await signin(person.email, PASSWORD, "192.0.2.30");
    expect(locked.status).toBe(429);
    expect(locked.headers.get("retry-after")).toBe("300");
  });

  it("does not let parallel guesses past the limit", async () => {
    const person = await account();
    const answers = await Promise.all(Array.from({ length: 12 }, () => signin(person.email, "wrong password!", "192.0.2.40")));
    expect(answers.filter((a) => a.status === 401).length).toBeLessThanOrEqual(5);
  });

  it("sends a new confirmation link to an unconfirmed account, not more than every 10 minutes", async () => {
    const person = await account({ verify: false });
    outside.reset();
    await signin(person.email, PASSWORD);
    expect(outside.mails).toHaveLength(0);
    await env.DB.prepare("UPDATE email_tokens SET created_at = created_at - 3600 WHERE user_id = ?1").bind(person.id).run();
    await signin(person.email, PASSWORD);
    expect(outside.mails).toHaveLength(1);
  });

  it("refuses changes asked by another site", async () => {
    const answer = await call("POST", "/api/auth/signout", {}, { headers: { origin: "https://evil.example" } });
    expect(answer.status).toBe(403);
    const own = await call("POST", "/api/auth/signout", {}, { headers: { origin: "https://app.test" } });
    expect(own.status).toBe(200);
    expect(own.headers.get("access-control-allow-origin")).toBe("https://app.test");
    expect(own.headers.get("access-control-allow-credentials")).toBe("true");
  });
});

describe("forgotten password", () => {
  it("sends a link only to real accounts but always answers the same", async () => {
    const person = await account();
    outside.reset();
    expect(await read(await call("POST", "/api/auth/forgot", { email: "nobody@example.com" }))).toEqual({ ok: true });
    expect(outside.mails).toHaveLength(0);
    expect(await read(await call("POST", "/api/auth/forgot", { email: person.email }))).toEqual({ ok: true });
    expect(outside.mails).toHaveLength(1);
  });

  it("sets a new password once, ends every session and confirms the address", async () => {
    const person = await account({ verify: false });
    await call("POST", "/api/auth/forgot", { email: person.email });
    const token = mailToken(person.email, "reset");
    expect((await call("POST", "/api/auth/reset", { token, password: "short" })).status).toBe(400);
    expect((await call("POST", "/api/auth/reset", { token, password: "a brand new password" })).status).toBe(200);
    expect((await call("POST", "/api/auth/reset", { token, password: "another password!" })).status).toBe(400);
    expect((await call("GET", "/api/me", undefined, { cookie: person.cookie })).status).toBe(401);
    expect((await signin(person.email, PASSWORD, "192.0.2.50")).status).toBe(401);
    const good = await signin(person.email, "a brand new password", "192.0.2.50");
    expect(await read(good)).toMatchObject({ emailVerified: true });
    expect((await credits(cookieOf(good))).balance).toBe(100);
  });
});

describe("deleting the account", () => {
  it("removes the person's rows and files, and nobody else's", async () => {
    const person = await account();
    const other = await account();
    await env.FILES.put(`u/${person.id}/uploads/x/video.mp4`, "mine");
    await env.FILES.put(`u/${person.id}/j/y/clips/0.mp4`, "mine");
    await env.FILES.put(`u/${other.id}/uploads/z/video.mp4`, "theirs");

    expect((await call("DELETE", "/api/me", undefined, { cookie: person.cookie })).status).toBe(200);
    expect((await call("GET", "/api/me", undefined, { cookie: person.cookie })).status).toBe(401);
    expect((await env.FILES.list({ prefix: `u/${person.id}/` })).objects).toHaveLength(0);
    expect((await env.FILES.list({ prefix: `u/${other.id}/` })).objects).toHaveLength(1);
    for (const table of ["users", "sessions", "email_tokens", "credit_ledger"]) {
      const column = table === "users" ? "id" : "user_id";
      const row = await env.DB.prepare(`SELECT COUNT(*) AS n FROM ${table} WHERE ${column} = ?1`).bind(person.id).first<{ n: number }>();
      expect(row!.n, table).toBe(0);
    }
    expect((await call("GET", "/api/me", undefined, { cookie: other.cookie })).status).toBe(200);
  });
});
