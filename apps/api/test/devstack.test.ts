import { describe, expect, it } from "vitest";
import standIn from "../../../scripts/dev-stack/all_on_worker";

describe("the stand-in API of `dev-stack.mjs --all-on`", () => {
  it("serves nothing unless the site and the API are this computer", async () => {
    // It signs a payment for whoever asks: deployed, that would give credits away.
    for (const [APP_URL, API_URL] of [
      ["https://clipkit.example", "https://clipkit.example"],
      ["http://localhost:8870", "https://clipkit.example"],
      ["http://localhost.example", "http://127.0.0.1:8871"],
      ["", ""],
    ]) {
      const answer = await standIn.fetch(new Request("http://127.0.0.1/api/__fake/pay?session=x"), { APP_URL, API_URL } as never, {} as never);
      expect(answer.status, `${APP_URL} ${API_URL}`).toBe(503);
    }
    const here = await standIn.fetch(new Request("http://127.0.0.1/api/__fake/pay?session=x"), { APP_URL: "http://localhost:8870", API_URL: "http://127.0.0.1:8871" } as never, {} as never);
    expect(here.status).toBe(404);
  });
});
