import { useEffect, useState } from "react";
import "./WhatWorks.css";
import type { InstagramBestReel, InstagramLessons } from "../../bridge/types";
import { useBridge } from "../../context";
import { captionStart, countText, whenText } from "../../lib/instagram";
import { Button, Card, ProgressBar } from "../../ui";

/** The "What works" part of the Posted screen: what the numbers say about which kinds of clips do best, and the best reel so far. `version` changes when the
 * numbers were read again, so that this looks again. Says nothing until a reel has been posted, and nothing at all when it cannot be worked out. */
export function WhatWorks({ version }: { version: number }) {
  const bridge = useBridge();
  const [found, setFound] = useState<InstagramLessons | null>(null);

  useEffect(() => {
    let current = true;
    bridge
      .instagramLessons()
      .then((answer) => current && setFound(answer))
      .catch(() => current && setFound(null));
    return () => {
      current = false;
    };
  }, [bridge, version]);

  if (!found || (found.counted + found.waiting === 0 && !found.best)) return null;
  return (
    <Card>
      <div className="stack" style={{ gap: 4 }}>
        <strong>What works</strong>
        {found.status === "not_enough" ? <NotEnough found={found} /> : null}
        {found.status === "nothing_stands_out" ? <p className="small">Nothing stands out yet: your reels are all doing about the same. Keep posting and I will tell you when something pulls ahead.</p> : null}
        {found.status === "ready" ? (
          <>
            <ul className="what-works-list" aria-label="Lessons">
              {found.lessons.map((lesson) => (
                <li key={`${lesson.factor}-${lesson.metric}`}>
                  <div>{lesson.text}</div>
                  {lesson.also.map((note) => (
                    <div key={note} className="muted small">
                      {note}
                    </div>
                  ))}
                </li>
              ))}
            </ul>
            <span className="muted small">Each reel is compared at two days after posting, so a new reel is not judged against an old one. Based on {found.counted} reels.</span>
          </>
        ) : null}
      </div>
      {found.best ? <BestReel best={found.best} /> : null}
    </Card>
  );
}

function NotEnough({ found }: { found: InstagramLessons }) {
  const missing = Math.max(0, found.needed - found.counted);
  return (
    <>
      <p className="small">{`Post ${missing} more ${missing === 1 ? "reel" : "reels"} and I'll start showing what works.`}</p>
      <ProgressBar value={(100 * found.counted) / found.needed} label="Reels counted so far" />
      <span className="muted small">
        {found.counted} of {found.needed} reels have had their first two days.
        {found.waiting > 0 ? ` ${countText(found.waiting, "more reel")} still waiting for theirs.` : ""}
      </span>
    </>
  );
}

function BestReel({ best }: { best: InstagramBestReel }) {
  const bridge = useBridge();
  return (
    <div className="what-works-best stack" style={{ gap: 6 }} aria-label="Your best reel so far">
      <div className="row spread" style={{ alignItems: "flex-start" }}>
        <div className="stack" style={{ gap: 2, minWidth: 0 }}>
          <strong>Your best reel so far</strong>
          <span className="posted-caption">{captionStart(best.caption, best.title)}</span>
          <span className="muted small">
            @{best.username} · posted {whenText(best.posted_at)} · {countText(best.views, "view")} in its first two days
          </span>
        </div>
        {best.permalink ? (
          <Button variant="plain" onClick={() => void bridge.openUrl(best.permalink!).catch(() => undefined)}>
            Open on Instagram
          </Button>
        ) : null}
      </div>
      {best.traits.length > 0 ? (
        <ul className="what-works-traits" aria-label="What it was like">
          {best.traits.map((word) => (
            <li key={word}>{word}</li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
