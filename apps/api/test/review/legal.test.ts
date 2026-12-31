// Security review of the privacy and terms work (SECURITY-REVIEW-legal.md). Each test states what must hold; it fails
// until its finding is fixed.
import { env } from "cloudflare:workers";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Env } from "../../src/env";
import { account, call, fakeOutside, outside } from "../helpers";

const SECRET = "test-admin-secret-0123456789abcdef";
const ON: Partial<Env> = { ADMIN_SECRET: SECRET };
let caller = 0;
const admin = (action: string, body: object) =>
  call("POST", `/internal/admin/${action}`, body, { ip: `198.51.100.${++caller}`, headers: { authorization: `Bearer ${SECRET}` }, env: ON });

const everything = async () => {
  const rows: unknown[] = [];
  for (const table of ["users", "credit_ledger", "audit", "invites", "job_events", "purges"]) {
    rows.push(...(await env.DB.prepare(`SELECT * FROM ${table}`).all()).results);
  }
  return JSON.stringify(rows);
};

describe("legal review", () => {
  beforeEach(() => {
    outside.reset();
    fakeOutside();
  });

  // L1. The policy: what stays after deletion is "without your email address". Staff notes are kept word for word.
  it("L1: an address typed into a staff note does not outlive the account", async () => {
    const who = await account();
    expect((await admin("grant", { user: who.email, credits: 5, ref: "review-l1", reason: `goodwill, asked by ${who.email}` })).status).toBe(200);
    expect((await call("DELETE", "/api/me", {}, { cookie: who.cookie })).status).toBe(200);
    const { results } = await env.DB.prepare("SELECT detail_json FROM credit_ledger WHERE user_id = ?1").bind(who.id).all();
    expect(JSON.stringify(results)).not.toContain(who.email);
  });

  it("L1: nor does one in an invite's note", async () => {
    expect((await admin("invite", { code: "review-l1-code", note: "for friend-l1@example.org" })).status).toBe(200);
    expect(await everything()).not.toContain("friend-l1@example.org");
  });

  // L1. The policy: our logs record no email addresses. The reason for disabling an account is logged as typed.
  it("L1: an address typed into the reason for disabling an account is not logged", async () => {
    const who = await account();
    const warn = vi.spyOn(console, "warn");
    expect((await admin("disable", { user: who.email, reason: `complaint about ${who.email}` })).status).toBe(200);
    const logged = JSON.stringify(warn.mock.calls);
    warn.mockRestore();
    expect(logged).toContain("account disabled");
    expect(logged).not.toContain(who.email);
  });
});
