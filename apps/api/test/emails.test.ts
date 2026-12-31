import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { accountDeletedEmail, alreadyHaveAccountEmail, costAlertEmail, escapeHtml, resetEmail, verifyEmail, type Email } from "../src/emails";
import { account, call, fakeOutside, invite, outside, PASSWORD } from "./helpers";

beforeAll(fakeOutside);
beforeEach(() => outside.reset());

const SITE = "https://app.test";

/** What holds for every email: branded, both forms, nothing loaded, and links to our own site only. */
function plain(email: Email): string[] {
  expect(email.subject).toMatch(/Clipkit/);
  expect(email.text).toMatch(/\n\nClipkit$/);
  expect(email.html.startsWith("<!doctype html>")).toBe(true);
  expect(email.html).toContain(">Clipkit</p>");
  expect(email.html).not.toMatch(/<(img|script|link|iframe|object|video|audio|form)\b|\bsrc=|url\(|@import|background=/i);
  const links = [...email.html.matchAll(/href="([^"]*)"/g)].map((found) => found[1]!);
  const written = [...`${email.text}\n${email.html}`.matchAll(/[a-z]+:\/\/[^\s"<]+/gi)].map((found) => found[0]);
  for (const url of [...links, ...written]) expect(new URL(url).origin).toBe(SITE);
  // The HTML says what the text says.
  for (const line of email.text.split("\n").slice(0, -1)) {
    if (line && !line.endsWith(":") && !line.startsWith(SITE)) expect(email.html).toContain(escapeHtml(line));
  }
  return links;
}

describe("the emails", () => {
  it("confirm and reset carry their link, after `#`, as a button and written out", () => {
    for (const [email, url] of [
      [verifyEmail(`${SITE}/`, "abc123"), `${SITE}/verify#token=abc123`],
      [resetEmail(SITE, "abc123"), `${SITE}/reset#token=abc123`],
    ] as const) {
      expect(plain(email)).toEqual([url, url]);
      expect(email.text).toContain(url);
    }
  });

  it("the others say what happened", () => {
    expect(plain(alreadyHaveAccountEmail(SITE))).toContain(`${SITE}/forgot`);
    expect(plain(accountDeletedEmail(SITE))).toContain(`${SITE}/`);
    const alert = costAlertEmail(SITE, 80, 81.5, 100);
    expect(plain(alert)).toEqual([]);
    expect(alert.subject).toBe("Clipkit: 80% of the daily cost cap is used");
    expect(alert.text).toContain("81.50 USD of 100 USD");
  });

  it("escape what goes into the HTML", () => {
    expect(verifyEmail(SITE, '"><img src=x>').html).not.toContain("<img");
  });

  it("go out with both forms: sign-up, a second sign-up, reset and deletion", async () => {
    const who = await account();
    await invite(`again-${who.email}`);
    await call("POST", "/api/auth/signup", { email: who.email, password: PASSWORD, invite: `again-${who.email}`, turnstile: "token" }, { ip: who.ip });
    await call("POST", "/api/auth/forgot", { email: who.email, turnstile: "token" }, { ip: who.ip });
    expect((await call("DELETE", "/api/me", { password: PASSWORD }, { cookie: who.cookie })).status).toBe(200);
    const sent = outside.mails.filter((mail) => mail.to === who.email);
    expect(sent.map((mail) => mail.subject)).toEqual([
      "Confirm your email for Clipkit",
      "You already have a Clipkit account",
      "Set a new Clipkit password",
      "Your Clipkit account is deleted",
    ]);
    for (const mail of sent) plain(mail);
  });

  it("do not stop a deletion when they cannot be sent", async () => {
    const who = await account();
    const response = await call("DELETE", "/api/me", { password: PASSWORD }, { cookie: who.cookie, env: { RESEND_API_KEY: "" } });
    expect(response.status).toBe(200);
    expect(outside.mails.filter((mail) => mail.subject.includes("deleted"))).toEqual([]);
  });
});
