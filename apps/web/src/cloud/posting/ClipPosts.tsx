// Posting from a job's page: a button on each clip, and under it where that clip went or is going.

import { Suspense, useCallback, useEffect, useState } from "react";
import type { Clip } from "../../bridge/cloudApi";
import type { Problem } from "../../bridge/types";
import { toProblem } from "../../lib/problem";
import { Button } from "../../ui";
import { FormError } from "../form";
import { lazyPage } from "../lazyPage";
import { useServices } from "../services";
import { useUser } from "../session";
import { PLATFORM_NAMES, type SocialAccount, type SocialPost } from "./api";

const PostDialog = lazyPage(() => import("./PostDialog").then((made) => made.PostDialog));

/** How often posts on their way are asked about. */
const POLL_MS = 10_000;

export interface Posting {
  accounts: SocialAccount[];
  posts: SocialPost[];
  refresh(): void;
  problem: Problem | null;
}

/** The accounts and this job's posts; null when posting is not open. */
export function usePosting(jobId: string): Posting | null {
  const { posting, pollMs } = useServices();
  const open = !!useUser().posting?.length && !!posting;
  const [accounts, setAccounts] = useState<SocialAccount[]>([]);
  const [posts, setPosts] = useState<SocialPost[]>([]);
  const [problem, setProblem] = useState<Problem | null>(null);
  const refresh = useCallback(() => {
    posting!.posts(jobId).then(
      (found) => (setPosts(found), setProblem(null)),
      (thrown) => setProblem(toProblem(thrown)),
    );
  }, [posting, jobId]);
  useEffect(() => {
    if (!open) return;
    refresh();
    posting!.social().then(
      (social) => setAccounts(social.accounts.filter((account) => social.platforms.includes(account.platform))),
      (thrown) => setProblem(toProblem(thrown)),
    );
  }, [open, posting, refresh]);
  const moving = posts.some((post) => post.state === "waiting" || post.state === "sending" || post.state === "processing");
  useEffect(() => {
    if (!open || !moving) return;
    // The tests' quick clock is kept; a person's page asks every 10 seconds.
    const timer = setInterval(refresh, Math.min(POLL_MS, pollMs * 5));
    return () => clearInterval(timer);
  }, [open, moving, refresh, pollMs]);
  return open ? { accounts, posts, refresh, problem } : null;
}

function words(post: SocialPost): string {
  switch (post.state) {
    case "waiting":
      // With a note, it was tried already: the note says what happened.
      if (post.note) return "Waiting to try again";
      return Date.parse(post.postAt) > Date.now() ? `Scheduled for ${new Date(post.postAt).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })}` : "Starts within a minute";
    case "sending":
      return "Uploading";
    case "processing":
      return `${PLATFORM_NAMES[post.platform]} is processing it`;
    case "posted":
      return "Posted";
    case "failed":
      return "Not posted";
    case "unsure":
      return "Not sure it was posted";
  }
}

function PostLine({ post, refresh }: { post: SocialPost; refresh: () => void }) {
  const { posting } = useServices();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  async function act(work: () => Promise<void>) {
    setBusy(true);
    setProblem(null);
    try {
      await work();
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
    setBusy(false);
    refresh();
  }
  const name = `${PLATFORM_NAMES[post.platform]}, ${post.account}`;
  const button = (label: string, work: () => Promise<void>) => (
    <Button variant="plain" disabled={busy} aria-label={`${label}: ${name}`} onClick={() => void act(work)}>
      {label}
    </Button>
  );
  return (
    <li className="post-line">
      <span className="small">
        <strong>{name}</strong>: {words(post)}
      </span>
      {post.note ? <span className="muted small">{post.note}</span> : null}
      <span className="row">
        {post.url ? (
          <a className="small" href={post.url} target="_blank" rel="noreferrer">
            Open
          </a>
        ) : null}
        {post.state === "waiting" ? button("Cancel", () => posting!.remove(post.id)) : null}
        {post.state === "failed" ? button("Try again", () => posting!.retry(post.id)) : null}
        {post.state === "unsure" ? button("It is there", () => posting!.answer(post.id, true)) : null}
        {post.state === "unsure" ? button("It is not there: post again", () => posting!.answer(post.id, false)) : null}
        {post.state === "failed" || post.state === "posted" ? button("Remove", () => posting!.remove(post.id)) : null}
      </span>
      <FormError problem={problem} />
    </li>
  );
}

export function ClipPosts({ jobId, clip, aiMade, posting }: { jobId: string; clip: Clip; aiMade: boolean; posting: Posting }) {
  const [asking, setAsking] = useState(false);
  const mine = posting.posts.filter((post) => post.clip === clip.n);
  return (
    // Its button stands beside the clip's others; where the clip went is listed under them.
    <div className="clip-posts">
      <Button onClick={() => setAsking(true)}>Post…</Button>
      {mine.length ? (
        <ul className="post-lines" aria-label={`Posts of ${clip.title}`}>
          {mine.map((post) => (
            <PostLine key={post.id} post={post} refresh={posting.refresh} />
          ))}
        </ul>
      ) : null}
      {asking ? (
        <Suspense fallback={null}>
          <PostDialog
            jobId={jobId}
            clip={clip}
            aiMade={aiMade}
            accounts={posting.accounts}
            onClose={() => setAsking(false)}
            onPosted={() => {
              setAsking(false);
              posting.refresh();
            }}
          />
        </Suspense>
      ) : null}
    </div>
  );
}
