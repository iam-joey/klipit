import { useState } from "react";
import type { InstagramPost } from "../../bridge/types";
import { useBridge } from "../../context";
import { isOpen, stepText } from "../../lib/instagram";
import { toProblem } from "../../lib/problem";
import { Button, Spinner } from "../../ui";

/** Where one clip stands with one Instagram account: waiting, which step it is at, posted with a link, or failed with why and Retry. */
export function PostLine({ post, onChanged, onGone }: { post: InstagramPost; onChanged: (post: InstagramPost) => void; onGone: (id: string) => void }) {
  const bridge = useBridge();
  const [trouble, setTrouble] = useState<string | null>(null);
  const working = isOpen(post) && post.state !== "queued";
  const waiting = post.state === "queued";

  const run = (action: Promise<unknown>) => action.then(() => setTrouble(null), (thrown) => setTrouble(toProblem(thrown).message));
  const retry = () => run(bridge.instagramRetry(post.id).then(onChanged));
  const remove = () => run(bridge.instagramRemovePost(post.id).then(() => onGone(post.id)));

  return (
    <div className={`ig-post ${post.state}`} role="status" aria-label={`Instagram post for ${post.title} to @${post.username}`}>
      {working ? <Spinner /> : null}
      <div className="ig-post-text">
        <strong>
          {post.state === "posted" ? `${post.practice ? "Practice post for" : "Posted to"} @${post.username}` : post.state === "failed" ? `Not posted to @${post.username}` : `@${post.username}: ${stepText(post)}`}
        </strong>
        {post.state === "failed" ? <span className="small">{post.detail}</span> : null}
        {post.state === "posted" ? <span className="small muted">{post.detail ?? (post.practice ? "Nothing was really posted: this was the practice mode." : "It is live on Instagram.")}</span> : null}
        {waiting && post.detail ? <span className="small muted">{post.detail}</span> : null}
        {working && post.detail ? <span className="small muted">{post.detail}</span> : null}
        {post.cover_note ? <span className="small muted">Cover: {post.cover_note}</span> : null}
        {trouble ? <span className="small" style={{ color: "var(--bad)" }}>{trouble}</span> : null}
      </div>
      {post.state === "posted" && post.permalink && !post.practice ? (
        <Button onClick={() => void bridge.openUrl(post.permalink!).catch((thrown) => setTrouble(toProblem(thrown).message))}>View reel</Button>
      ) : null}
      {post.state === "failed" ? <Button onClick={() => void retry()}>Retry</Button> : null}
      {waiting ? (
        <Button variant="plain" onClick={() => void remove()}>
          {post.post_at ? "Cancel" : "Remove"}
        </Button>
      ) : null}
      {post.state === "failed" || post.state === "posted" ? (
        <Button variant="plain" aria-label={`Clear this line for @${post.username}`} onClick={() => void remove()}>
          Clear
        </Button>
      ) : null}
    </div>
  );
}
