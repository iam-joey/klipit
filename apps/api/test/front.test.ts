// The test server (scripts/golive.mjs): its website is on a private network, and the Worker's public address serves `/api`
// only to the front there.
import { beforeAll, describe, expect, it } from "vitest";
import { call, fakeOutside } from "./helpers";

beforeAll(fakeOutside);

const FRONT = { FRONT_SECRET: "f".repeat(64) };

describe("a server with a front secret", () => {
  it("serves nothing under /api without it", async () => {
    const wrong: Record<string, string>[] = [{}, { "x-clipkit-front": "" }, { "x-clipkit-front": "f".repeat(63) }];
    for (const headers of wrong) {
      for (const [method, path] of [["GET", "/api/health"], ["GET", "/api/me"], ["POST", "/api/auth/signup"], ["OPTIONS", "/api/jobs"]] as const) {
        expect((await call(method, path, undefined, { headers, env: FRONT })).status).toBe(404);
      }
    }
  });

  it("serves its front as usual", async () => {
    const headers = { "x-clipkit-front": FRONT.FRONT_SECRET };
    expect((await call("GET", "/api/health", undefined, { headers, env: FRONT })).status).toBe(200);
    expect((await call("GET", "/api/me", undefined, { headers, env: FRONT })).status).toBe(401);
  });

  it("leaves the engine's address to its own signature", async () => {
    const answer = await call("POST", "/internal/jobs/j1/events", "{}", { env: FRONT });
    expect(answer.status).toBe(401);
  });

  it("is not asked for where none is set", async () => {
    expect((await call("GET", "/api/health")).status).toBe(200);
  });
});
