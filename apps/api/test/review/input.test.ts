// Review: odd but valid JSON must be refused as bad input, never crash.
import { beforeAll, describe, expect, it } from "vitest";
import { account, call, fakeOutside } from "../helpers";

beforeAll(fakeOutside);

describe("odd input", () => {
  it("L2: an upload type that names an Object property is a 400", async () => {
    const who = await account();
    for (const type of ["constructor", "__proto__", "toString"]) {
      const response = await call("POST", "/api/uploads", { name: "a.mp4", size: 100, type }, { cookie: who.cookie });
      expect(response.status, type).toBe(400);
    }
  });

  it("L2: an object where a number belongs is a 400", async () => {
    const who = await account();
    const body = `{"source":{"type":"youtube","url":"https://youtu.be/dQw4w9WgXcQ"},"options":{"maxClips":{"toString":1,"valueOf":1}}}`;
    expect((await call("POST", "/api/jobs", body, { cookie: who.cookie })).status).toBe(400);
  });
});
