// SECURITY-REVIEW-faceless-web.md. These state what must hold; they fail until it does.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { account, call, fakeOutside, grant, outside } from "../helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.prepare("DELETE FROM rate_events").run();
});

describe("the address backstop (SECURITY-REVIEW-faceless.md, M2)", () => {
  it("M1: refuses a street address that is followed by a town or by the next sentence", async () => {
    const who = await account();
    await grant(who.id, 100);
    const addresses = [
      "Visit 12 Baker Street London",
      "Rohan lives at 12 Baker Street. Visit him.",
      "A walk to 45 MG Road Bengaluru",
      "The house at 12 Park Avenue New York",
    ];
    for (const idea of addresses) {
      const response = await call("POST", "/api/faceless/scripts", { idea }, { cookie: who.cookie });
      await env.DB.prepare("UPDATE jobs SET status = 'cancelled' WHERE user_id = ?1").bind(who.id).run();
      expect([idea, response.status]).toEqual([idea, 400]);
    }
  });
});
