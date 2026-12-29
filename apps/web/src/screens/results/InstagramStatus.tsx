import { type ReactNode, useEffect, useState } from "react";
import type { InstagramPost } from "../../bridge/types";
import { useBridge } from "../../context";
import { isIndeterminate, isOpen, overallPercent, POST_STEPS, progressText, stepOf, stepText } from "../../lib/instagram";
import { toProblem } from "../../lib/problem";
import { Button } from "../../ui";

/** The time in seconds since 1970, moving on every second while `running` (for the clock of Instagram's processing). */
function useNow(running: boolean) {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    if (!running) return;
    setNow(Date.now() / 1000);
    const timer = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(timer);
  }, [running]);
  return now;
}

/**
 * The four steps of a post and one bar across all of them. The step it is at is lit, the ones before it are ticked, the one it failed at is red.
 * Everything keeps its place from one step to the next: only the words and the fill change.
 */
export function PostProgress({ post, now, note }: { post: InstagramPost; now: number; note?: ReactNode }) {
  const at = stepOf(post);
  const failed = post.state === "failed";
  const percent = overallPercent(post);
  const before = at === null ? 0 : POST_STEPS.slice(0, at).reduce((sum, step) => sum + step.weight, 0);
  const moving = isIndeterminate(post) && at !== null;
  const detail = failed || post.state === "posted" ? "" : progressText(post, now);
  return (
    <div className="ig-progress">
      <ol className="ig-flow" aria-label="Steps">
        {POST_STEPS.map((step, index) => {
          const kind = at === null || index > at ? "todo" : index < at ? "done" : failed ? "failed" : post.state === "posted" ? "done" : "current";
          return (
            <li key={step.state} className={`ig-flowstep ${kind}`} aria-current={kind === "current" ? "step" : undefined} aria-label={`${step.label}: ${{ done: "done", current: "now", failed: "failed", todo: "not yet" }[kind]}`}>
              <span className="ig-flowstep-icon" aria-hidden>
                {kind === "done" ? (
                  <svg width="10" height="10" viewBox="0 0 14 14"><path d="M2.5 7.5l3 3 6-7" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" /></svg>
                ) : kind === "failed" ? (
                  <svg width="10" height="10" viewBox="0 0 14 14"><path d="M3.5 3.5l7 7M10.5 3.5l-7 7" fill="none" stroke="currentColor" strokeWidth="2.6" strokeLinecap="round" /></svg>
                ) : kind === "current" ? (
                  <span className="ig-flowstep-dot" />
                ) : null}
              </span>
              <span className="ig-flowstep-label">{step.label}</span>
            </li>
          );
        })}
      </ol>
      <div className="ig-bar" role="progressbar" aria-label="Posting progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-valuetext={detail ? `${percent}%, ${detail}` : `${percent}%`}>
        <span className="ig-bar-fill" style={{ width: `${percent}%` }} />
        {moving ? <span className="ig-bar-sheen" style={{ left: `${before}%`, width: `${POST_STEPS[at].weight}%` }} /> : null}
      </div>
      <span className={`small ig-progress-detail ${failed ? "" : "muted"}`}>{failed || post.state === "posted" ? note : detail}</span>
    </div>
  );
}

/** Where one clip stands with one Instagram account: waiting, which step it is at, posted with a link, or failed with why and Retry. */
export function PostLine({ post, onChanged, onGone }: { post: InstagramPost; onChanged: (post: InstagramPost) => void; onGone: (id: string) => void }) {
  const bridge = useBridge();
  const [trouble, setTrouble] = useState<string | null>(null);
  const waiting = post.state === "queued";
  const showBar = post.state !== "queued" && (isOpen(post) || post.state === "posted" || stepOf(post) !== null);
  const now = useNow(post.state === "processing");

  const run = (action: Promise<unknown>) => action.then(() => setTrouble(null), (thrown) => setTrouble(toProblem(thrown).message));
  const retry = () => run(bridge.instagramRetry(post.id).then(onChanged));
  const remove = () => run(bridge.instagramRemovePost(post.id).then(() => onGone(post.id)));

  const actions = (
    <>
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
    </>
  );
  const postedNote = post.detail ?? (post.practice ? "Nothing was really posted: this was the practice mode." : "It is live on Instagram.");

  return (
    <div className={`ig-post ${post.state}${showBar ? " with-bar" : ""}`} role="status" aria-label={`Instagram post for ${post.title} to @${post.username}`}>
      <div className="ig-post-text">
        <div className="ig-post-head">
          <strong>
            {post.state === "posted" ? `${post.practice ? "Practice post for" : "Posted to"} @${post.username}` : post.state === "failed" ? `Not posted to @${post.username}` : `@${post.username}: ${stepText(post)}`}
          </strong>
          {showBar ? (
            <span className="ig-post-end">
              <span className="ig-percent">{overallPercent(post)}%</span>
              {actions}
            </span>
          ) : null}
        </div>
        {showBar ? <PostProgress post={post} now={now} note={post.state === "failed" ? post.detail : postedNote} /> : null}
        {!showBar && post.state === "failed" ? <span className="small">{post.detail}</span> : null}
        {waiting && post.detail ? <span className="small muted">{post.detail}</span> : null}
        {post.cover_note ? <span className="small muted">Cover: {post.cover_note}</span> : null}
        {trouble ? <span className="small" style={{ color: "var(--bad)" }}>{trouble}</span> : null}
      </div>
      {showBar ? null : actions}
    </div>
  );
}
