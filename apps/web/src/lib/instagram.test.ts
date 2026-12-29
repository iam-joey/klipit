import { describe, expect, it } from "vitest";
import type { InstagramPost, InstagramSnapshot } from "../bridge/types";
import { agoText, captionStart, clockText, compactCount, countText, latestReading, postedNewestFirst, totalsOf, watchText, isIndeterminate, latestPerAccount, localValue, overallPercent, progressText, secondsOf, stepOf, stepText, withPost } from "./instagram";

const post = (patch: Partial<InstagramPost>): InstagramPost => ({
  id: "p1", video_key: "v", clip_id: "c1", title: "t", account: "a1", username: "one", caption: "", cover: null, share_to_feed: true, post_at: null, state: "queued", detail: null, cover_note: null,
  late_secs: null, late_closed: false, media_id: null, permalink: null, attempts: 0, retry_at: null, unsure: false, created_at: 100, updated_at: 100, posted_at: null, practice: false, progress: { since: 0, fraction: null, bytes_sent: 0, bytes_total: 0 }, failed_step: null, ...patch,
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

const at = (state: InstagramPost["state"], progress: Partial<InstagramPost["progress"]> = {}, patch: Partial<InstagramPost> = {}) =>
  post({ state, progress: { since: 1_000, fraction: null, bytes_sent: 0, bytes_total: 0, ...progress }, ...patch });

describe("how far along a post is, over all four steps", () => {
  it("fills 35% for the export, 35% for the upload, 25% for Instagram and 5% for publishing", () => {
    expect(overallPercent(at("queued"))).toBe(0);
    expect(overallPercent(at("exporting", { fraction: 0 }))).toBe(0);
    expect(overallPercent(at("exporting", { fraction: 0.5 }))).toBe(18);
    expect(overallPercent(at("uploading", { fraction: 0 }))).toBe(35);
    expect(overallPercent(at("uploading", { fraction: 0.5 }))).toBe(53);
    expect(overallPercent(at("uploading", { fraction: 1 }))).toBe(70);
    // Instagram's processing gives no percentage: the bar waits at the end of the upload, and moves by itself.
    expect(overallPercent(at("processing"))).toBe(70);
    expect(overallPercent(at("publishing"))).toBe(95);
    expect(overallPercent(at("posted"))).toBe(100);
  });

  it("never goes past the step it is at, whatever the number says", () => {
    expect(overallPercent(at("exporting", { fraction: 7 }))).toBe(35);
    expect(overallPercent(at("exporting", { fraction: -1 }))).toBe(0);
  });

  it("stands where a post failed, with what was done by then, and says nothing when the step is not known", () => {
    expect(overallPercent(at("failed", { fraction: 0.4 }, { failed_step: "uploading" }))).toBe(49);
    expect(overallPercent(at("failed", {}, { failed_step: "processing" }))).toBe(70);
    expect(stepOf(at("failed", {}, { failed_step: "processing" }))).toBe(2);
    expect(stepOf(at("failed"))).toBeNull();
    expect(overallPercent(at("failed"))).toBe(0);
  });

  it("knows which steps have no percentage", () => {
    expect(["exporting", "uploading", "processing", "publishing"].map((state) => isIndeterminate(at(state as InstagramPost["state"])))).toEqual([false, false, true, true]);
  });
});

describe("the line under the bar", () => {
  it("gives the export's percent, the upload's bytes, Instagram's time so far and publishing", () => {
    expect(progressText(at("exporting", { fraction: 0.426 }))).toBe("Making the clip at full quality · 43%");
    expect(progressText(at("exporting"))).toBe("Making the clip at full quality…");
    expect(progressText(at("uploading", { fraction: 0.25, bytes_sent: 12_000_000, bytes_total: 48_000_000 }))).toBe("Sending the video · 12 MB of 48 MB");
    expect(progressText(at("processing", { since: 1_000 }), 1_042)).toBe("0:42 · usually about a minute");
    expect(progressText(at("processing", { since: 1_000 }), 1_000 + 12 * 60 + 5)).toBe("12:05 · usually about a minute");
    expect(progressText(at("publishing"))).toBe("Publishing…");
  });

  it("counts a clock from nothing, never from 1970, when the step has no start", () => {
    expect(progressText(at("processing", { since: 0 }), 1_700_000_000)).toBe("0:00 · usually about a minute");
    expect(clockText(-3)).toBe("0:00");
  });
});

describe("numbers in plain words", () => {
  it("shortens counts and says one view in the singular", () => {
    expect(compactCount(0)).toBe("0");
    expect(compactCount(850)).toBe("850");
    expect(compactCount(1234)).toBe("1.2K");
    expect(compactCount(12_400)).toBe("12.4K");
    expect(compactCount(120_000)).toBe("120K");
    expect(compactCount(1_250_000)).toBe("1.3M");
    expect(countText(12_400, "view")).toBe("12.4K views");
    expect(countText(1, "view")).toBe("1 view");
    expect(countText(1, "person", "people")).toBe("1 person");
  });

  it("says watch time as seconds, minutes and hours", () => {
    expect(watchText(6500)).toBe("7s");
    expect(watchText(62_000)).toBe("1m 2s");
    expect(watchText(120_000)).toBe("2m");
    expect(watchText(3 * 3600_000 + 12 * 60_000)).toBe("3h 12m");
  });

  it("says how long ago", () => {
    expect(agoText(1000, 1030)).toBe("just now");
    expect(agoText(1000, 1000 + 12 * 60)).toBe("12 min ago");
    expect(agoText(1000, 1000 + 3 * 3600)).toBe("3 h ago");
    expect(agoText(1000, 1000 + 2 * 86_400)).toBe("2 days ago");
  });

  it("cuts a caption at its first line and at a word", () => {
    expect(captionStart("Kai waited.\n#podcast", "t")).toBe("Kai waited.");
    expect(captionStart("", "The title")).toBe("The title");
    const long = captionStart("word ".repeat(40), "t", 30);
    expect(long.endsWith("…") && long.length <= 31).toBe(true);
  });
});

describe("what was posted", () => {
  const reading = (patch: Partial<InstagramSnapshot>): InstagramSnapshot => ({ taken_at: 1, views: null, reach: null, likes: null, comments: null, shares: null, saved: null, total_interactions: null, avg_watch_ms: null, total_watch_ms: null, ...patch });

  it("lists posted reels with a media id, newest first", () => {
    const list = postedNewestFirst([
      post({ id: "old", state: "posted", media_id: "m1", posted_at: 100 }),
      post({ id: "new", state: "posted", media_id: "m2", posted_at: 300 }),
      post({ id: "failed", state: "failed", media_id: null }),
      post({ id: "queued", state: "queued" }),
      post({ id: "nolink", state: "posted", media_id: null, posted_at: 400 }),
    ]);
    expect(list.map((p) => p.id)).toEqual(["new", "old"]);
  });

  it("takes the latest reading and adds up the totals, leaving out what nobody has", () => {
    const stats = { post_id: "p", media_id: "m", last_try: 5, thumbnail_url: null, note: null, snapshots: [reading({ taken_at: 1, views: 5 }), reading({ taken_at: 2, views: 9 })] };
    expect(latestReading(stats)?.views).toBe(9);
    expect(latestReading(undefined)).toBeNull();
    expect(totalsOf([reading({ views: 10, likes: 1 }), null, reading({ views: 5 })])).toEqual({ views: 15, likes: 1, comments: null, shares: null, saved: null });
    expect(totalsOf([null]).views).toBeNull();
  });
});
