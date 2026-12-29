import { useState } from "react";
import type { Boost } from "../../bridge/boost";
import type { InstagramPost, Problem } from "../../bridge/types";
import { useBridge } from "../../context";
import { isOpenBoost, newestFirst, planWords, resultWords, STAGE_WORDS } from "../../lib/boost";
import { agoText } from "../../lib/instagram";
import { toProblem } from "../../lib/problem";
import { Badge, Button, ErrorNotice } from "../../ui";
import { BoostDialog } from "./BoostDialog";
import type { BoostApi } from "./useBoosts";
import "./boost.css";

const TONE: Partial<Record<Boost["stage"], "good" | "warn">> = { running: "good", rejected: "warn", failed: "warn", needs_payment: "warn", problem: "warn" };

/** Under a posted reel: its Boost button and the boosts it had, newest first, each with its status, numbers and Pause / Stop. */
export function BoostSection({ post, api, now }: { post: InstagramPost; api: BoostApi; now: number }) {
  const [asking, setAsking] = useState(false);
  const mine = newestFirst(api.boosts.filter((boost) => boost.post_id === post.id));
  const open = mine.some(isOpenBoost);
  return (
    <div className="stack" style={{ gap: 6 }}>
      <div className="row" style={{ gap: 8 }}>
        <Button disabled={open} title={open ? "This reel already has a boost that is not over." : "Run this reel as an Instagram ad. You choose the budget and confirm before anything is spent."} onClick={() => setAsking(true)}>
          Boost
        </Button>
        {open ? <span className="muted small">Already boosted</span> : null}
      </div>
      {mine.length > 0 ? (
        <ul className="boost-list" aria-label="Boosts">
          {mine.map((boost) => (
            <BoostRow key={boost.id} boost={boost} api={api} now={now} />
          ))}
        </ul>
      ) : null}
      {asking ? <BoostDialog post={post} onClose={() => setAsking(false)} onStarted={api.put} /> : null}
    </div>
  );
}

function BoostRow({ boost, api, now }: { boost: Boost; api: BoostApi; now: number }) {
  const bridge = useBridge();
  const [busy, setBusy] = useState(false);
  const [sure, setSure] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);
  const words = resultWords(boost);
  const canPause = ["in_review", "running", "needs_payment", "problem"].includes(boost.stage);
  const canStop = isOpenBoost(boost) && boost.stage !== "creating";

  async function act(run: () => Promise<Boost>) {
    setBusy(true);
    setProblem(null);
    try {
      api.put(await run());
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      setBusy(false);
      setSure(false);
    }
  }

  return (
    <li className="boost-row">
      <div className="row spread" style={{ gap: 8 }}>
        <div className="row" style={{ gap: 8 }}>
          <Badge tone={TONE[boost.stage] ?? "plain"}>{STAGE_WORDS[boost.stage]}</Badge>
          <span className="small">{planWords(boost)}</span>
        </div>
        <div className="row" style={{ gap: 6 }}>
          {canPause ? (
            <Button disabled={busy} onClick={() => void act(() => bridge.instagramBoostPause(boost.id))}>
              Pause
            </Button>
          ) : null}
          {boost.stage === "paused" ? (
            <Button disabled={busy} onClick={() => void act(() => bridge.instagramBoostResume(boost.id))}>
              Resume
            </Button>
          ) : null}
          {canStop && !sure ? (
            <Button disabled={busy} onClick={() => setSure(true)}>
              Stop
            </Button>
          ) : null}
          {canStop && sure ? (
            <>
              <span className="small">Stop for good?</span>
              <Button variant="primary" busy={busy} onClick={() => void act(() => bridge.instagramBoostStop(boost.id))}>
                Yes, stop it
              </Button>
              <Button disabled={busy} onClick={() => setSure(false)}>
                Keep going
              </Button>
            </>
          ) : null}
        </div>
      </div>
      {boost.reason && boost.stage !== "stopped" ? <span className={boost.stage === "rejected" || boost.stage === "failed" ? "small boost-wrong" : "small"}>{boost.reason}</span> : null}
      {boost.leftovers.length > 0 ? <span className="small boost-wrong">Clipkit could not remove everything it made at Meta. Look for “Clipkit boost” in Meta's Ads Manager and delete it there.</span> : null}
      {words.length > 0 ? (
        <>
          <ul className="boost-numbers small" aria-label="Boost numbers">
            {words.map((word) => (
              <li key={word}>{word}</li>
            ))}
          </ul>
          <span className="muted small">As of {agoText(boost.numbers!.taken_at, now)}. Meta's numbers are checked at most every 30 minutes.</span>
        </>
      ) : boost.stage === "in_review" || boost.stage === "running" ? (
        <span className="muted small">No numbers yet. Meta reviews an ad first, which can take a few hours.</span>
      ) : null}
      {problem ? <ErrorNotice problem={problem} /> : null}
    </li>
  );
}
