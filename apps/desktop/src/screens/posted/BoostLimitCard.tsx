import { useEffect, useState } from "react";
import type { BoostStatus } from "../../bridge/boost";
import type { Problem } from "../../bridge/types";
import { useBridge } from "../../context";
import { moneyText } from "../../lib/boost";
import { toProblem } from "../../lib/problem";
import { Button, Card, ErrorNotice } from "../../ui";

/** Settings: the most Clipkit may ever spend on one boost. The Boost dialog cannot go over it, and the engine refuses a boost that does. */
export function BoostLimitCard() {
  const bridge = useBridge();
  const [status, setStatus] = useState<BoostStatus | null>(null);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<Problem | null>(null);

  useEffect(() => {
    let alive = true;
    bridge
      .instagramBoostStatus()
      .then((found) => {
        if (!alive) return;
        setStatus(found);
        setText(found.cap === null ? "" : String(found.cap));
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [bridge]);

  if (!status) return null;
  const currency = status.ad_account?.currency ?? "";

  async function save() {
    setBusy(true);
    setProblem(null);
    try {
      const saved = await bridge.instagramBoostSetCap(Number(text));
      setStatus(saved);
    } catch (thrown) {
      setProblem(toProblem(thrown));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card>
      <div className="stack" style={{ gap: 8 }}>
        <strong>Boost: ads for your reels</strong>
        {!status.ready ? (
          <p className="muted small">Boost is not set up. Press Boost under a reel on the Posted screen to set it up. Nothing is ever boosted without you pressing Boost and confirming the amount.</p>
        ) : (
          <>
            <p className="muted small">Pays from your ad account {status.ad_account?.name} ({currency}). Nothing is ever boosted without you confirming the amount.</p>
            <div className="row" style={{ gap: 8, alignItems: "flex-end" }}>
              <label className="stack" style={{ gap: 4 }}>
                <span className="small">The most I will ever spend on one boost ({currency})</span>
                <input className="field" type="number" min={1} step={1} value={text} onChange={(event) => setText(event.target.value)} aria-label="Most per boost" />
              </label>
              <Button busy={busy} disabled={!text || Number(text) === status.cap} onClick={() => void save()}>
                Save limit
              </Button>
            </div>
            {status.cap !== null ? <span className="muted small">Now: {moneyText(status.cap, currency)} per boost{status.cap_is_default ? " (the built-in limit)" : ""}.</span> : null}
          </>
        )}
        {problem ? <ErrorNotice problem={problem} /> : null}
      </div>
    </Card>
  );
}
