import { describe, expect, it } from "vitest";
import type { InstagramPost } from "../bridge/types";
import { latestPerAccount, localValue, secondsOf, stepText, withPost } from "./instagram";

const post = (patch: Partial<InstagramPost>): InstagramPost => ({
  id: "p1", video_key: "v", clip_id: "c1", title: "t", account: "a1", username: "one", caption: "", cover: null, share_to_feed: true, post_at: null, state: "queued", detail: null, cover_note: null,
  late_secs: null, late_closed: false, media_id: null, permalink: null, attempts: 0, retry_at: null, unsure: false, created_at: 100, updated_at: 100, posted_at: null, practice: false, ...patch,
});

describe("what a post says it is doing", () => {
  it("names each step, and a post for later says when", () => {
    expect(stepText(post({ state: "exporting" }))).toBe("Exporting the clip");
    expect(stepText(post({ state: "uploading" }))).toBe("Uploading to Instagram");
    expect(stepText(post({ state: "processing" }))).toBe("Instagram is processing it");
    expect(stepText(post({ state: "posted" }))).toBe("Posted");
    expect(stepText(post({ state: "queued" }))).toBe("Waiting");
    expect(stepText(post({ state: "queued", post_at: 2_000 }), 1_000)).toMatch(/^Scheduled for /);
    expect(stepText(post({ state: "queued", retry_at: 2_000 }), 1_000)).toBe("Waiting to try again");
  });
});

describe("the time of a post", () => {
  it("goes to and from the value of a date and time box in the Mac's own clock", () => {
    const seconds = secondsOf("2026-12-02T15:30")!;
    expect(localValue(seconds)).toBe("2026-12-02T15:30");
    expect(secondsOf("")).toBeNull();
    expect(secondsOf("not a time")).toBeNull();
  });
});

describe("the posts of a clip", () => {
  it("show the latest for each account, and an event changes or adds one", () => {
    const posts = [post({ id: "a", created_at: 1, state: "failed" }), post({ id: "b", created_at: 2, state: "posted" }), post({ id: "c", account: "a2", username: "two", created_at: 1 }), post({ id: "d", clip_id: "other" })];
    expect(latestPerAccount(posts, "c1").map((p) => p.id)).toEqual(["b", "c"]);
    expect(withPost(posts, post({ id: "c", account: "a2", username: "two", state: "posted" })).find((p) => p.id === "c")?.state).toBe("posted");
    expect(withPost(posts, post({ id: "e" }))).toHaveLength(5);
  });
});
