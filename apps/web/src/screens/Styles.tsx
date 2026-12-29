import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import type { Problem, StyleCatalog, StyleKind } from "../bridge/types";
import { useBridge } from "../context";
import { toProblem } from "../lib/problem";
import { StopUsingIt, useMyStyle } from "../lib/myStyle";
import { Badge, Card, ErrorNotice, PageHeader } from "../ui";
import { paths } from "../routes";

const KINDS: [StyleKind, string][] = [["podcast", "Podcast"], ["gaming", "Gaming"]];

/** Styles: the one saved as the person's own for new videos, and the ready-made ones. A style is applied to a clip in its Style Studio. */
export function Styles() {
  const bridge = useBridge();
  const [problem, setProblem] = useState<Problem | null>(null);
  const [kind, setKind] = useState<StyleKind>("podcast");
  const [catalog, setCatalog] = useState<StyleCatalog | null>(null);
  const { mine, stop } = useMyStyle(setProblem);

  useEffect(() => {
    let current = true;
    void bridge.styleCatalog(kind).then((found) => current && setCatalog(found), (thrown) => current && setProblem(toProblem(thrown)));
    return () => {
      current = false;
    };
  }, [bridge, kind]);

  const ready = catalog?.styles.filter((style) => style.kind === kind) ?? [];
  return (
    <div className="page">
      <PageHeader title="Styles">How your clips look. To change a clip, open it and choose Style: the Style Studio is there.</PageHeader>
      {problem ? <ErrorNotice problem={problem} /> : null}
      <Card>
        <div className="stack">
          <h2>Your own style</h2>
          {mine ? (
            <>
              <p className="muted small">New videos are made with the style you saved in the Style Studio.</p>
              <div>
                <StopUsingIt onClick={stop} />
              </div>
            </>
          ) : (
            <p className="muted small">None saved. Open a clip, choose Style, set it up and save it as your own to make every new video look that way. <Link to={paths.clips}>Go to My clips</Link></p>
          )}
        </div>
      </Card>
      <section className="stack">
        <div className="row spread">
          <h2>Ready-made styles</h2>
          <div className="segmented" role="group" aria-label="Kind of video">
            {KINDS.map(([id, label]) => (
              <button key={id} type="button" aria-pressed={kind === id} onClick={() => setKind(id)}>
                {label}
              </button>
            ))}
          </div>
        </div>
        {ready.length === 0 && catalog ? <p className="muted">No ready-made styles for this kind yet.</p> : null}
        <ul className="stack" style={{ gap: 8, listStyle: "none", padding: 0 }} aria-label="Ready-made styles">
          {ready.map((style) => (
            <li key={style.id}>
              <Card>
                <div className="row spread">
                  <div className="stack" style={{ gap: 2 }}>
                    <strong>{style.label}</strong>
                    <span className="muted small">{style.description}</span>
                  </div>
                  {style.status === "ready" ? null : <Badge tone="plain">Not ready yet</Badge>}
                </div>
              </Card>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
