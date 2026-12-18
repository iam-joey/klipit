import { useState } from "react";
import type { Boost } from "../../bridge/boost";
import type { BoostPick, BoostPicks, InstagramPost } from "../../bridge/types";
import { VERDICT_WORDS, type PostedSort } from "../../lib/boostPick";
import { captionStart } from "../../lib/instagram";
import { Button, Card } from "../../ui";
import { BoostDialog } from "./BoostDialog";
import "./boost.css";

/** The verdict on boosting a reel, as a small label: green for good, quiet for the ones that are not worth it. */
export function VerdictChip({ pick }: { pick: BoostPick }) {
  return <span className={`badge pick-chip pick-${pick.verdict}`}>{VERDICT_WORDS[pick.verdict]}</span>;
}

/** Under a reel's name: the verdict and the one line of why. */
export function PickLine({ pick }: { pick: BoostPick }) {
  return (
    <div className="pick-line row" style={{ gap: 8 }} aria-label="Boost pick">
      <VerdictChip pick={pick} />
      <span className="small">{pick.reason}</span>
    </div>
  );
}

/** "Newest | Best to boost". */
export function SortToggle({ value, onChange }: { value: PostedSort; onChange: (next: PostedSort) => void }) {
  return (
    <div className="segmented" role="group" aria-label="Sort the reels">
      <button type="button" aria-pressed={value === "newest"} onClick={() => onChange("newest")}>
        Newest
      </button>
      <button type="button" aria-pressed={value === "best"} onClick={() => onChange("best")}>
        Best to boost
      </button>
    </div>
  );
}

/** Near the top of Posted: the one or two reels most worth boosting now, each with why and a Boost button (the same dialog as under the reel). */
export function BestToBoost({ picks, posts, onStarted }: { picks: BoostPicks; posts: InstagramPost[]; onStarted: (boost: Boost) => void }) {
  const [asking, setAsking] = useState<InstagramPost | null>(null);
  const chosen = picks.best.map((id) => ({ post: posts.find((post) => post.id === id), pick: picks.picks.find((pick) => pick.post_id === id) })).filter((item): item is { post: InstagramPost; pick: BoostPick } => Boolean(item.post && item.pick));
  return (
    <Card>
      <div className="stack" style={{ gap: 6 }} aria-label="Best to boost now">
        <strong>Best to boost now</strong>
        {chosen.length === 0 ? (
          <p className="small">None of your reels stand out yet — post more and check back.</p>
        ) : (
          <ul className="pick-best-list">
            {chosen.map(({ post, pick }) => (
              <li key={post.id} className="row spread" style={{ gap: 12, alignItems: "center" }}>
                <div className="stack" style={{ gap: 2, minWidth: 0 }}>
                  <span className="posted-caption">{captionStart(post.caption, post.title)}</span>
                  <span className="small">{pick.reason}</span>
                </div>
                <Button variant="primary" onClick={() => setAsking(post)}>
                  Boost this reel
                </Button>
              </li>
            ))}
          </ul>
        )}
        <span className="muted small">Each reel is compared with your own other reels: shares first, then views, saves, how long people watch and likes.</span>
      </div>
      {asking ? <BoostDialog post={asking} onClose={() => setAsking(null)} onStarted={onStarted} /> : null}
    </Card>
  );
}
