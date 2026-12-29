import { useState } from "react";
import type { Problem } from "../bridge/types";
import { useBridge, useDownloads, useSpeechSources } from "../context";
import { approxSize, formatBytes } from "../lib/format";
import { toProblem } from "../lib/problem";
import { Badge, Button, Card, ErrorNotice, PageHeader } from "../ui";
import { DownloadControls } from "../ui/Download";

/** The speech models: what each is, its size, and Download or Remove. A download that stopped carries on where it was. */
export function Library({ onOpenSetup }: { onOpenSetup: () => void }) {
  const downloads = useDownloads();
  return (
    <div className="page">
      <PageHeader title="Library">Speech models that run on the server, free and private.</PageHeader>
      {downloads.problem ? <ErrorNotice problem={downloads.problem} /> : null}
      {downloads.models?.map((model) => {
        const view = downloads.view(model);
        const stored = view.state === "done";
        return (
          <Card key={model.id}>
            <div className="model-row">
              <div className="grow stack" style={{ gap: 3 }}>
                <div className="row">
                  <h2>{model.label}</h2>
                  {stored ? <Badge tone="good">Downloaded</Badge> : null}
                </div>
                <p className="muted small">
                  {model.good_for} · {stored && model.bytes ? formatBytes(model.bytes) : approxSize(model.approx_mb)}
                </p>
                <p className="muted small">Free and private. About 17 minutes for a 2-hour video.</p>
              </div>
              {stored || view.state !== "idle" ? (
                <Button variant={stored ? "danger" : "plain"} onClick={() => void downloads.remove(model.id)}>
                  Remove
                </Button>
              ) : null}
            </div>
            {!stored ? (
              <div style={{ marginTop: 14 }}>
                <DownloadControls view={view} onStart={() => void downloads.start(model.id)} onPause={() => void downloads.pause(model.id)} startLabel="Download" />
              </div>
            ) : null}
          </Card>
        );
      })}
      <CloudServices onOpenSetup={onOpenSetup} />
    </div>
  );
}

/** The cloud services, for completeness: their key is added on Setup, and can be removed here. */
function CloudServices({ onOpenSetup }: { onOpenSetup: () => void }) {
  const bridge = useBridge();
  const { sources, refresh, problem: listProblem } = useSpeechSources();
  const [problem, setProblem] = useState<Problem | null>(null);
  const cloud = sources.filter((source) => source.kind === "cloud");
  const shown = problem ?? listProblem;

  if (cloud.length === 0) return null;
  return (
    <>
      <h3 style={{ marginTop: 8 }}>Cloud</h3>
      {cloud.map((source) => (
        <Card key={source.id}>
          <div className="model-row">
            <div className="grow stack" style={{ gap: 3 }}>
              <div className="row">
                <h2>{source.label}</h2>
                {source.ready ? <Badge tone="good">Key saved</Badge> : null}
              </div>
              <p className="muted small">{source.good_for}.</p>
            </div>
            {source.ready ? (
              <Button
                variant="danger"
                onClick={() =>
                  void bridge
                    .removeSpeechKey(source.id)
                    .then(refresh)
                    .catch((thrown) => setProblem(toProblem(thrown)))
                }
              >
                Remove key
              </Button>
            ) : (
              <Button onClick={onOpenSetup}>Add key…</Button>
            )}
          </div>
        </Card>
      ))}
      {shown ? <ErrorNotice problem={shown} /> : null}
    </>
  );
}
