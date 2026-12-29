import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBridge } from "../../bridge/mock";
import type { InstagramScenario } from "../../bridge/mockInstagram";
import type { Card, InstagramPost } from "../../bridge/types";
import { BridgeProvider, OpenSettingsProvider } from "../../context";
import { ClipCard } from "./ClipCard";
import { PostDialog } from "./PostDialog";
import { useInstagramPosts } from "./useInstagramPosts";
import { useState } from "react";

const card = { id: "clip-1", title: "Kai waited", total: 5.6, shown: 8, label: "Banger", category: "funny", category_label: "Funny", reason: "x", scores: null, seconds: 42, preview: "/v/previews/1.mp4", preview_version: 1, poster: null, exported: [], doubtful_words: 0, risky: false, length_note: null, post: "Kai waited. #podcast", cover: "/v/covers/clip-1.jpg", cover_version: 1 } as unknown as Card;

// The test browser has no storage of its own: a small one, empty for each test.
beforeEach(() => {
  const kept = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key), clear: () => kept.clear() });
});

/** A clip card with its dialog, the way the Results screen holds them. */
function Screen({ onSettings }: { onSettings?: () => void }) {
  const instagram = useInstagramPosts("yt-abc");
  const [open, setOpen] = useState(false);
  return (
    <OpenSettingsProvider value={onSettings ?? null}>
      <ClipCard card={card} videoKey="yt-abc" ticked onTick={() => {}} instagram={{ posts: instagram.posts, onChanged: instagram.changed, onGone: instagram.forget }} onPost={() => setOpen(true)} />
      {open ? <PostDialog videoKey="yt-abc" card={card} onQueued={(made) => made.forEach(instagram.changed)} onClose={() => setOpen(false)} /> : null}
    </OpenSettingsProvider>
  );
}

function setup(instagram: InstagramScenario, { fast = true, freeze = true, onSettings }: { fast?: boolean; freeze?: boolean; onSettings?: () => void } = {}) {
  const bridge = createMockBridge("cards", { fast, freeze, instagram });
  const post = vi.spyOn(bridge, "instagramPost");
  render(
    <BridgeProvider bridge={bridge}>
      <Screen onSettings={onSettings} />
    </BridgeProvider>,
  );
  return { bridge, post };
}

async function openDialog(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "Post Kai waited to Instagram" }));
  return screen.findByRole("dialog");
}

