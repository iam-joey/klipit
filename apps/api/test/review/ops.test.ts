// Security review of the admin actions (SECURITY-REVIEW-ops.md). The tests fail until the finding they name is fixed.
import { env } from "cloudflare:workers";
import { beforeAll, describe, expect, it } from "vitest";
import type { Env } from "../../src/env";
import { call, fakeOutside } from "../helpers";

const SECRET = "review-admin-secret-0123456789-abcdefgh";
const admin = (ip: string, secret?: string) =>
  call("POST", "/internal/admin/invites", {}, {
    ip,
    headers: secret ? { authorization: `Bearer ${secret}` } : {},
    env: { ADMIN_SECRET: SECRET } as Partial<Env>,
  });
const rows = async () => (await env.DB.prepare("SELECT COUNT(*) AS n FROM audit").first<{ n: number }>())!.n;

beforeAll(fakeOutside);

describe("admin actions", () => {
  it("L1: requests that carry no secret do not lock the founder out", async () => {
    // Any web page open in the founder's browser can send these from the founder's own address.
    for (let i = 0; i < 6; i++) await admin("192.0.2.61");
    expect((await admin("192.0.2.61", SECRET)).status).toBe(200);
  });

  it("L2: listing the invite codes leaves an audit row, as every action does", async () => {
    const before = await rows();
    expect((await admin("192.0.2.62", SECRET)).status).toBe(200);
    expect(await rows()).toBe(before + 1);
  });
});