describe("Post to Instagram", () => {
  it("says to connect Instagram in Settings first when none is connected, and goes there", async () => {
    const user = userEvent.setup();
    const onSettings = vi.fn();
    setup("empty", { onSettings });
    const dialog = await openDialog(user);
    expect(await within(dialog).findByText("Connect Instagram in Settings first.")).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Open Settings" }));
    expect(onSettings).toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("fills in the clip's caption and cover, shares to the feed, and posts now to the account picked", async () => {
    const user = userEvent.setup();
    const { post } = setup("connected");
    const dialog = await openDialog(user);
    expect((within(dialog).getByLabelText("Caption") as HTMLTextAreaElement).value).toBe("Kai waited. #podcast");
    expect(within(dialog).getByAltText("Cover for Kai waited").getAttribute("src")).toContain("/v/covers/clip-1.jpg");
    expect(within(dialog).getByRole("switch", { name: "Share to feed" }).getAttribute("aria-checked")).toBe("true");
    const button = within(dialog).getByRole("button", { name: "Post" });
    expect((button as HTMLButtonElement).disabled).toBe(true);
    await user.click(within(dialog).getByRole("checkbox", { name: "@gamingpage" }));
    await user.clear(within(dialog).getByLabelText("Caption"));
    await user.type(within(dialog).getByLabelText("Caption"), "My own words");
    await user.click(within(dialog).getByRole("button", { name: "Post" }));
    await waitFor(() => expect(post).toHaveBeenCalledTimes(1));
    expect(post.mock.calls[0][0]).toEqual({ video_key: "yt-abc", clip_id: "clip-1", title: "Kai waited", accounts: ["17841400000002"], caption: "My own words", cover: null, share_to_feed: true, post_at: null });
    expect(screen.queryByRole("dialog")).toBeNull();
    // The clip's card shows where the post stands.
    expect(await screen.findByLabelText("Instagram post for Kai waited to @gamingpage")).toBeTruthy();
  });

  it("posts to several accounts at once, and remembers who was picked", async () => {
    const user = userEvent.setup();
    const { post } = setup("connected");
    let dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("checkbox", { name: "@podcastpage" }));
    await user.click(within(dialog).getByRole("checkbox", { name: "@gamingpage" }));
    await user.click(within(dialog).getByRole("button", { name: "Post to 2 accounts" }));
    await waitFor(() => expect(post.mock.calls[0][0].accounts).toEqual(["17841400000001", "17841400000002"]));
    expect(await screen.findByLabelText("Instagram post for Kai waited to @podcastpage")).toBeTruthy();
    expect(screen.getByLabelText("Instagram post for Kai waited to @gamingpage")).toBeTruthy();
    dialog = await openDialog(user);
    expect((within(dialog).getByRole("checkbox", { name: "@podcastpage" }) as HTMLInputElement).checked).toBe(true);
  });

  it("refuses a caption over 2200 characters and an account that needs reconnecting", async () => {
    const user = userEvent.setup();
    setup("reconnect");
    const dialog = await openDialog(user);
    expect((within(dialog).getByRole("checkbox", { name: "@gamingpage" }) as HTMLInputElement).disabled).toBe(true);
    expect(within(dialog).getByText(/Its login stopped working/)).toBeTruthy();
    await user.click(within(dialog).getByRole("checkbox", { name: "@podcastpage" }));
    const caption = within(dialog).getByLabelText("Caption");
    await user.clear(caption);
    await user.click(caption);
    await user.paste("x".repeat(2201));
    expect(within(dialog).getByText(/2201 \/ 2200/)).toBeTruthy();
    expect((within(dialog).getByRole("button", { name: "Post" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("schedules a post for a time, and explains that the server has to be running then", async () => {
    const user = userEvent.setup();
    const { post } = setup("connected");
    const dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("checkbox", { name: "@podcastpage" }));
    await user.click(within(dialog).getByRole("button", { name: "Post at" }));
    expect(within(dialog).getByText(/Clipkit sends it at that time, so the server has to be running/)).toBeTruthy();
    expect(within(dialog).getByText(/when it starts again, and the clip says so/)).toBeTruthy();
    const box = within(dialog).getByLabelText("Post at") as HTMLInputElement;
    expect(box.value).not.toBe("");
    // A time that has passed cannot be chosen.
    await user.clear(box);
    await user.type(box, "2020-01-01T10:00");
    expect(within(dialog).getByText("Choose a time at least a minute ahead.")).toBeTruthy();
    expect((within(dialog).getByRole("button", { name: "Schedule post" }) as HTMLButtonElement).disabled).toBe(true);
    await user.clear(box);
    await user.type(box, "2099-01-02T10:00");
    await user.click(within(dialog).getByRole("button", { name: "Schedule post" }));
    await waitFor(() => expect(post).toHaveBeenCalled());
    expect(post.mock.calls[0][0].post_at).toBe(Math.floor(new Date("2099-01-02T10:00").getTime() / 1000));
    expect(await screen.findByText(/@podcastpage: Scheduled for/)).toBeTruthy();
    // It can be cancelled from the card.
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByLabelText("Instagram post for Kai waited to @podcastpage")).toBeNull());
  });

  it("can use another picture as the cover, and go back to the clip's own", async () => {
    const user = userEvent.setup();
    const { post } = setup("connected");
    const dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("checkbox", { name: "@podcastpage" }));
    await user.click(within(dialog).getByRole("button", { name: "Choose another picture…" }));
    expect(await within(dialog).findByText(/Your picture will be the cover/)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Use the clip’s cover" }));
    expect(within(dialog).getByText(/The clip’s own cover picture will be the cover/)).toBeTruthy();
    await user.click(within(dialog).getByRole("button", { name: "Choose another picture…" }));
    await user.click(await within(dialog).findByRole("button", { name: "Post" }));
    await waitFor(() => expect(post.mock.calls[0][0].cover).toBe("/Users/you/Pictures/logo.png"));
  });

  it("shows each step as the post goes through, then Posted with a link to the reel", async () => {
    const user = userEvent.setup();
    const bridge = createMockBridge("cards", { fast: true, freeze: false, instagram: "connected" });
    const open = vi.spyOn(bridge, "openUrl");
    render(
      <BridgeProvider bridge={bridge}>
        <Screen />
      </BridgeProvider>,
    );
    const dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("checkbox", { name: "@podcastpage" }));
    await user.click(within(dialog).getByRole("button", { name: "Post" }));
    const line = await screen.findByLabelText("Instagram post for Kai waited to @podcastpage");
    expect(line).toBeTruthy();
    await waitFor(() => expect(within(screen.getByLabelText("Instagram post for Kai waited to @podcastpage")).getByText(/Posted to @podcastpage/)).toBeTruthy(), { timeout: 3000 });
    await user.click(screen.getByRole("button", { name: "View reel" }));
    expect(open).toHaveBeenCalledWith(expect.stringContaining("https://www.instagram.com/reel/"));
  });

  it("says why a post failed in plain words, and Retry tries it again", async () => {
    const user = userEvent.setup();
    const { bridge } = setup("connected", { freeze: false });
    const retry = vi.spyOn(bridge, "instagramRetry");
    const dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("checkbox", { name: "@podcastpage" }));
    await user.clear(within(dialog).getByLabelText("Caption"));
    await user.click(within(dialog).getByLabelText("Caption"));
    await user.paste("Make it fail [fail]");
    await user.click(within(dialog).getByRole("button", { name: "Post" }));
    expect(await screen.findByText("Instagram does not accept this video's format.", {}, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText("Not posted to @podcastpage")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(retry).toHaveBeenCalledTimes(1));
  });
});

describe("the posts of a clip", () => {
  it("are listed as one line each", async () => {
    const bridge = createMockBridge("cards", { fast: true, freeze: true, instagram: "connected" });
    await bridge.instagramPost({ video_key: "yt-abc", clip_id: "clip-1", title: "Kai waited", accounts: ["17841400000001", "17841400000002"], caption: "", cover: null, share_to_feed: true, post_at: null });
    const posts: InstagramPost[] = await bridge.instagramPosts("yt-abc");
    expect(posts.map((post) => post.username)).toEqual(["podcastpage", "gamingpage"]);
  });
});
